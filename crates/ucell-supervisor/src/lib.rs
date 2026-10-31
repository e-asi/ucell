//! Source-level one-for-one, one-for-all and rest-for-one supervision.
//! Polling driver is explicit; autonomous monitor/event delivery is pending.
//! Closing a child blocks new message admission but does NOT interrupt a
//! handler already executing. This is not a transactional restart barrier.
use std::collections::VecDeque;
use std::sync::{Arc,RwLock};
use std::time::{Duration,Instant};
use ucell_runtime::{ActorContext,ActorDecision,ActorRef,Runtime,RuntimeError,SendError,StopReason};

type Handler<M>=Box<dyn FnMut(M,&ActorContext)->ActorDecision+Send+'static>;
type Factory<M>=Arc<dyn Fn()->Handler<M>+Send+Sync>;
trait Child:Send{
 fn abnormal(&self)->bool;
 fn close(&self);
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
 fn close(&self){
  // The close() path may drop queued messages and invoke arbitrary
  // destructors. Never hold the SupervisedRef address lock across it.
  let current=self.current.read().unwrap_or_else(|p|p.into_inner()).clone();
  current.close();
 }
 fn restart(&mut self,runtime:&Runtime)->Result<(),RuntimeError>{
  let replacement=runtime.spawn(self.capacity,(self.factory)())?;
  let old={
   let mut guard=self.current.write().unwrap_or_else(|p|p.into_inner());
   std::mem::replace(&mut *guard,replacement)
  };
  drop(old); // drop captured resources outside address lock
  Ok(())
 }
}
pub struct SupervisedRef<M:Send+'static>(Arc<RwLock<ActorRef<M>>>);
impl<M:Send+'static> Clone for SupervisedRef<M>{
 fn clone(&self)->Self{Self(Arc::clone(&self.0))}
}
impl<M:Send+'static> SupervisedRef<M>{
 pub fn try_send(&self,message:M)->Result<(),SendError<M>>{
  // Serialize address selection/admission against pointer replacement.
  // A sender arriving after restart publication cannot send to old Actor.
  self.0.read().unwrap_or_else(|p|p.into_inner()).try_send(message)
 }
 pub fn id(&self)->ucell_runtime::ActorId{
  self.0.read().unwrap_or_else(|p|p.into_inner()).id()
 }
}
/// The affected set of children when one or more children panic.
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum RestartStrategy{
 OneForOne,
 OneForAll,
 RestForOne,
}
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum SupervisorError{RestartLimit,Spawn(RuntimeError)}
pub struct Supervisor<'a>{
 runtime:&'a Runtime,
 children:Vec<Box<dyn Child>>,
 history:VecDeque<Instant>,
 max_restarts:usize,
 window:Duration,
 strategy:RestartStrategy,
 // Once a multi-child restart partially fails, never falsely report
 // a healthy tree on future polls. Host must rebuild/stop this tree.
 terminal:Option<SupervisorError>,
}
impl<'a> Supervisor<'a>{
 /// Backward-compatible default: restart only the panicked child.
 pub fn new(runtime:&'a Runtime,max_restarts:usize,within:Duration)->Self{
  Self::with_strategy(runtime,max_restarts,within,RestartStrategy::OneForOne)
 }
 pub fn with_strategy(
  runtime:&'a Runtime,max_restarts:usize,within:Duration,strategy:RestartStrategy
 )->Self{
  Self{runtime,children:Vec::new(),history:VecDeque::new(),
   max_restarts,window:within,strategy,terminal:None}
 }
 pub fn strategy(&self)->RestartStrategy{self.strategy}
 pub fn add<M,F,H>(&mut self,capacity:usize,factory:F)
 ->Result<SupervisedRef<M>,RuntimeError>
 where
  M:Send+'static,
  F:Fn()->H+Send+Sync+'static,
  H:FnMut(M,&ActorContext)->ActorDecision+Send+'static,
 {
  // Stop admitting new children after an irrecoverable restart error.
  if self.terminal.is_some(){return Err(RuntimeError::Shutdown);}
  let factory:Factory<M>=Arc::new(move||Box::new(factory()));
  let actor=self.runtime.spawn(capacity,factory())?;
  let address=Arc::new(RwLock::new(actor));
  self.children.push(Box::new(ChildEntry{
   current:Arc::clone(&address),capacity,factory,
  }));
  Ok(SupervisedRef(address))
 }
 /// Invoke periodically from a management loop after an abnormal exit.
 /// - OneForOne: each failed child restarts in place.
 /// - OneForAll: if any child fails, all children are stopped and restarted.
 /// - RestForOne: the earliest failed child and all later siblings restart.
 ///
 /// Count each replacement against the sliding-window restart budget.
 /// Check the *whole* batch before closing any healthy sibling. Normal
 /// exits and explicit closes do not independently trigger a restart.
 /// Already-running old handlers may finish after close(); therefore this
 /// prototype does not yet provide atomic side-effect fencing.
 pub fn poll(&mut self)->Result<usize,SupervisorError>{
  if let Some(error)=self.terminal{return Err(error);}
  let failed=self.children.iter().enumerate()
   .filter_map(|(index,child)|child.abnormal().then_some(index))
   .collect::<Vec<_>>();
  if failed.is_empty(){return Ok(0);}
  let affected=match self.strategy{
   RestartStrategy::OneForOne=>failed,
   RestartStrategy::OneForAll=>(0..self.children.len()).collect(),
   RestartStrategy::RestForOne=>(failed[0]..self.children.len()).collect(),
  };
  let now=Instant::now();
  while self.history.front().is_some_and(|then|now.duration_since(*then)>self.window){
   self.history.pop_front();
  }
  if affected.len()>self.max_restarts.saturating_sub(self.history.len()){
   self.terminal=Some(SupervisorError::RestartLimit);
   return Err(SupervisorError::RestartLimit);
  }
  // Stop in reverse order, restart in original declaration order.
  // All affected admissions close before ANY replacement is published.
  for &index in affected.iter().rev(){self.children[index].close();}
  let mut restarted=0;
  for index in affected{
   if let Err(error)=self.children[index].restart(self.runtime){
    let terminal=SupervisorError::Spawn(error);
    self.terminal=Some(terminal);
    return Err(terminal);
   }
   self.history.push_back(now);
   restarted+=1;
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

 #[test]
 fn one_for_all_restarts_every_child_and_preserves_addresses(){
  let runtime=Runtime::new(3,4).unwrap();
  let mut sup=Supervisor::with_strategy(
   &runtime,6,Duration::from_secs(5),RestartStrategy::OneForAll
  );
  let a=sup.add(4,||move|_:u8,_:&ActorContext|ActorDecision::Continue).unwrap();
  let b=sup.add(4,||move|n:u8,_:&ActorContext|{
   if n==99{panic!("child failed");}
   ActorDecision::Continue
  }).unwrap();
  let c=sup.add(4,||move|_:u8,_:&ActorContext|ActorDecision::Continue).unwrap();
  let old=[a.id(),b.id(),c.id()];
  b.try_send(99).unwrap();
  let deadline=Instant::now()+Duration::from_secs(3);
  let restarted=loop{
   let count=sup.poll().unwrap();
   if count>0{break count;}
   assert!(Instant::now()<deadline);
   thread::yield_now();
  };
  assert_eq!(restarted,3);
  assert_ne!(a.id(),old[0]);
  assert_ne!(b.id(),old[1]);
  assert_ne!(c.id(),old[2]);
  assert_eq!(sup.poll(),Ok(0));
  assert!(a.try_send(1).is_ok());
  assert!(b.try_send(1).is_ok());
  assert!(c.try_send(1).is_ok());
 }
 #[test]
 fn rest_for_one_does_not_restart_earlier_sibling(){
  let runtime=Runtime::new(3,4).unwrap();
  let mut sup=Supervisor::with_strategy(
   &runtime,4,Duration::from_secs(5),RestartStrategy::RestForOne
  );
  let a=sup.add(4,||move|_:u8,_:&ActorContext|ActorDecision::Continue).unwrap();
  let b=sup.add(4,||move|n:u8,_:&ActorContext|{
   if n==99{panic!("middle child");}
   ActorDecision::Continue
  }).unwrap();
  let c=sup.add(4,||move|_:u8,_:&ActorContext|ActorDecision::Continue).unwrap();
  let ids=[a.id(),b.id(),c.id()];
  b.try_send(99).unwrap();
  let deadline=Instant::now()+Duration::from_secs(3);
  loop{
   if sup.poll().unwrap()==2{break;}
   assert!(Instant::now()<deadline);
   thread::yield_now();
  }
  assert_eq!(a.id(),ids[0]);
  assert_ne!(b.id(),ids[1]);
  assert_ne!(c.id(),ids[2]);
 }
 #[test]
 fn restart_budget_is_prechecked_before_closing_healthy_children(){
  let runtime=Runtime::new(3,4).unwrap();
  let mut sup=Supervisor::with_strategy(
   &runtime,2,Duration::from_secs(5),RestartStrategy::OneForAll
  );
  let a=sup.add(4,||move|_:u8,_:&ActorContext|ActorDecision::Continue).unwrap();
  let b=sup.add(4,||move|n:u8,_:&ActorContext|{
   if n==99{panic!("budget failure");}
   ActorDecision::Continue
  }).unwrap();
  let c=sup.add(4,||move|_:u8,_:&ActorContext|ActorDecision::Continue).unwrap();
  let ids=[a.id(),b.id(),c.id()];
  b.try_send(99).unwrap();
  let deadline=Instant::now()+Duration::from_secs(3);
  loop{
   if let Err(error)=sup.poll(){
    assert_eq!(error,SupervisorError::RestartLimit);break;
   }
   assert!(Instant::now()<deadline);
   thread::yield_now();
  }
  assert_eq!([a.id(),b.id(),c.id()],ids);
  assert_eq!(sup.poll(),Err(SupervisorError::RestartLimit));
  assert!(a.try_send(1).is_ok(),"healthy child must not be closed");
  assert!(c.try_send(1).is_ok(),"healthy child must not be closed");
  assert_eq!(sup.add(4,||move|_:u8,_:&ActorContext|ActorDecision::Continue)
   .err(),Some(RuntimeError::Shutdown));
 }
 #[test]
 fn ordinary_child_close_does_not_trigger_restart(){
  let runtime=Runtime::new(1,2).unwrap();
  let mut sup=Supervisor::new(&runtime,3,Duration::from_secs(1));
  let addr=sup.add(4,||move|_:(),_:&ActorContext|ActorDecision::Continue).unwrap();
  let id=addr.id();
  let old=addr.0.read().unwrap_or_else(|p|p.into_inner()).clone();
  assert!(old.close());
  assert_eq!(sup.poll(),Ok(0));
  assert_eq!(addr.id(),id);
 }
}
