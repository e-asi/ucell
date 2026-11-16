//! Administrative custody of the discovery lease and closed handoffs.
//! No VM worker performs registry I/O. Recovery never replays RPC requests.
use std::sync::{Arc,Mutex,Condvar,atomic::{AtomicBool,Ordering}};
use std::thread::{self,JoinHandle};
use std::time::{Duration,Instant};
use crate::{manager::NodeManager,rpc};
use crate::node::NodeName;
#[path="node_reconnect.rs"]
mod reconnect;
pub use reconnect::ReconnectConfig;
#[derive(Clone,Debug)]
pub struct DiscoveryRecovery{pub initial:Duration,pub maximum:Duration}
impl Default for DiscoveryRecovery{fn default()->Self{Self{initial:Duration::from_millis(100),maximum:Duration::from_secs(5)}}}
impl DiscoveryRecovery{
 pub fn validate(&self)->Result<(),String>{
  if self.initial<Duration::from_millis(50)||self.maximum<self.initial||self.maximum>Duration::from_secs(60){Err("registration retry must satisfy 50ms <= initial <= maximum <= 60000ms".into())}else{Ok(())}
 }
}
#[derive(Clone,Debug)]
pub struct RegistrationInfo{pub registered:bool,pub generation:Option<u64>,pub attempts:u64,pub recoveries:u64,pub retry_in_ms:u64,pub last_error:Option<&'static str>}
struct State{registered:bool,generation:Option<u64>,attempts:u64,recoveries:u64,next:Option<Instant>,last_error:Option<&'static str>}
struct Shared{stop:AtomicBool,state:Mutex<State>,wake:Condvar}
pub(super) struct Maintenance{shared:Arc<Shared>,thread:Option<JoinHandle<()>>}
impl Maintenance{
 pub fn start(manager:NodeManager,handle:rpc::Handle,recovery:DiscoveryRecovery,peer:NodeName,accepting:bool,config:ReconnectConfig)->std::io::Result<Self>{
  let generation=manager.registration().map(|entry|entry.generation);
  let shared=Arc::new(Shared{stop:AtomicBool::new(false),state:Mutex::new(State{registered:generation.is_some(),generation,attempts:0,recoveries:0,next:None,last_error:None}),wake:Condvar::new()});
  let worker=Arc::clone(&shared);
  let thread=thread::Builder::new().name("ucell-node-maintenance".into()).spawn(move||run(manager,handle,recovery,worker,reconnect::Reconnector::new(peer,accepting,config)))?;
  Ok(Self{shared,thread:Some(thread)})
 }
 pub fn info(&self)->RegistrationInfo{
  let state=self.shared.state.lock().unwrap_or_else(|e|e.into_inner());
  RegistrationInfo{registered:state.registered,generation:state.generation,attempts:state.attempts,recoveries:state.recoveries,
   retry_in_ms:state.next.map_or(0,|at|at.saturating_duration_since(Instant::now()).as_millis().min(u64::MAX as u128) as u64),last_error:state.last_error}
 }
 pub fn shutdown(&mut self){
  self.shared.stop.store(true,Ordering::Release);self.shared.wake.notify_all();
  if let Some(thread)=self.thread.take(){if thread.thread().id()!=thread::current().id(){let _=thread.join();}}
 }
}
impl Drop for Maintenance{fn drop(&mut self){self.shutdown();}}
fn run(mut manager:NodeManager,handle:rpc::Handle,recovery:DiscoveryRecovery,shared:Arc<Shared>,mut reconnect:reconnect::Reconnector){
 let mut delay=recovery.initial;
 while !shared.stop.load(Ordering::Acquire){
  // Endpoint publishes the once-only event. Reap the corresponding manager
  // lifecycle without publishing a second copy of the same NodeDown.
  for peer in handle.peer_states(){
   if let Some(reason)=peer.reason{
    if manager.connected_nodes(true).iter().any(|node|node.connection_id==peer.connection_id&&node.identity==peer.peer){
     let report=manager.observe_handoff_closed(&peer.peer.name,peer.connection_id,reason);
     // This is a duplicate control-plane acknowledgement of the already
     // published event; errors cannot reopen or rebind that data session.
     drop(report);
    }
   }
  }
  let observed=manager.registration_alive();
  let alive=matches!(observed,Ok(true));
  let now=Instant::now();
  let retry={
   let mut state=shared.state.lock().unwrap_or_else(|e|e.into_inner());
   if alive{state.registered=true;state.generation=manager.registration().map(|entry|entry.generation);state.next=None;state.last_error=None;delay=recovery.initial;false}
   else{
    state.registered=false;state.generation=None;
    if state.next.is_none(){state.next=Some(now+delay);state.last_error=Some(if observed.is_err(){"lease_error"}else{"lease_closed"});}
    state.next.is_some_and(|at|now>=at)
   }
  };
  if retry&&!shared.stop.load(Ordering::Acquire){
   // Local connect/write/read share one short deadline. No retry can
   // hold shutdown behind the bootstrap's much longer setup timeout.
   let restored=manager.restore_registration(Duration::from_millis(250));
   let mut state=shared.state.lock().unwrap_or_else(|e|e.into_inner());
   state.attempts=state.attempts.saturating_add(1);
   match restored{
    Ok(generation)=>{state.registered=true;state.generation=Some(generation);state.recoveries=state.recoveries.saturating_add(1);state.next=None;state.last_error=None;delay=recovery.initial;},
    Err(error)=>{
     state.registered=false;state.generation=None;state.last_error=Some(match error{
      crate::manager::Error::Discovery(crate::discovery::Error::Remote(crate::discovery::Status::AlreadyRegistered))=>"name_in_use",
      _=>"registration_unavailable",
     });
     delay=delay.saturating_mul(2).min(recovery.maximum);state.next=Some(Instant::now()+delay);
    },
   }
  }
  let registered=shared.state.lock().unwrap_or_else(|e|e.into_inner()).registered;
  reconnect.maintain(&mut manager,&handle,&shared.stop,registered);
  let state=shared.state.lock().unwrap_or_else(|e|e.into_inner());
  let _=shared.wake.wait_timeout_while(state,Duration::from_millis(50),|_|!shared.stop.load(Ordering::Acquire)).unwrap_or_else(|e|e.into_inner());
 }
 let report=manager.shutdown();drop(report);
 let mut state=shared.state.lock().unwrap_or_else(|e|e.into_inner());state.registered=false;state.generation=None;state.next=None;
}
