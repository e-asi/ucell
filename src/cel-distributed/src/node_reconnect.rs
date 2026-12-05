//! Administrative reconnect of a configured peer, without request replay.
use super::*;
use crate::node::NodeName;
use crate::manager::Error as ManagerError;
#[derive(Clone,Debug)]
pub struct ReconnectConfig{pub enabled:bool,pub initial:Duration,pub maximum:Duration,pub attempt_timeout:Duration}
impl Default for ReconnectConfig{fn default()->Self{Self{enabled:true,initial:Duration::from_millis(100),maximum:Duration::from_secs(5),attempt_timeout:Duration::from_millis(500)}}}
impl ReconnectConfig{
 pub fn validate(&self)->Result<(),String>{
  if self.initial<Duration::from_millis(50)||self.maximum<self.initial||self.maximum>Duration::from_secs(60)||self.attempt_timeout<Duration::from_millis(100)||self.attempt_timeout>Duration::from_secs(2){
   Err("reconnect requires 50ms <= initial <= maximum <= 60000ms and 100..=2000ms attempt timeout".into())
  }else{Ok(())}
 }
}
pub(super) struct Reconnector{peer:NodeName,accepting:bool,config:ReconnectConfig,next:Option<Instant>,delay:Duration}
impl Reconnector{
 pub fn new(peer:NodeName,accepting:bool,config:ReconnectConfig)->Self{let delay=config.initial;Self{peer,accepting,config,next:None,delay}}
 pub fn maintain(&mut self,manager:&mut NodeManager,handle:&rpc::Handle,stop:&AtomicBool,registered:bool){
  if !self.config.enabled||stop.load(Ordering::Acquire)||handle.is_closed(){return;}
  let Some(info)=handle.peer_info(&self.peer) else{return};
  if info.connected{self.next=None;self.delay=self.config.initial;handle.note_retry(&self.peer,None,None,false);return;}
  if !info.replace_ready||!registered{return;}
  let now=Instant::now();
  let at=*self.next.get_or_insert_with(||now+jitter(self.delay,self.config.maximum,handle.local().incarnation,info.reconnect_attempts));
  if now<at{handle.note_retry(&self.peer,Some(at),info.retry_error.or(Some("disconnected")),false);return;}
  handle.note_retry(&self.peer,None,Some("connecting"),true);
  let report=manager.establish_before(&self.peer,self.accepting,now+self.config.attempt_timeout);
  for event in report.events{handle.record_connection_failure(event);}
  let failed=match report.outcome{
   Ok(node)=>{
    if stop.load(Ordering::Acquire)||handle.is_closed(){let report=manager.disconnect(&self.peer,node.connection_id);drop(report);return;}
    match manager.handoff(&self.peer,node.connection_id){
     Ok(lease)=>match handle.replace_lease(lease){Ok(())=>{self.next=None;self.delay=self.config.initial;return;},Err(_)=>"replacement_unavailable"},
     Err(_)=>"handoff_failed",
    }
   },
   Err(ref error)=>error_name(error),
  };
  // A handshake which could not be installed is never left as a second,
  // manager-only connection. Existing queued work still names the old ID.
  if let Some(node)=manager.connected_nodes(true).into_iter().find(|node|node.identity.name==self.peer){
   let report=manager.disconnect(&self.peer,node.connection_id);drop(report);
  }
  if self.accepting&&matches!(failed,"peer_missing"|"connect_timeout"|"handshake_timeout"){self.delay=self.config.initial;}
  else{self.delay=self.delay.saturating_mul(2).min(self.config.maximum);}
  let at=Instant::now()+jitter(self.delay,self.config.maximum,handle.local().incarnation,info.reconnect_attempts.saturating_add(1));
  self.next=Some(at);handle.note_retry(&self.peer,Some(at),Some(failed),false);
 }
}
fn error_name(error:&ManagerError)->&'static str{
 use crate::transport::{TransportError,RejectReason};
 match error{
  ManagerError::PeerNotFound=>"peer_missing",
  ManagerError::Discovery(_)=>"discovery_unavailable",
  ManagerError::Transport(TransportError::Rejected(RejectReason::Unauthorized|RejectReason::MissingCookie))=>"authentication_failed",
  ManagerError::Node(_)=>"identity_changed",
  ManagerError::Io(error) if error.kind()==std::io::ErrorKind::TimedOut=>"connect_timeout",
  ManagerError::Transport(TransportError::Timeout{..})=>"handshake_timeout",_=>"connection_unavailable",
 }
}
fn jitter(delay:Duration,maximum:Duration,epoch:u64,attempt:u64)->Duration{
 let mut seed=epoch.wrapping_add(attempt.wrapping_mul(0x9e3779b97f4a7c15));seed^=seed>>30;seed=seed.wrapping_mul(0xbf58476d1ce4e5b9);seed^=seed>>27;
 delay.saturating_mul(80+(seed%41) as u32).div_f64(100.0).max(Duration::from_millis(50)).min(maximum)
}
