//! Source-level one-for-one, one-for-all and rest-for-one supervision.
//! Polling driver is explicit; autonomous monitor/event delivery is pending.
//! Closing a child blocks new message admission but does NOT interrupt a
//! handler already executing. This is not a transactional restart barrier.
use std::collections::VecDeque;
use std::panic::{catch_unwind,AssertUnwindSafe};
use std::sync::{Arc,RwLock,mpsc::{self,SyncSender,Receiver}};
use std::time::{Duration,Instant};
use ucell_runtime::{ActorContext,ActorDecision,ActorRef,ActorExit,Runtime,RuntimeError,SendError,SendBatchError,StopReason};

type Handler<M>=Box<dyn FnMut(M,&ActorContext)->ActorDecision+Send+'static>;
type Factory<M>=Arc<dyn Fn()->Handler<M>+Send+Sync>;
trait Child:Send{
 fn needs_restart(&self)->bool;
 fn restart_on_group(&self)->bool;
 fn close(&self);
 fn close_after_drain(&self);
 fn is_quiescent(&self)->bool;
 fn is_healthy(&self)->bool;
 fn restart(&mut self,rt:&Runtime,notify:&SyncSender<ActorExit>)->Result<(),SupervisorError>;
}
struct ChildEntry<M:Send+'static>{
 current:Arc<RwLock<ActorRef<M>>>,
 capacity:usize,
 factory:Factory<M>,
 policy:RestartPolicy,
}
impl<M:Send+'static> Child for ChildEntry<M>{
 fn needs_restart(&self)->bool{
  let reason=self.current.read().unwrap_or_else(|p|p.into_inner())
   .status().stop_reason;
  matches!((self.policy,reason),
   (RestartPolicy::Permanent,Some(StopReason::Panicked|StopReason::HandlerStopped))|
   (RestartPolicy::Transient,Some(StopReason::Panicked)))
 }
 fn restart_on_group(&self)->bool{
  // Temporary children are never revived, even when a sibling fails.
  // An independently stopped child must not be resurrected by a
  // subsequent unrelated group failure.
  let reason=self.current.read().unwrap_or_else(|p|p.into_inner())
   .status().stop_reason;
  !matches!((self.policy,reason),
   (RestartPolicy::Temporary,_)|
   (_,Some(StopReason::ExplicitClose))|
   (RestartPolicy::Transient,Some(StopReason::HandlerStopped)))
 }
 fn close(&self){
  // The close() path may drop queued messages and invoke arbitrary
  // destructors. Never hold the SupervisedRef address lock across it.
  let current=self.current.read().unwrap_or_else(|p|p.into_inner()).clone();
  current.close();
 }
 fn close_after_drain(&self){
  // Clone the selected address before invoking any user exit callback.
  let current=self.current.read().unwrap_or_else(|p|p.into_inner()).clone();
  current.close_after_drain();
 }
 fn is_quiescent(&self)->bool{
  self.current.read().unwrap_or_else(|p|p.into_inner()).is_quiescent()
 }
 fn is_healthy(&self)->bool{
  let status=self.current.read().unwrap_or_else(|p|p.into_inner()).status();
  !status.closed&&!status.drain_requested&&status.stop_reason.is_none()
 }
 fn restart(&mut self,runtime:&Runtime,notify:&SyncSender<ActorExit>)->Result<(),SupervisorError>{
  // A user-provided factory can panic before Runtime::spawn is reached.
  // Catch it so a partially stopped restart batch stays terminal-failed.
  let handler=catch_unwind(AssertUnwindSafe(||(self.factory)()))
   .map_err(|_|SupervisorError::FactoryPanicked)?;
  let replacement=runtime.spawn(self.capacity,handler)
   .map_err(SupervisorError::Spawn)?;
  // Register before publication: an early exit cannot be missed.
  replacement.watch_exit(notify.clone())
   .expect("freshly spawned actor has an empty monitor registry");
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
 /// Batch admission is serialized against supervisor address
 /// replacement exactly like try_send. A rejected Vec is returned
 /// intact for producer-side retry or backpressure.
 pub fn try_send_batch(&self,messages:Vec<M>)->Result<(),SendBatchError<M>>{
  self.0.read().unwrap_or_else(|p|p.into_inner()).try_send_batch(messages)
 }
 /// Non-reserving headroom of the currently published Actor.
 pub fn available_capacity(&self)->usize{
  self.0.read().unwrap_or_else(|p|p.into_inner()).available_capacity()
 }
 /// Administrative, graceful quiescence of the CURRENT Actor only.
 /// Clone the address under the supervisor read lock, then release it
 /// before the close may synchronously publish user exit callbacks.
 pub fn close_after_drain(&self)->bool{
  let current=self.0.read().unwrap_or_else(|p|p.into_inner()).clone();
  current.close_after_drain()
 }
 pub fn id(&self)->ucell_runtime::ActorId{
  self.0.read().unwrap_or_else(|p|p.into_inner()).id()
 }
}
/// Child restart policy for normal handler exits and abnormal panics.
/// ExplicitClose is administrative and never causes an automatic restart.
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum RestartPolicy{
 /// Restart after panic or normal HandlerStopped.
 Permanent,
 /// Restart after panic only. The default, preserving old behavior.
 Transient,
 /// Never restart this child automatically.
 Temporary,
}
/// The affected set of children when one or more satisfy restart policy.
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum RestartStrategy{
 OneForOne,
 OneForAll,
 RestForOne,
}
/// A non-reserving view of an in-progress SEQUENTIAL operator rollout.
/// All values are process-local snapshots; statuses can change on the
/// next management-loop poll or while an old Handler finishes.
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub struct SequentialRestartProgress{
 pub total:usize,
 pub published:usize,
 pub active_child:usize,
 pub remaining_after_active:usize,
 pub awaiting_quiescence:bool,
 /// The last replacement is published but the caller has not yet
 /// authorized touching the next still-live child.
 pub awaiting_approval:bool,
}

