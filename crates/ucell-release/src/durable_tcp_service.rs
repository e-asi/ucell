//! Host-polled durable TCP service. Composes the existing network
//! accept/read reactor, a bounded RoutedWireInbox, the durable Actor
//! execution pump and same-connection UCELRESP writes. No Worker ever
//! blocks waiting on disk, a socket receipt or a guest continuation.
//!
//! Transport is NOT authenticated: loopback is the safe default. A
//! publicly reachable deployment needs an independently enforced
//! peer-identity, authorization, TLS and durable ActorKey mapping.
use std::io;
use std::net::{SocketAddr,ToSocketAddrs};
use std::sync::Arc;
use ucell_runtime::Runtime;
use ucell_net::wire_service::{ActorWireServer,InboundLimits};
use ucell_net::routed_inbox::RoutedWireInbox;
use ucell_net::wire_routed::RoutedWire;
use ucell_async_vm::AwaitRequest;
use ucell_async_host::ReplyPort;
use super::{
 DurableActorRoutePump,DurableTcpBridge,TcpIngressReject,TcpAdmission,
 TcpCompletion,DurableIngressError,
};

pub enum DurableTcpEvent{
 /// An admission, replay attempt or definite unresolved request.
 Admission(TcpAdmission),
 /// A response was durably committed before being passed to Mio.
 Completion(TcpCompletion),
 /// An invalid/mismatched request has NOT been automatically retried.
 /// The original same-connection reply capability remains available.
 Rejected(TcpIngressReject),
}
/// The Host owns at most one extra request whose durable pump is full.
/// WireIngress and RoutedWireInbox provide independent count+byte bounds,
/// so saturated output does not silently drop already accepted requests.
pub struct DurableTcpService<'a,F>
where F:Fn(AwaitRequest,ReplyPort)+Send+Sync+'static{
 server:ActorWireServer,
 inbox:Arc<RoutedWireInbox>,
 bridge:DurableTcpBridge<'a,F>,
 held:Option<RoutedWire>,
}
impl<'a,F> DurableTcpService<'a,F>
where F:Fn(AwaitRequest,ReplyPort)+Send+Sync+'static{
 /// Starts a real nonblocking TCP listener ONLY after the routed
 /// inbox, retry driver and ReadEvent handler are fully published.
 /// Public binding is rejected unless InboundLimits explicitly opts
 /// in to UNAUDITED unauthenticated remote plaintext.
 pub fn bind<A:ToSocketAddrs>(
  runtime:&Runtime,address:A,limits:InboundLimits,
  pump:DurableActorRoutePump<'a,F>,
  inbox_messages:usize,inbox_bytes:usize,
 )->io::Result<Self>{
  let inbox=Arc::new(RoutedWireInbox::new(inbox_messages,inbox_bytes)
   .map_err(|e|io::Error::new(io::ErrorKind::InvalidInput,e))?);
  let server=ActorWireServer::bind_routed_inbox(
   runtime,address,Arc::clone(&inbox),limits
  )?;
  Ok(Self{
   server,inbox,bridge:DurableTcpBridge::new(pump),held:None
  })
 }
 pub fn local_addr(&self)->SocketAddr{self.server.local_addr()}
 pub fn ingress_queued(&self)->usize{self.inbox.active()}
 pub fn ingress_queued_bytes(&self)->usize{self.inbox.queued_bytes()}
 pub fn active_execution(&self)->usize{self.bridge.pending()}
 pub fn blocked_on_execution_capacity(&self)->bool{self.held.is_some()}
 pub fn last_network_error(&self)->Option<String>{self.server.last_error()}
 /// Poll completed durable results FIRST to free execution capacity;
 /// then admit at most max_admissions new requests in FIFO order.
 /// An ActorMailbox Full error retains its original message in held,
 /// and halts intake without confusing a safe capacity retry with an
 /// already-logged uncertain Effect. SendReceipt is never waited on.
 pub fn poll(
  &mut self,max_completions:usize,max_admissions:usize
 )->Vec<DurableTcpEvent>{
  let mut events=self.bridge.poll(max_completions).into_iter()
   .map(DurableTcpEvent::Completion).collect::<Vec<_>>();
  for _ in 0..max_admissions{
   let routed=match self.held.take().or_else(||self.inbox.pop()){
    Some(routed)=>routed,
    None=>break,
   };
   match self.bridge.admit(routed){
    Ok(admission)=>events.push(DurableTcpEvent::Admission(admission)),
    Err(rejected)=>{
     if matches!(rejected.reason,DurableIngressError::Full){
      // Exactly one owned request is retained; it has not crossed
      // the dispatch intent boundary and is safe to try again.
      self.held=Some(rejected.original);
      break;
     }
     events.push(DurableTcpEvent::Rejected(rejected));
    }
   }
  }
  events
 }
 pub fn bridge(&self)->&DurableTcpBridge<'a,F>{&self.bridge}
 /// Stop network reads/accepts, close the ingress FIFO, then discard
 /// only this unjournaled held request. Already durable in-flight
 /// operations still belong to the pump and may need reconciliation.
 pub fn shutdown(&mut self){
  self.server.shutdown();
  self.held.take();
 }
}
impl<'a,F> Drop for DurableTcpService<'a,F>
where F:Fn(AwaitRequest,ReplyPort)+Send+Sync+'static{
 fn drop(&mut self){self.shutdown();}
}
