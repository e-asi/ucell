//! Optional Host-owned glue between ActorWireServer::bind_routed,
//! fsync-backed durable Actor admission, and same-connection UCELRESP.
//! No background thread, implicit network authentication, or automatic
//! re-execution of uncertain external Effects.
use std::collections::HashMap;
use ucell_async_vm::AwaitRequest;
use ucell_async_host::ReplyPort;
use ucell_net::read_reactor::SendReceipt;
use ucell_net::wire_routed::{RoutedWire,WireReplyPort,ReplyError};
use ucell_wire::{WireEnvelope,WireResponse};
use super::{
 DurableActorRoutePump,DurableIngress,DurableIngressError,DurableResult,
 ReconciliationContext,ReconcileError,
};

/// The Host owns a failed pre-admission request and can decide when to
/// retry it; no journal dispatch marker is claimed for a Full refusal.
pub struct TcpIngressReject{
 pub original:RoutedWire,
 pub reason:DurableIngressError,
}
/// The outbound reactor admitted the packet, but the original TCP peer
/// has NOT acknowledged delivery. A rejected send returns exact bytes
/// and the original one-shot socket reply capability for later retry.
pub enum TcpWrite{
 Queued(SendReceipt),
 Retry{packet:Vec<u8>,port:WireReplyPort,reason:ReplyError},
}
pub enum TcpAdmission{
 /// Request is executing; drive poll(max_steps) on a Host control loop.
 Admitted{request_id:u128},
 /// Fully durable reply was replayed without executing Actor code.
 Replay{request_id:u128,write:TcpWrite},
 /// This request might already have executed. Never redispatch it.
 Uncertain{request_id:u128},
}
pub enum TcpCompletion{
 Replied{request_id:u128,write:TcpWrite},
 Uncertain{request_id:u128},
}
fn enqueue(port:WireReplyPort,packet:Vec<u8>)->TcpWrite{
 // Keep the original bytes on a capacity/connection rejection.
 // The transport never invents a new response under a different ID.
 match port.send_canonical_packet(packet.clone()){
  Ok(receipt)=>TcpWrite::Queued(receipt),
  Err(reason)=>TcpWrite::Retry{packet,port,reason},
 }
}
/// Holds exactly one reply capability per admitted in-flight request.
/// Accepted requests are already bounded by the underlying route pump.
/// The Host must NOT run poll or wait for socket delivery on Actor workers.
pub struct DurableTcpBridge<'a,F>
where F:Fn(AwaitRequest,ReplyPort)+Send+Sync+'static{
 pump:DurableActorRoutePump<'a,F>,
 waiting:HashMap<u128,WireReplyPort>,
}
impl<'a,F> DurableTcpBridge<'a,F>
where F:Fn(AwaitRequest,ReplyPort)+Send+Sync+'static{
 pub fn new(pump:DurableActorRoutePump<'a,F>)->Self{
  Self{pump,waiting:HashMap::new()}
 }
 pub fn pending(&self)->usize{self.waiting.len()}
 pub fn pump(&self)->&DurableActorRoutePump<'a,F>{&self.pump}
 /// Accept a decoded, same-connection RoutedWire ONLY after Host
 /// authentication and authorization have bound the stable ActorKey.
 /// This helper does not automatically start a TCP listener or TLS.
 // The reject variant returns the routed wire unchanged for correlation;
 // boxing it would allocate on every rejected admission.
 #[allow(clippy::result_large_err)]
 pub fn admit(&mut self,routed:RoutedWire)
 ->Result<TcpAdmission,TcpIngressReject>{
  let request_id=routed.envelope.request_id;
  // Even when the original request is active, route through the
  // durable fingerprint check. A different payload reusing the same
  // 128-bit request ID is a CONFLICT, not a harmless Uncertain retry.
  match self.pump.send_wire(routed.envelope.clone()){
   Ok(DurableIngress::Admitted)=>{
    self.waiting.insert(request_id,routed.reply_port);
    Ok(TcpAdmission::Admitted{request_id})
   }
   Ok(DurableIngress::Replay(packet))=>{
    Ok(TcpAdmission::Replay{
     request_id,write:enqueue(routed.reply_port,packet)
    })
   }
   Ok(DurableIngress::Uncertain)=>Ok(TcpAdmission::Uncertain{request_id}),
   Err(error)=>Err(TcpIngressReject{
    original:routed,reason:error.reason
   }),
  }
 }
 /// Each Host turn polls at most max_steps operations. Never block an
 /// Actor worker on SendReceipt::wait(), and never silently resubmit an
 /// Effect when the client connection disappears.
 pub fn poll(&mut self,max_steps:usize)->Vec<TcpCompletion>{
  self.pump.poll(max_steps).into_iter().map(|result|{
   match result{
    DurableResult::Replied{request_id,packet}=>{
     match self.waiting.remove(&request_id){
      Some(port)=>TcpCompletion::Replied{
       request_id,write:enqueue(port,packet)
      },
      // Original socket/port was lost; do NOT claim TCP delivery.
      None=>TcpCompletion::Uncertain{request_id},
     }
    }
    DurableResult::Uncertain{request_id}=>{
     self.waiting.remove(&request_id);
     TcpCompletion::Uncertain{request_id}
    }
   }
  }).collect()
 }
 /// An already-terminated external Effect can be reconciled only
 /// through an independently authenticated/verified provider result.
 pub fn reconcile_with<E>(
  &self,wire:&WireEnvelope,response:&WireResponse,evidence:&[u8],
  verify:impl FnOnce(&ReconciliationContext,&[u8],&WireResponse)->Result<(),E>
 )->Result<Vec<u8>,ReconcileError<E>>{
  if self.waiting.contains_key(&wire.request_id){
   return Err(ReconcileError::Active);
  }
  self.pump.reconcile_with(wire,response,evidence,verify)
 }
 pub fn pending_reconciliation_page(
  &self,after_request_id:u128,limit:usize
 )->Vec<ReconciliationContext>{
  self.pump.pending_reconciliation_page(after_request_id,limit)
 }
}