#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum SupervisorError{
 RestartLimit,RestartPending,InvalidChildSelection,
 HealthGateNotReady,UnhealthyReplacement,
 Spawn(RuntimeError),FactoryPanicked,Closed
}
/// A stopped group awaits completion of ALL in-flight old handlers.
struct RestartBatch{
 affected:Vec<usize>,
 replace:Vec<usize>,
 began:Instant,
}
pub struct Supervisor<'a>{
 runtime:&'a Runtime,
 children:Vec<Box<dyn Child>>,
 history:VecDeque<Instant>,
 max_restarts:usize,
 window:Duration,
 strategy:RestartStrategy,
 exit_tx:SyncSender<ActorExit>,
 exit_rx:Receiver<ActorExit>,
 pending_batch:Option<RestartBatch>,
 // Sequential rolling restart admits only one old Actor drain at a
 // time. Other Actors remain available until their own turn.
 rolling_remaining:VecDeque<usize>,
 rolling_active:bool,
 rolling_total:usize,
 rolling_published:usize,
 rolling_gate:bool,
 rolling_waiting_approval:bool,
 rolling_last_published:Option<usize>,
 // Every replacement already published in THIS rollout. The health
 // gate checks all of them, not only the most recent child.
 rolling_completed:Vec<usize>,
 // Once a multi-child restart partially fails, never falsely report
 // a healthy tree on future polls. Host must rebuild/stop this tree.
 terminal:Option<SupervisorError>,
 stopped:bool,
}
impl<'a> Supervisor<'a>{
 /// Backward-compatible default: restart only the panicked child.
 pub fn new(runtime:&'a Runtime,max_restarts:usize,within:Duration)->Self{
  Self::with_strategy(runtime,max_restarts,within,RestartStrategy::OneForOne)
 }
 pub fn with_strategy(
  runtime:&'a Runtime,max_restarts:usize,within:Duration,strategy:RestartStrategy
 )->Self{
  let (exit_tx,exit_rx)=mpsc::sync_channel(1);
  Self{runtime,children:Vec::new(),history:VecDeque::new(),
   max_restarts,window:within,strategy,terminal:None,stopped:false,
   exit_tx,exit_rx,pending_batch:None,
   rolling_remaining:VecDeque::new(),rolling_active:false,
   rolling_total:0,rolling_published:0,
   rolling_gate:false,rolling_waiting_approval:false,
   rolling_last_published:None,
   rolling_completed:Vec::new()}
 }
 pub fn strategy(&self)->RestartStrategy{self.strategy}
 /// Panic-isolated initial construction, with a typed supervisor error.
 /// Unlike the legacy add() API, a factory panic cannot unwind the Host.
 pub fn try_add<M,F,H>(&mut self,capacity:usize,factory:F)
 ->Result<SupervisedRef<M>,SupervisorError>
 where
  M:Send+'static,
  F:Fn()->H+Send+Sync+'static,
  H:FnMut(M,&ActorContext)->ActorDecision+Send+'static,
 {
  self.try_add_with_policy(capacity,RestartPolicy::Transient,factory)
 }
 pub fn try_add_with_policy<M,F,H>(
  &mut self,capacity:usize,policy:RestartPolicy,factory:F
 )->Result<SupervisedRef<M>,SupervisorError>
 where
  M:Send+'static,
  F:Fn()->H+Send+Sync+'static,
  H:FnMut(M,&ActorContext)->ActorDecision+Send+'static,
 {
  if self.stopped{return Err(SupervisorError::Closed);}
  if let Some(error)=self.terminal{return Err(error);}
  if self.pending_batch.is_some()||self.rolling_active{
   return Err(SupervisorError::RestartPending);
  }
  let factory:Factory<M>=Arc::new(move||Box::new(factory()));
  // Never publish an address or child spec before both factory and
  // Runtime::spawn have completed successfully.
  let handler=catch_unwind(AssertUnwindSafe(||(factory)()))
   .map_err(|_|SupervisorError::FactoryPanicked)?;
  let actor=self.runtime.spawn(capacity,handler)
   .map_err(SupervisorError::Spawn)?;
  actor.watch_exit(self.exit_tx.clone())
   .expect("freshly spawned actor has no existing monitors");
  let address=Arc::new(RwLock::new(actor));
  self.children.push(Box::new(ChildEntry{
   current:Arc::clone(&address),capacity,factory,policy,
  }));
  Ok(SupervisedRef(address))
 }
 /// Default Transient policy matches the original panics-only API.
 pub fn add<M,F,H>(&mut self,capacity:usize,factory:F)
 ->Result<SupervisedRef<M>,RuntimeError>
 where
  M:Send+'static,
  F:Fn()->H+Send+Sync+'static,
  H:FnMut(M,&ActorContext)->ActorDecision+Send+'static,
 {
  self.add_with_policy(capacity,RestartPolicy::Transient,factory)
 }
 pub fn add_with_policy<M,F,H>(
  &mut self,capacity:usize,policy:RestartPolicy,factory:F
 )->Result<SupervisedRef<M>,RuntimeError>
 where
  M:Send+'static,
  F:Fn()->H+Send+Sync+'static,
  H:FnMut(M,&ActorContext)->ActorDecision+Send+'static,
 {
  if self.stopped||self.terminal.is_some()||
     self.pending_batch.is_some()||self.rolling_active{
   return Err(RuntimeError::Shutdown);
  }
  let factory:Factory<M>=Arc::new(move||Box::new(factory()));
  let actor=self.runtime.spawn(capacity,factory())?;
  actor.watch_exit(self.exit_tx.clone())
   .expect("freshly spawned actor has no existing monitors");
  let address=Arc::new(RwLock::new(actor));
  self.children.push(Box::new(ChildEntry{
   current:Arc::clone(&address),capacity,factory,policy,
  }));
  Ok(SupervisedRef(address))
 }
 /// Manually stage a graceful replacement of ALL current children.
 /// This is a local Actor factory restart, NOT a code/image or state
 /// migration transaction. Existing admitted messages are processed
 /// before the new factory instances become visible at stable addresses.
 ///
 /// Manual request deliberately replaces Temporary children too; unlike
 /// fault policy, it represents an explicit operator action.
 /// The restart budget is checked for the WHOLE batch BEFORE closing
 /// admission on any child. Complete publication is driven by poll().
 /// At most one restart batch may be pending.
 pub fn request_rolling_restart(&mut self)->Result<usize,SupervisorError>{
  if self.stopped{return Err(SupervisorError::Closed);}
  if let Some(error)=self.terminal{return Err(error);}
  if self.pending_batch.is_some()||self.rolling_active{
   return Err(SupervisorError::RestartPending);
  }
  let count=self.children.len();
  if count==0{return Ok(0);}
  let now=Instant::now();
  while self.history.front().is_some_and(|then|
   now.saturating_duration_since(*then)>self.window
  ){self.history.pop_front();}
  if count>self.max_restarts.saturating_sub(self.history.len()){
   return Err(SupervisorError::RestartLimit);
  }
  let all=(0..count).collect::<Vec<_>>();
  // Stage the batch BEFORE requesting drains. Exit callbacks may wake
  // an external management loop but cannot observe a half-planned batch.
  self.pending_batch=Some(RestartBatch{
   affected:all.clone(),replace:all,began:now
  });
  for child in self.children.iter().rev(){child.close_after_drain();}
  Ok(count)
 }
 /// Start a true SEQUENTIAL, low-disruption rolling factory
 /// restart. Only the FIRST old Actor stops accepting new messages.
 /// After that Actor drains and its replacement is published, poll()
 /// requests a drain of the NEXT child. The untouched children remain
 /// online throughout earlier steps.
 ///
 /// Full restart intensity budget is reserved logically up front
 /// (preflight before any drain). A later factory failure is terminal:
 /// this primitive is not an all-or-nothing code-image upgrade.
 /// A return of 0 means there are no registered children.
 pub fn request_sequential_restart(&mut self)->Result<usize,SupervisorError>{
  let all=(0..self.children.len()).collect::<Vec<_>>();
  self.request_sequential_restart_children(&all)
 }
 /// Restart a selected SET of child indices one at a time in caller
 /// order. All indexes are validated and the full restart budget is
 /// checked BEFORE any Actor is asked to drain.
 ///
 /// Callers should select stable indices from the current Supervisor
 /// snapshot; registrations are rejected until the rollout completes.
 /// Repeated or out-of-range child indexes are rejected atomically.
 pub fn request_sequential_restart_children(
  &mut self,children:&[usize],
 )->Result<usize,SupervisorError>{
  self.start_sequential_restart(children,false)
 }
 /// A sequential rollout with an explicit health gate between each
 /// replacement. After each publication, every other selected Actor
 /// remains online until approve_next_sequential_step() is invoked.
 /// Approval checks the last published Actor is still accepting ingress.
 /// It is NOT a substitute for the operator's own service health test.
 pub fn request_sequential_restart_children_gated(
  &mut self,children:&[usize],
 )->Result<usize,SupervisorError>{
  self.start_sequential_restart(children,true)
 }
 fn start_sequential_restart(
  &mut self,children:&[usize],gated:bool
 )->Result<usize,SupervisorError>{
  if self.stopped{return Err(SupervisorError::Closed);}
  if let Some(error)=self.terminal{return Err(error);}
  if self.pending_batch.is_some()||self.rolling_active{
   return Err(SupervisorError::RestartPending);
  }
  let count=children.len();
  if count==0{return Ok(0);}
  let mut unique=std::collections::HashSet::with_capacity(count);
  if children.iter().any(|index|
   *index>=self.children.len()||!unique.insert(*index)
  ){
   return Err(SupervisorError::InvalidChildSelection);
  }
  let now=Instant::now();
  while self.history.front().is_some_and(|then|
   now.saturating_duration_since(*then)>self.window
  ){self.history.pop_front();}
  if count>self.max_restarts.saturating_sub(self.history.len()){
   return Err(SupervisorError::RestartLimit);
  }
  self.rolling_remaining=children[1..].iter().copied().collect();
  self.rolling_active=true;
  self.rolling_total=count;
  self.rolling_published=0;
  self.rolling_gate=gated;
  self.rolling_waiting_approval=false;
  self.rolling_last_published=None;
  self.rolling_completed.clear();
  self.pending_batch=Some(RestartBatch{
   affected:vec![children[0]],replace:vec![children[0]],began:now,
  });
  self.children[children[0]].close_after_drain();
  Ok(count)
 }
 /// Advance a health-gated rollout by exactly ONE next child.
 /// Only the caller may certify external health; this method additionally
 /// refuses to proceed if the last new Actor has already terminated.
 /// A failed approval leaves all yet-unselected Actors untouched.
 pub fn approve_next_sequential_step(&mut self)->Result<usize,SupervisorError>{
  if self.stopped{return Err(SupervisorError::Closed);}
  if let Some(error)=self.terminal{return Err(error);}
  if !self.rolling_active||!self.rolling_waiting_approval{
   return Err(SupervisorError::HealthGateNotReady);
  }
  let last=self.rolling_last_published
   .ok_or(SupervisorError::HealthGateNotReady)?;
  debug_assert_eq!(self.rolling_completed.last(),Some(&last));
  // An earlier approved child may fail before this approval. Never
  // let a healthy last child mask an unhealthy previously published
  // sibling in the same staged rollout.
  if self.rolling_completed.iter()
   .any(|&id|!self.children[id].is_healthy()){
   return Err(SupervisorError::UnhealthyReplacement);
  }
  let next=*self.rolling_remaining.front()
   .ok_or(SupervisorError::HealthGateNotReady)?;
  // Consume the next slot only after all health and state checks.
  self.rolling_remaining.pop_front();
  self.rolling_waiting_approval=false;
  self.rolling_last_published=None;
  self.pending_batch=Some(RestartBatch{
   affected:vec![next],replace:vec![next],began:Instant::now()
  });
  self.children[next].close_after_drain();
  Ok(next)
 }
 /// Cancel ONLY the yet-untouched steps of a paused gated rollout.
 /// Already published new children are not reverted; no external
 /// side effects or CodeImage pins are rolled back by this API.
 pub fn cancel_sequential_remaining(&mut self)->Result<usize,SupervisorError>{
  if !self.rolling_active||!self.rolling_waiting_approval{
   return Err(SupervisorError::HealthGateNotReady);
  }
  let cancelled=self.rolling_remaining.len();
  self.rolling_remaining.clear();
  self.rolling_active=false;
  self.rolling_gate=false;
  self.rolling_waiting_approval=false;
  self.rolling_last_published=None;
  self.rolling_completed.clear();
  self.rolling_total=0;
  self.rolling_published=0;
  Ok(cancelled)
 }
 /// True while an explicitly requested, sequential rolling restart is
 /// in flight (including its last child's quiescence barrier).
 pub fn sequential_restart_pending(&self)->bool{
  self.rolling_active
 }
 /// Snapshot of the current sequential manual rollout for orchestration
 /// and UI. Never treat this as a migration/health success certificate:
 /// only publication and old-Actor quiescence are counted here.
 pub fn sequential_restart_progress(&self)
  ->Option<SequentialRestartProgress>{
  if !self.rolling_active{return None;}
  let (active_child,awaiting_quiescence)=
   if self.rolling_waiting_approval{
    (self.rolling_last_published?,false)
   }else{
    let batch=self.pending_batch.as_ref()?;
    let child=*batch.affected.first()?;
    (child,batch.affected.iter()
     .any(|&id|!self.children[id].is_quiescent()))
   };
  Some(SequentialRestartProgress{
   total:self.rolling_total,
   published:self.rolling_published,
   active_child,
   remaining_after_active:self.rolling_remaining.len(),
   awaiting_quiescence,
   awaiting_approval:self.rolling_waiting_approval,
  })
 }
 /// Invoke periodically from a management loop after a restartable exit.
 /// - OneForOne: each failed child restarts in place.
 /// - OneForAll: if any child fails, all children are stopped and restarted.
 /// - RestForOne: the earliest failed child and all later siblings restart.
 ///
 /// Count each replacement against the sliding-window restart budget.
 /// Check the *whole* batch before closing any healthy sibling.
 /// A Permanent child also triggers restart on HandlerStopped.
 /// Group shutdown does not revive Temporary or ExplicitClose children,
 /// or Transient children which have already exited normally.
 /// Already-running old handlers may finish after close(); therefore this
 /// prototype does not yet provide atomic side-effect fencing.
 pub fn poll(&mut self)->Result<usize,SupervisorError>{
  if self.stopped{return Err(SupervisorError::Closed);}
  if let Some(error)=self.terminal{return Err(error);}
  if self.rolling_waiting_approval{
   // Do not restart an unrelated Actor or advance the release while
   // the operator is evaluating the new child's external health.
   return Ok(0);
  }
  if self.pending_batch.is_none(){
   let failed=self.children.iter().enumerate()
    .filter_map(|(index,child)|child.needs_restart().then_some(index))
    .collect::<Vec<_>>();
   if failed.is_empty(){return Ok(0);}
   let affected=match self.strategy{
    RestartStrategy::OneForOne=>failed,
    RestartStrategy::OneForAll=>(0..self.children.len()).collect(),
    RestartStrategy::RestForOne=>(failed[0]..self.children.len()).collect(),
   };
   let replace=affected.iter().copied()
    .filter(|&index|self.children[index].restart_on_group())
    .collect::<Vec<_>>();
   let now=Instant::now();
   while self.history.front().is_some_and(|then|
    now.saturating_duration_since(*then)>self.window
   ){self.history.pop_front();}
   if replace.len()>self.max_restarts.saturating_sub(self.history.len()){
    self.terminal=Some(SupervisorError::RestartLimit);
    return Err(SupervisorError::RestartLimit);
   }
   // Closes may race an executing handler. None of the replacements
   // become visible until all closed old Actors reach quiescence.
   for &index in affected.iter().rev(){self.children[index].close();}
   self.pending_batch=Some(RestartBatch{affected,replace,began:now});
  }
  if self.pending_batch.as_ref().is_some_and(|batch|
   batch.affected.iter().any(|&index|!self.children[index].is_quiescent())
  ){
   // Do not block an Actor scheduler worker waiting for an old handler.
   return Ok(0);
  }
  let batch=self.pending_batch.take().expect("restart batch was created");
  // Charge restart intensity at actual publication, not at the start
  // of an arbitrarily long old-handler shutdown.
  let restarted_at=Instant::now();
  while self.history.front().is_some_and(|then|
   restarted_at.saturating_duration_since(*then)>self.window
  ){self.history.pop_front();}
  let last_replaced=batch.replace.last().copied();
  let mut restarted=0;
  for index in batch.replace{
   if let Err(error)=self.children[index].restart(self.runtime,&self.exit_tx){
    self.terminal=Some(error);
    self.rolling_remaining.clear();
    self.rolling_active=false;
    self.rolling_total=0;
    self.rolling_published=0;
    self.rolling_gate=false;
    self.rolling_waiting_approval=false;
    self.rolling_last_published=None;
    self.rolling_completed.clear();
    // A partially completed restart may have published new Actors.
    // Seal every child admission on a terminal batch failure.
    for child in self.children.iter().rev(){child.close();}
    return Err(error);
   }
   self.history.push_back(restarted_at);
   restarted+=1;
  }
  if self.rolling_active{
   self.rolling_published+=restarted;
   if let Some(id)=last_replaced{self.rolling_completed.push(id);}
   if self.rolling_gate&&!self.rolling_remaining.is_empty(){
    // Only the operator's explicit approval may close the next Actor.
    self.rolling_waiting_approval=true;
    self.rolling_last_published=last_replaced;
   }else if let Some(next)=self.rolling_remaining.pop_front(){
    // Publish step N before touching step N+1. Its still-current
    // sibling remains fully addressable until this exact point.
    self.pending_batch=Some(RestartBatch{
     affected:vec![next],replace:vec![next],began:Instant::now(),
    });
    self.children[next].close_after_drain();
   }else{
    self.rolling_active=false;
    self.rolling_gate=false;
    self.rolling_waiting_approval=false;
    self.rolling_last_published=None;
    self.rolling_completed.clear();
   }
  }
  Ok(restarted)
 }
 /// Wait on a single bounded, coalesced exit notification instead of
 /// timer-polling every child. Always scan statuses after wakeup; channel
 /// messages can refer to retired Actor IDs or coalesce multiple exits.
 /// This is a Host management-thread API, never call it from an Actor
 /// worker with an unbounded timeout.
 pub fn wait_and_poll(&mut self,timeout:Duration)->Result<usize,SupervisorError>{
  let count=self.poll()?;
  // A health-gated rollout is awaiting an external *management* action,
  // not an Actor exit. Sleeping on the exit Condvar here would delay the
  // deployment controller's approval and would provide no useful wakeup.
  if count!=0||self.rolling_waiting_approval{return Ok(count);}
  let _=self.exit_rx.recv_timeout(timeout);
  self.poll()
 }
 /// Stop supervision and close child message admission. Repeated
 /// shutdown is idempotent; in-flight handlers are NOT preempted.
 pub fn shutdown(&mut self){
  if self.stopped{return;}
  self.stopped=true;
  self.pending_batch=None;
  self.rolling_remaining.clear();
  self.rolling_active=false;
  self.rolling_total=0;
  self.rolling_published=0;
  self.rolling_gate=false;
  self.rolling_waiting_approval=false;
  self.rolling_last_published=None;
  self.rolling_completed.clear();
  for child in self.children.iter().rev(){child.close();}
 }
 pub fn is_stopped(&self)->bool{self.stopped}
 /// Age of a restart batch currently waiting for old Actors to stop.
 /// A long interval signals a stuck handler or pending destructor.
 pub fn pending_restart_age(&self)->Option<Duration>{
  self.pending_batch.as_ref().map(|batch|batch.began.elapsed())
 }
 pub fn child_count(&self)->usize{self.children.len()}
}
impl Drop for Supervisor<'_>{
 fn drop(&mut self){self.shutdown();}
}
#[cfg(test)]
mod tests{
 use super::*;
 use std::{sync::atomic::{AtomicUsize,Ordering},thread};
 /// poll() is deliberately NON-blocking: a drain-closed old Actor only
 /// becomes quiescent after a scheduler worker finishes its queued
 /// messages. A test must therefore await publication with a bounded
 /// retry instead of assuming one poll() publishes immediately.
 fn poll_until_published(sup:&mut Supervisor<'_>)->usize{
  for _ in 0..400{
   match sup.poll(){
    Ok(0)=>thread::sleep(Duration::from_millis(5)),
    Ok(n)=>return n,
    Err(error)=>panic!("supervisor poll failed: {error:?}"),
   }
  }
  0
 }
 #[test]
 fn supervised_address_batches_and_admin_drain_do_not_autorestart(){
  use std::sync::mpsc;
  let runtime=Runtime::new(1,1).unwrap();
  let mut supervisor=Supervisor::new(&runtime,3,Duration::from_secs(5));
  let (started_tx,started_rx)=mpsc::channel();
  let (resume_tx,resume_rx)=mpsc::channel();
  let rx=Arc::new(std::sync::Mutex::new(resume_rx));
  let count=Arc::new(AtomicUsize::new(0));
  let watch=Arc::clone(&count);
  let address=supervisor.add_with_policy(4,RestartPolicy::Permanent,move||{
   let notify=started_tx.clone();
   let rx=Arc::clone(&rx);
   let count=Arc::clone(&watch);
   move|value:u32,_:&ActorContext|{
    notify.send(value).unwrap();
    rx.lock().unwrap().recv().unwrap();
    count.fetch_add(1,Ordering::SeqCst);
    ActorDecision::Continue
   }
  }).unwrap();
  let original=address.id();
  address.try_send(1).unwrap();
  assert_eq!(started_rx.recv_timeout(Duration::from_secs(2)),Ok(1));
  assert_eq!(address.available_capacity(),4);
  address.try_send_batch(vec![2,3]).unwrap();
  assert!(address.close_after_drain());
  assert!(!address.close_after_drain());
  assert_eq!(address.available_capacity(),0);
  assert!(matches!(address.try_send(4),Err(SendError::Closed(4))));
  resume_tx.send(()).unwrap();
  assert_eq!(started_rx.recv_timeout(Duration::from_secs(2)),Ok(2));
  resume_tx.send(()).unwrap();
  assert_eq!(started_rx.recv_timeout(Duration::from_secs(2)),Ok(3));
  resume_tx.send(()).unwrap();
  let deadline=Instant::now()+Duration::from_secs(4);
  while count.load(Ordering::SeqCst)!=3{
   assert!(Instant::now()<deadline);
   thread::yield_now();
  }
  assert_eq!(supervisor.poll(),Ok(0));
  assert_eq!(address.id(),original,
   "administrative graceful close must not trigger Permanent restart");
  supervisor.shutdown();
 }
 #[test]
 fn sequential_restart_progress_tracks_quiescence_and_publications(){
  let runtime=Runtime::new(1,1).unwrap();
  let mut sup=Supervisor::new(&runtime,4,Duration::from_secs(10));
  for _ in 0..3{
   sup.add(2,||move|_:(),_:&ActorContext|ActorDecision::Continue)
    .unwrap();
  }
  assert_eq!(sup.sequential_restart_progress(),None);
  assert_eq!(sup.request_sequential_restart_children(&[2,0]),Ok(2));
  let first=sup.sequential_restart_progress().unwrap();
  assert_eq!(first.total,2);
  assert_eq!(first.published,0);
  assert_eq!(first.active_child,2);
  assert_eq!(first.remaining_after_active,1);
  let deadline=Instant::now()+Duration::from_secs(4);
  assert_eq!(sup.poll(),Ok(1));
  assert_eq!(sup.sequential_restart_progress().unwrap().published,1);
  assert_eq!(sup.sequential_restart_progress().unwrap().active_child,0);
  while sup.sequential_restart_pending(){
   let _=sup.poll().unwrap();
   assert!(Instant::now()<deadline);
   thread::yield_now();
  }
  assert_eq!(sup.sequential_restart_progress(),None);
  sup.shutdown();
 }
 #[test]
 fn gated_management_wait_returns_immediately_while_approval_is_pending(){
  let runtime=Runtime::new(1,1).unwrap();
  let mut sup=Supervisor::new(&runtime,3,Duration::from_secs(10));
  for _ in 0..2{
   sup.add(2,||move|_:(),_:&ActorContext|ActorDecision::Continue)
    .unwrap();
  }
  sup.request_sequential_restart_children_gated(&[0,1]).unwrap();
  assert_eq!(sup.poll(),Ok(1));
  assert!(sup.sequential_restart_progress().unwrap().awaiting_approval);
  let start=Instant::now();
  assert_eq!(sup.wait_and_poll(Duration::from_secs(2)),Ok(0));
  assert!(start.elapsed()<Duration::from_secs(1),
   "a paused health gate must not block on the Actor exit channel");
  assert_eq!(sup.cancel_sequential_remaining(),Ok(1));
  sup.shutdown();
 }
 #[test]
 fn gated_rollout_stops_between_publications_until_approved(){
  let runtime=Runtime::new(2,1).unwrap();
  let mut sup=Supervisor::new(&runtime,5,Duration::from_secs(10));
  let a=sup.add(4,||move|_:u8,_:&ActorContext|ActorDecision::Continue)
   .unwrap();
  let b=sup.add(4,||move|_:u8,_:&ActorContext|ActorDecision::Continue)
   .unwrap();
  let c=sup.add(4,||move|_:u8,_:&ActorContext|ActorDecision::Continue)
   .unwrap();
  let originals=[a.id(),b.id(),c.id()];
  assert_eq!(sup.request_sequential_restart_children_gated(&[2,0,1]),Ok(3));
  assert_eq!(sup.poll(),Ok(1));
  let progress=sup.sequential_restart_progress().unwrap();
  assert_eq!((progress.total,progress.published,progress.active_child),
   (3,1,2));
  assert!(progress.awaiting_approval);
  assert!(!progress.awaiting_quiescence);
  assert_eq!(sup.poll(),Ok(0));
  assert_eq!([a.id(),b.id()],[originals[0],originals[1]]);
  assert!(a.try_send(1).is_ok());
  assert!(b.try_send(2).is_ok());
  assert_eq!(sup.approve_next_sequential_step(),Ok(0));
  assert_eq!(sup.approve_next_sequential_step(),
   Err(SupervisorError::HealthGateNotReady));
  let published=poll_until_published(&mut sup);
  assert_eq!(published,1,
   "approving step 0 must publish exactly the next gated child");
  assert_ne!(a.id(),originals[0]);
  assert_eq!(b.id(),originals[1]);
  assert_eq!(sup.sequential_restart_progress().unwrap().published,2);
  assert!(sup.sequential_restart_progress().unwrap().awaiting_approval);
  assert_eq!(sup.approve_next_sequential_step(),Ok(1));
  assert_eq!(poll_until_published(&mut sup),1);
  assert_ne!(b.id(),originals[1]);
  assert!(!sup.sequential_restart_pending());
  assert_eq!(sup.sequential_restart_progress(),None);
  sup.shutdown();
 }
 #[test]
 fn gate_rechecks_all_previous_replacements_not_only_last(){
  let runtime=Runtime::new(2,1).unwrap();
  let mut sup=Supervisor::new(&runtime,5,Duration::from_secs(10));
  let a=sup.add_with_policy(3,RestartPolicy::Temporary,
   ||move|_:u8,_:&ActorContext|ActorDecision::Stop).unwrap();
  let _b=sup.add(3,||move|_:u8,_:&ActorContext|
   ActorDecision::Continue).unwrap();
  let c=sup.add(3,||move|_:u8,_:&ActorContext|
   ActorDecision::Continue).unwrap();
  let old_c=c.id();
  sup.request_sequential_restart_children_gated(&[0,1,2]).unwrap();
  assert_eq!(sup.poll(),Ok(1));
  assert_eq!(sup.approve_next_sequential_step(),Ok(1));
  assert_eq!(sup.poll(),Ok(1));
  a.try_send(1).unwrap();
  let deadline=Instant::now()+Duration::from_secs(3);
  while !a.0.read().unwrap().is_quiescent(){
   assert!(Instant::now()<deadline);
   thread::yield_now();
  }
  assert_eq!(sup.approve_next_sequential_step(),
   Err(SupervisorError::UnhealthyReplacement));
  assert_eq!(c.id(),old_c);
  assert!(c.try_send(4).is_ok());
  assert_eq!(sup.cancel_sequential_remaining(),Ok(1));
  sup.shutdown();
 }
 #[test]
 fn gated_rollout_can_cancel_untouched_children(){
  let runtime=Runtime::new(2,1).unwrap();
  let mut sup=Supervisor::new(&runtime,4,Duration::from_secs(10));
  let a=sup.add(2,||move|_:u8,_:&ActorContext|ActorDecision::Continue)
   .unwrap();
  let b=sup.add(2,||move|_:u8,_:&ActorContext|ActorDecision::Continue)
   .unwrap();
  let c=sup.add(2,||move|_:u8,_:&ActorContext|ActorDecision::Continue)
   .unwrap();
  let old_b=b.id();let old_c=c.id();let old_a=a.id();
  sup.request_sequential_restart_children_gated(&[0,1,2]).unwrap();
  assert_eq!(sup.poll(),Ok(1));
  assert_eq!(sup.cancel_sequential_remaining(),Ok(2));
  assert!(!sup.sequential_restart_pending());
  assert_ne!(a.id(),old_a);
  assert_eq!(b.id(),old_b);
  assert_eq!(c.id(),old_c);
  assert_eq!(sup.approve_next_sequential_step(),
   Err(SupervisorError::HealthGateNotReady));
  assert!(b.try_send(1).is_ok());
  assert!(c.try_send(1).is_ok());
  sup.shutdown();
 }
 #[test]
 fn gated_rollout_rejects_unhealthy_last_replacement(){
  let runtime=Runtime::new(1,1).unwrap();
  let mut sup=Supervisor::new(&runtime,3,Duration::from_secs(10));
  let first=sup.add_with_policy(3,RestartPolicy::Temporary,
   ||move|_:u8,_:&ActorContext|ActorDecision::Stop).unwrap();
  let second=sup.add(3,||move|_:u8,_:&ActorContext|
   ActorDecision::Continue).unwrap();
  let previous=second.id();
  sup.request_sequential_restart_children_gated(&[0,1]).unwrap();
  assert_eq!(sup.poll(),Ok(1));
  first.try_send(3).unwrap();
  let deadline=Instant::now()+Duration::from_secs(3);
  while !first.0.read().unwrap().is_quiescent(){
   assert!(Instant::now()<deadline);
   thread::yield_now();
  }
  assert_eq!(sup.approve_next_sequential_step(),
   Err(SupervisorError::UnhealthyReplacement));
  assert_eq!(second.id(),previous);
  assert!(second.try_send(5).is_ok());
  assert_eq!(sup.cancel_sequential_remaining(),Ok(1));
  sup.shutdown();
 }
 #[test]
 fn selected_sequential_rollout_preserves_unselected_actor_addresses(){
  let runtime=Runtime::new(2,1).unwrap();
  let mut sup=Supervisor::new(&runtime,4,Duration::from_secs(10));
  let a=sup.add(4,||move|_:u64,_:&ActorContext|ActorDecision::Continue)
   .unwrap();
  let b=sup.add(4,||move|_:u64,_:&ActorContext|ActorDecision::Continue)
   .unwrap();
  let c=sup.add(4,||move|_:u64,_:&ActorContext|ActorDecision::Continue)
   .unwrap();
  let original=[a.id(),b.id(),c.id()];
  assert_eq!(sup.request_sequential_restart_children(&[2,0]),Ok(2));
  assert_eq!(sup.try_add(4,||move|_:(),_:&ActorContext|
   ActorDecision::Continue).err(),Some(SupervisorError::RestartPending));
  assert_eq!(sup.request_sequential_restart_children(&[1]),
   Err(SupervisorError::RestartPending));
  let deadline=Instant::now()+Duration::from_secs(4);
  let mut published=0usize;
  while sup.sequential_restart_pending(){
   published+=sup.poll().unwrap();
   assert!(Instant::now()<deadline);
   thread::yield_now();
  }
  assert_eq!(published,2);
  assert_ne!(a.id(),original[0]);
  assert_eq!(b.id(),original[1]);
  assert_ne!(c.id(),original[2]);
  assert!(a.try_send(1).is_ok());
  assert!(b.try_send(1).is_ok());
  assert!(c.try_send(1).is_ok());
  sup.shutdown();
 }
 #[test]
 fn invalid_sequential_selection_is_rejected_before_closing_ingress(){
  let runtime=Runtime::new(1,1).unwrap();
  let mut sup=Supervisor::new(&runtime,3,Duration::from_secs(10));
  let actor=sup.add(4,||move|_:u64,_:&ActorContext|
   ActorDecision::Continue).unwrap();
  let original=actor.id();
  assert_eq!(sup.request_sequential_restart_children(&[0,0]),
   Err(SupervisorError::InvalidChildSelection));
  assert_eq!(sup.request_sequential_restart_children(&[1]),
   Err(SupervisorError::InvalidChildSelection));
  assert_eq!(sup.request_sequential_restart_children(&[]),Ok(0));
  assert_eq!(actor.id(),original);
  assert!(actor.try_send(3).is_ok());
  sup.shutdown();
 }
 #[test]
 fn sequential_restart_preserves_other_actor_admission_until_its_turn(){
  use std::sync::mpsc;
  let runtime=Runtime::new(2,1).unwrap();
  let mut sup=Supervisor::new(&runtime,4,Duration::from_secs(10));
  let (started_tx,started_rx)=mpsc::channel();
  let (resume_tx,resume_rx)=mpsc::channel();
  let waits=Arc::new(std::sync::Mutex::new(resume_rx));
  let a=sup.add(3,move||{
   let tx=started_tx.clone();
   let waits=Arc::clone(&waits);
   move|_:u8,_:&ActorContext|{
    tx.send(()).unwrap();
    waits.lock().unwrap().recv().unwrap();
    ActorDecision::Continue
   }
  }).unwrap();
  let served=Arc::new(AtomicUsize::new(0));
  let count=Arc::clone(&served);
  let b=sup.add(3,move||{
   let count=Arc::clone(&count);
   move|_:u8,_:&ActorContext|{
    count.fetch_add(1,Ordering::SeqCst);
    ActorDecision::Continue
   }
  }).unwrap();
  let old_a=a.id();
  let old_b=b.id();
  a.try_send(1).unwrap();
  started_rx.recv_timeout(Duration::from_secs(3)).unwrap();
  assert_eq!(sup.request_sequential_restart(),Ok(2));
  assert!(sup.sequential_restart_pending());
  assert_eq!(sup.request_rolling_restart(),Err(SupervisorError::RestartPending));
  assert!(matches!(a.try_send(2),Err(SendError::Closed(2))));
  b.try_send(9).unwrap(); // B stays online while A is draining.
  let deadline=Instant::now()+Duration::from_secs(3);
  while served.load(Ordering::SeqCst)!=1{
   assert!(Instant::now()<deadline);
   thread::yield_now();
  }
  assert_eq!(sup.poll(),Ok(0));
  assert_eq!(a.id(),old_a);
  assert_eq!(b.id(),old_b);
  resume_tx.send(()).unwrap();
  let deadline=Instant::now()+Duration::from_secs(4);
  while sup.poll().unwrap()==0{
   assert!(Instant::now()<deadline);
   thread::yield_now();
  }
  assert_ne!(a.id(),old_a);
  assert_eq!(b.id(),old_b,"B cannot switch before A is published");
  let deadline=Instant::now()+Duration::from_secs(4);
  while sup.poll().unwrap()==0{
   assert!(Instant::now()<deadline);
   thread::yield_now();
  }
  assert_ne!(b.id(),old_b);
  assert!(!sup.sequential_restart_pending());
  assert!(a.try_send(3).is_ok());
  assert!(b.try_send(3).is_ok());
  resume_tx.send(()).unwrap();
  sup.shutdown();
 }
 #[test]
 fn sequential_restart_budget_failure_keeps_entire_tree_available(){
  let runtime=Runtime::new(1,1).unwrap();
  let mut sup=Supervisor::new(&runtime,1,Duration::from_secs(10));
  let a=sup.add(3,||move|_:u8,_:&ActorContext|ActorDecision::Continue)
   .unwrap();
  let b=sup.add(3,||move|_:u8,_:&ActorContext|ActorDecision::Continue)
   .unwrap();
  assert_eq!(sup.request_sequential_restart(),Err(SupervisorError::RestartLimit));
  assert!(!sup.sequential_restart_pending());
  assert!(a.try_send(1).is_ok());
  assert!(b.try_send(2).is_ok());
  sup.shutdown();
 }
 #[test]
 fn rolling_restart_waits_for_all_old_handlers_before_any_publication(){
  use std::sync::mpsc;
  let runtime=Runtime::new(2,1).unwrap();
  let mut sup=Supervisor::with_strategy(
   &runtime,4,Duration::from_secs(10),RestartStrategy::OneForAll
  );
  let (started_a,rx_a)=mpsc::channel();
  let (release_a_tx,release_a_rx)=mpsc::channel();
  let blocked_a=Arc::new(std::sync::Mutex::new(release_a_rx));
  let a=sup.add(4,move||{
   let signal=started_a.clone();
   let blocked=Arc::clone(&blocked_a);
   move|_:(),_:&ActorContext|{
    signal.send(()).unwrap();
    blocked.lock().unwrap().recv().unwrap();
    ActorDecision::Continue
   }
  }).unwrap();
  let (started_b,rx_b)=mpsc::channel();
  let (release_b_tx,release_b_rx)=mpsc::channel();
  let blocked_b=Arc::new(std::sync::Mutex::new(release_b_rx));
  let b=sup.add(4,move||{
   let signal=started_b.clone();
   let blocked=Arc::clone(&blocked_b);
   move|_:(),_:&ActorContext|{
    signal.send(()).unwrap();
    blocked.lock().unwrap().recv().unwrap();
    ActorDecision::Continue
   }
  }).unwrap();
  a.try_send(()).unwrap();
  b.try_send(()).unwrap();
  rx_a.recv_timeout(Duration::from_secs(3)).unwrap();
  rx_b.recv_timeout(Duration::from_secs(3)).unwrap();
  let old_a=a.id();
  let old_b=b.id();
  assert_eq!(sup.request_rolling_restart(),Ok(2));
  release_a_tx.send(()).unwrap();
  let deadline=Instant::now()+Duration::from_secs(3);
  while !a.0.read().unwrap().is_quiescent(){
   assert!(Instant::now()<deadline);
   thread::yield_now();
  }
  assert_eq!(sup.poll(),Ok(0));
  assert_eq!(a.id(),old_a);
  assert_eq!(b.id(),old_b,
   "still-running sibling must block ALL replacement publications");
  release_b_tx.send(()).unwrap();
  let deadline=Instant::now()+Duration::from_secs(4);
  while sup.poll().unwrap()==0{
   assert!(Instant::now()<deadline);
   thread::yield_now();
  }
  assert_ne!(a.id(),old_a);
  assert_ne!(b.id(),old_b);
  sup.shutdown();
 }
 #[test]
 fn rolling_restart_drains_existing_messages_before_address_swap(){
  use std::sync::mpsc;
  let runtime=Runtime::new(2,1).unwrap();
  let mut supervisor=Supervisor::new(&runtime,4,Duration::from_secs(10));
  let (seen_tx,seen_rx)=mpsc::channel();
  let (release_tx,release_rx)=mpsc::channel();
  let releases=Arc::new(std::sync::Mutex::new(release_rx));
  let seen=Arc::new(AtomicUsize::new(0));
  let count=Arc::clone(&seen);
  let addr=supervisor.add_with_policy(4,RestartPolicy::Temporary,move||{
   let tx=seen_tx.clone();
   let releases=Arc::clone(&releases);
   let count=Arc::clone(&count);
   move|message:u64,_:&ActorContext|{
    tx.send(message).unwrap();
    releases.lock().unwrap().recv().unwrap();
    count.fetch_add(1,Ordering::SeqCst);
    ActorDecision::Continue
   }
  }).unwrap();
  let old=addr.id();
  addr.try_send(1).unwrap();
  assert_eq!(seen_rx.recv_timeout(Duration::from_secs(3)),Ok(1));
  addr.try_send_batch(vec![2,3]).unwrap();
  assert_eq!(supervisor.request_rolling_restart(),Ok(1));
  assert_eq!(supervisor.request_rolling_restart(),
   Err(SupervisorError::RestartPending));
  assert_eq!(supervisor.poll(),Ok(0));
  assert_eq!(addr.id(),old);
  assert!(matches!(addr.try_send(4),Err(SendError::Closed(4))));
  release_tx.send(()).unwrap();
  assert_eq!(seen_rx.recv_timeout(Duration::from_secs(3)),Ok(2));
  assert_eq!(supervisor.poll(),Ok(0));
  release_tx.send(()).unwrap();
  assert_eq!(seen_rx.recv_timeout(Duration::from_secs(3)),Ok(3));
  release_tx.send(()).unwrap();
  let deadline=Instant::now()+Duration::from_secs(4);
  while supervisor.poll().unwrap()==0{
   assert!(Instant::now()<deadline,"graceful restart timed out");
   thread::yield_now();
  }
  assert_ne!(addr.id(),old);
  assert_eq!(seen.load(Ordering::SeqCst),3);
  assert!(addr.try_send(5).is_ok());
  release_tx.send(()).unwrap();
  supervisor.shutdown();
 }
 #[test]
 fn rolling_restart_rejected_by_budget_does_not_close_existing_actor(){
  let runtime=Runtime::new(1,1).unwrap();
  let mut supervisor=Supervisor::new(&runtime,0,Duration::from_secs(10));
  let addr=supervisor.add(4,||move|_:u64,_:&ActorContext|
   ActorDecision::Continue).unwrap();
  assert_eq!(supervisor.request_rolling_restart(),
   Err(SupervisorError::RestartLimit));
  assert!(addr.try_send(42).is_ok());
  supervisor.shutdown();
 }
 #[test]
 fn rolling_restart_of_empty_supervisor_is_a_noop(){
  let runtime=Runtime::new(1,1).unwrap();
  let mut supervisor=Supervisor::new(&runtime,2,Duration::from_secs(10));
  assert_eq!(supervisor.request_rolling_restart(),Ok(0));
  assert_eq!(supervisor.poll(),Ok(0));
 }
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

