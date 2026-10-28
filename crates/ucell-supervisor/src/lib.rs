//! One-for-one restart supervision prototype with sliding restart budget.
//! Polling driver is explicit; autonomous monitor/event delivery is pending.
use std::collections::VecDeque;
use std::sync::{Arc,RwLock};
use std::time::{Duration,Instant};
use ucell_runtime::{ActorContext,ActorDecision,ActorRef,Runtime,RuntimeError,SendError,StopReason};

type Handler<M>=Box<dyn FnMut(M,&ActorContext)->ActorDecision+Send+'static>;
type Factory<M>=Arc<dyn Fn()->Handler<M>+Send+Sync>;
trait Child:Send{
 fn abnormal(&self)->bool;
 fn restart(&mut self,rt:&Runtime)->Result<(),RuntimeError>;
}
struct ChildEntry<M:Send+'static>{
 current:Arc<RwLock<ActorRef<M>>>,
 capacity:usize,
 factory:Factory<M>,
}
impl<M:Send+'static> Child for ChildEntry<M>{
 fn abnormal(&self)->bool{
  self.current.read().unwrap_or_else(|p|p.into_inner()).status().stop_reason==
   Some(StopReason::Panicked)
 }
 fn restart(&mut self,runtime:&Runtime)->Result<(),RuntimeError>{
  let replacement=runtime.spawn(self.capacity,(self.factory)())?;
  *self.current.write().unwrap_or_else(|p|p.into_inner())=replacement;
  Ok(())
 }
}
pub struct SupervisedRef<M:Send+'static>(Arc<RwLock<ActorRef<M>>>);
impl<M:Send+'static> Clone for SupervisedRef<M>{
 fn clone(&self)->Self{Self(Arc::clone(&self.0))}
}
impl<M:Send+'static> SupervisedRef<M>{
 pub fn try_send(&self,message:M)->Result<(),SendError<M>>{
  let address=self.0.read().unwrap_or_else(|p|p.into_inner()).clone();
  address.try_send(message)
 }
 pub fn id(&self)->ucell_runtime::ActorId{
  self.0.read().unwrap_or_else(|p|p.into_inner()).id()
 }
}
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum SupervisorError{RestartLimit,Spawn(RuntimeError)}
pub struct Supervisor<'a>{
 runtime:&'a Runtime,
 children:Vec<Box<dyn Child>>,
 history:VecDeque<Instant>,
 max_restarts:usize,
 window:Duration,
}
impl<'a> Supervisor<'a>{
 pub fn new(runtime:&'a Runtime,max_restarts:usize,within:Duration)->Self{
  Self{runtime,children:Vec::new(),history:VecDeque::new(),max_restarts,window:within}
 }
 pub fn add<M,F,H>(&mut self,capacity:usize,factory:F)
 ->Result<SupervisedRef<M>,RuntimeError>
 where
  M:Send+'static,
  F:Fn()->H+Send+Sync+'static,
  H:FnMut(M,&ActorContext)->ActorDecision+Send+'static,
 {
  let factory:Factory<M>=Arc::new(move||Box::new(factory()));
  let actor=self.runtime.spawn(capacity,factory())?;
  let address=Arc::new(RwLock::new(actor));
  self.children.push(Box::new(ChildEntry{
   current:Arc::clone(&address),capacity,factory,
  }));
  Ok(SupervisedRef(address))
 }
 /// Invoke periodically from a management loop. A restart is triggered
 /// after the terminated handler has completed. Shutdown and regular
 /// HandlerStopped exits are not restarted by this prototype.
 pub fn poll(&mut self)->Result<usize,SupervisorError>{
  let mut restarted=0;
  for child in &mut self.children{
   if !child.abnormal(){continue;}
   let now=Instant::now();
   while self.history.front().is_some_and(|then|now.duration_since(*then)>self.window){
    self.history.pop_front();
   }
   if self.history.len()>=self.max_restarts{return Err(SupervisorError::RestartLimit);}
   child.restart(self.runtime).map_err(SupervisorError::Spawn)?;
   self.history.push_back(now);restarted+=1;
  }
  Ok(restarted)
 }
 pub fn child_count(&self)->usize{self.children.len()}
}
#[cfg(test)]
mod tests{
 use super::*;
 use std::{sync::atomic::{AtomicUsize,Ordering},thread};
 #[test]
 fn restarts_panicked_actor(){
  let runtime=Runtime::new(2,4).unwrap();
  let started=Arc::new(AtomicUsize::new(0));
  let counter=started.clone();
  let mut supervisor=Supervisor::new(&runtime,3,Duration::from_secs(5));
  let addr=supervisor.add(5,move||{
   let check=counter.clone();
   move|_:(),_ctx:&ActorContext|{
    check.fetch_add(1,Ordering::SeqCst);
    panic!("forced failure");
   }
  }).unwrap();
  let first_id=addr.id();
  addr.try_send(()).unwrap();
  let deadline=Instant::now()+Duration::from_secs(3);
  while supervisor.poll().unwrap()==0{
   assert!(Instant::now()<deadline);thread::yield_now();
  }
  assert_ne!(addr.id(),first_id);
 }
}