 #[test]
 fn restart_policy_distinguishes_normal_panic_and_admin_close(){
  let runtime=Runtime::new(3,4).unwrap();
  let mut sup=Supervisor::new(&runtime,4,Duration::from_secs(3));
  let permanent=sup.add_with_policy(4,RestartPolicy::Permanent,
   ||move|_:(),_:&ActorContext|ActorDecision::Stop).unwrap();
  let transient=sup.add_with_policy(4,RestartPolicy::Transient,
   ||move|_:(),_:&ActorContext|ActorDecision::Stop).unwrap();
  let temporary=sup.add_with_policy(4,RestartPolicy::Temporary,
   ||move|_:(),_:&ActorContext|->ActorDecision{panic!("temporary")}).unwrap();
  let orig=[permanent.id(),transient.id(),temporary.id()];
  permanent.try_send(()).unwrap();
  transient.try_send(()).unwrap();
  temporary.try_send(()).unwrap();
  // Wait for all child handlers to stop before checking policy.
  let until=Instant::now()+Duration::from_secs(3);
  loop{
   let stopped=[&permanent,&transient,&temporary].iter().all(|addr|
    addr.0.read().unwrap_or_else(|p|p.into_inner()).status().closed
   );
   if stopped{break;}
   assert!(Instant::now()<until);
   thread::yield_now();
  }
  assert_eq!(sup.poll(),Ok(1));
  assert_ne!(permanent.id(),orig[0]);
  assert_eq!(transient.id(),orig[1]);
  assert_eq!(temporary.id(),orig[2]);
  assert_eq!(sup.poll(),Ok(0));
  // Even Permanent cannot undo an explicit administrative stop.
  let new_actor=permanent.0.read().unwrap_or_else(|p|p.into_inner()).clone();
  new_actor.close();
  assert_eq!(sup.poll(),Ok(0));
 }

 #[test]
 fn one_for_all_never_resurrects_temporary_or_explicitly_closed_children(){
  let runtime=Runtime::new(3,4).unwrap();
  let mut sup=Supervisor::with_strategy(
   &runtime,3,Duration::from_secs(5),RestartStrategy::OneForAll
  );
  let trigger=sup.add(4,||move|n:u8,_:&ActorContext|{
   if n==99{panic!("trigger");}
   ActorDecision::Continue
  }).unwrap();
  let temporary=sup.add_with_policy(4,RestartPolicy::Temporary,
   ||move|_:u8,_:&ActorContext|ActorDecision::Continue).unwrap();
  let administrative=sup.add_with_policy(4,RestartPolicy::Permanent,
   ||move|_:u8,_:&ActorContext|ActorDecision::Continue).unwrap();
  let old=[trigger.id(),temporary.id(),administrative.id()];
  let closed=administrative.0.read()
   .unwrap_or_else(|p|p.into_inner()).clone();
  assert!(closed.close());
  trigger.try_send(99).unwrap();
  let deadline=Instant::now()+Duration::from_secs(3);
  loop{
   let count=sup.poll().unwrap();
   if count>0{
    assert_eq!(count,1,"only the trigger should be replaced");
    break;
   }
   assert!(Instant::now()<deadline);
   thread::yield_now();
  }
  assert_ne!(trigger.id(),old[0]);
  assert_eq!(temporary.id(),old[1]);
  assert_eq!(administrative.id(),old[2]);
  assert!(matches!(temporary.try_send(1),Err(SendError::Closed(1))));
  assert!(matches!(administrative.try_send(1),Err(SendError::Closed(1))));
  assert_eq!(sup.poll(),Ok(0));
 }

 #[test]
 fn restart_factory_panic_is_isolated_and_terminal(){
  let runtime=Runtime::new(2,4).unwrap();
  let attempts=Arc::new(AtomicUsize::new(0));
  let counter=Arc::clone(&attempts);
  let mut sup=Supervisor::new(&runtime,2,Duration::from_secs(3));
  let actor=sup.add(4,move||{
   let index=counter.fetch_add(1,Ordering::SeqCst);
   if index!=0{panic!("restart factory panicked");}
   move|_:(),_:&ActorContext|->ActorDecision{panic!("handler panic")}
  }).unwrap();
  actor.try_send(()).unwrap();
  let deadline=Instant::now()+Duration::from_secs(3);
  loop{
   match sup.poll(){
    Err(SupervisorError::FactoryPanicked)=>break,
    Ok(0)=>{},
    other=>panic!("unexpected restart result: {other:?}"),
   }
   assert!(Instant::now()<deadline);
   thread::yield_now();
  }
  assert_eq!(attempts.load(Ordering::SeqCst),2);
  assert_eq!(sup.poll(),Err(SupervisorError::FactoryPanicked));
 }

 #[test]
 fn supervisor_shutdown_and_drop_close_remaining_child_addresses(){
  let runtime=Runtime::new(2,4).unwrap();
  let child= {
   let mut sup=Supervisor::new(&runtime,4,Duration::from_secs(4));
   let address=sup.add(4,||move|_:u8,_:&ActorContext|ActorDecision::Continue).unwrap();
   assert!(!sup.is_stopped());
   sup.shutdown();
   sup.shutdown(); // must be idempotent
   assert!(sup.is_stopped());
   assert_eq!(sup.poll(),Err(SupervisorError::Closed));
   assert!(matches!(sup.add(4,||move|_:u8,_:&ActorContext|
    ActorDecision::Continue),Err(RuntimeError::Shutdown)));
   address
  };
  assert!(matches!(child.try_send(1),Err(SendError::Closed(1))));
  let another={
   let mut sup=Supervisor::new(&runtime,4,Duration::from_secs(4));
   sup.add(4,||move|_:u8,_:&ActorContext|ActorDecision::Continue).unwrap()
  };
  assert!(matches!(another.try_send(2),Err(SendError::Closed(2))),
   "dropping the supervisor must release its owned Actor children");
 }

 #[test]
 fn checked_initial_factory_panic_does_not_publish_partial_child(){
  let runtime=Runtime::new(2,4).unwrap();
  let mut sup=Supervisor::new(&runtime,3,Duration::from_secs(3));
  let denied=sup.try_add(4,||->fn(u8,&ActorContext)->ActorDecision{
   panic!("initial child factory failed")
  });
  assert!(matches!(denied,Err(SupervisorError::FactoryPanicked)));
  assert_eq!(sup.child_count(),0);
  assert_eq!(sup.poll(),Ok(0));
  let child=sup.try_add(4,||move|_:u8,_:&ActorContext|
   ActorDecision::Continue).unwrap();
  assert!(child.try_send(1).is_ok());
  assert_eq!(sup.child_count(),1);
  sup.shutdown();
  assert!(matches!(sup.try_add(4,||move|_:u8,_:&ActorContext|
   ActorDecision::Continue),Err(SupervisorError::Closed)));
 }

 #[test]
 fn group_restart_waits_for_quiescence_without_polling(){
  use std::sync::atomic::{AtomicBool,Ordering};
  let runtime=Runtime::new(3,1).unwrap();
  let mut sup=Supervisor::with_strategy(
   &runtime,4,Duration::from_secs(5),RestartStrategy::OneForAll
  );
  let executing=Arc::new(AtomicBool::new(false));
  let release=Arc::new(AtomicBool::new(false));
  let entered=Arc::clone(&executing);
  let can_finish=Arc::clone(&release);
  let worker=sup.try_add(3,move||{
   let started=Arc::clone(&entered);
   let permit=Arc::clone(&can_finish);
   move|_:u8,_:&ActorContext|{
    started.store(true,Ordering::Release);
    while !permit.load(Ordering::Acquire){
     thread::sleep(Duration::from_millis(1));
    }
    ActorDecision::Continue
   }
  }).unwrap();
  let failing=sup.try_add(3,||move|_:u8,_:&ActorContext|->ActorDecision{
   panic!("trigger group restart")
  }).unwrap();
  let old=worker.id();
  worker.try_send(1).unwrap();
  let deadline=Instant::now()+Duration::from_secs(3);
  while !executing.load(Ordering::Acquire){
   assert!(Instant::now()<deadline);thread::yield_now();
  }
  failing.try_send(1).unwrap();
  while sup.poll().unwrap()==0{
   assert!(Instant::now()<deadline);
   // While the old worker runs, a replacement MUST NOT be published.
   assert_eq!(worker.id(),old);
   if sup.pending_batch.is_some(){break;}
   thread::yield_now();
  }
  assert!(sup.pending_batch.is_some());
  assert_eq!(worker.id(),old);
  assert_eq!(sup.wait_and_poll(Duration::from_millis(10)),Ok(0));
  release.store(true,Ordering::Release);
  assert_eq!(sup.wait_and_poll(Duration::from_secs(2)),Ok(2));
  assert_ne!(worker.id(),old);
 }
}
