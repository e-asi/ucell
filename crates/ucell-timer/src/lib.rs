//! Dedicated bounded timer service with cancellation and ordered deadlines.
//! Timer callbacks must be nonblocking; delivery is at-most-once (not durable).
use std::collections::{BTreeMap,HashMap};
use std::sync::atomic::{AtomicU64,Ordering};
use std::sync::{Arc,Condvar,Mutex,MutexGuard};
use std::thread::{self,JoinHandle};
use std::time::{Duration,Instant};
use ucell_runtime::{ActorRef,SendError};

fn lock<T>(m:&Mutex<T>)->MutexGuard<'_,T>{
 m.lock().unwrap_or_else(|poisoned|poisoned.into_inner())
}
type Action=Box<dyn FnOnce()+Send+'static>;
struct State{
 entries:BTreeMap<(Instant,u64),Action>,
 index:HashMap<u64,Instant>,
 stopping:bool,
}
struct Shared{
 state:Mutex<State>,wake:Condvar,next:AtomicU64,capacity:usize,
}
pub struct TimerService{shared:Arc<Shared>,worker:Option<JoinHandle<()>>}
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub struct TimerId(pub u64);
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum TimerError{Full,Shutdown,DeadlineOverflow,IdExhausted,InvalidPinReason}
impl TimerService{
 pub fn start(capacity:usize)->Self{
  let shared=Arc::new(Shared{
   state:Mutex::new(State{entries:BTreeMap::new(),index:HashMap::new(),stopping:false}),
   wake:Condvar::new(),next:AtomicU64::new(1),capacity,
  });
  let context=Arc::clone(&shared);
  let worker=thread::spawn(move||worker_loop(context));
  Self{shared,worker:Some(worker)}
 }
 pub fn schedule(&self,delay:Duration,task:impl FnOnce()+Send+'static)->Result<TimerId,TimerError>{
  let deadline=Instant::now().checked_add(delay).ok_or(TimerError::DeadlineOverflow)?;
  let mut state=lock(&self.shared.state);
  if state.stopping{return Err(TimerError::Shutdown);}
  if state.entries.len()>=self.shared.capacity{return Err(TimerError::Full);}
  // IDs must never wrap or be reused: stale cancellation IDs could
  // otherwise cancel an unrelated future timer after a long uptime.
  let id=self.shared.next.fetch_update(
   Ordering::Relaxed,Ordering::Relaxed,|current|current.checked_add(1)
  ).map_err(|_|TimerError::IdExhausted)?;
  let key=(deadline,id);
  state.index.insert(id,deadline);
  state.entries.insert(key,Box::new(task));
  self.shared.wake.notify_one();
  Ok(TimerId(id))
 }
 /// Returns false if already fired or cancelled. The single Timer worker
 /// removes a deadline under lock before dispatching its callback.
 pub fn cancel(&self,id:TimerId)->bool{
  let mut state=lock(&self.shared.state);
  let Some(deadline)=state.index.remove(&id.0) else{return false;};
  let cancelled=state.entries.remove(&(deadline,id.0));
  self.shared.wake.notify_one();
  drop(state);
  // A cancelled timer's captured native callback/drop glue must NEVER
  // run under the timer service's mutex: it may re-enter scheduling.
  drop(cancelled);
  true
 }
 /// Timer callback does not block on mailbox capacity; accepted delivery is
 /// best-effort, and application must explicitly handle overload.
 /// Native guest timer callbacks must carry a RetainReason::Timer pin.
 /// PinnedCallback ensures that callback captures run their drop glue while
 /// the original CodeImage is still loaded, even if the timer is cancelled.
 pub fn schedule_pinned<F>(
  &self,delay:Duration,pin:ucell_lifecycle::ImagePin,callback:F
 )->Result<TimerId,TimerError>
 where F:FnOnce()+Send+'static{
  if pin.reason()!=ucell_lifecycle::RetainReason::Timer{
   return Err(TimerError::InvalidPinReason);
  }
  let protected=ucell_lifecycle::PinnedCallback::new(callback,pin);
  self.schedule(delay,move||protected.run(|f|f()))
 }
 pub fn schedule_send<M:Send+'static>(
  &self,delay:Duration,target:ActorRef<M>,message:M
 )->Result<TimerId,TimerError>{
  self.schedule(delay,move||{
   match target.try_send(message){
    Ok(())=>{},
    Err(SendError::Closed(_)|SendError::Full(_)|SendError::RuntimeStopped(_))=>{}
   }
  })
 }
 pub fn pending(&self)->usize{lock(&self.shared.state).index.len()}
 pub fn shutdown(&mut self){
  let pending={
   let mut state=lock(&self.shared.state);
   state.stopping=true;
   state.index.clear();
   self.shared.wake.notify_all();
   // Take all callback captures out of the lock. They may own native
   // CodeImage pins and their destructors can re-enter TimerService.
   std::mem::take(&mut state.entries)
  };
  drop(pending);
  if let Some(worker)=self.worker.take(){let _=worker.join();}
 }
}
impl Drop for TimerService{fn drop(&mut self){self.shutdown();}}
fn worker_loop(shared:Arc<Shared>){
 loop{
  let action={
   let mut state=lock(&shared.state);
   loop{
    if state.stopping{return;}
    let next=state.entries.keys().next().copied();
    match next{
     Some(key) if key.0<=Instant::now()=>{
      state.index.remove(&key.1);
      break state.entries.remove(&key);
     },
     Some(key)=>{
      let delay=key.0.saturating_duration_since(Instant::now());
      state=shared.wake.wait_timeout(state,delay)
       .unwrap_or_else(|poisoned|poisoned.into_inner()).0;
     }
     None=>{
      state=shared.wake.wait(state).unwrap_or_else(|poisoned|poisoned.into_inner());
     }
    }
   }
  };
  if let Some(action)=action{
   // Timer closure panics should not kill the timer service.
   let _=std::panic::catch_unwind(std::panic::AssertUnwindSafe(action));
  }
 }
}
#[cfg(test)]
mod tests{
 use super::*;
 use std::sync::mpsc;
 struct ReenterOnDrop{
  state:Arc<Shared>,
 }
 impl Drop for ReenterOnDrop{
  fn drop(&mut self){
   // Deadlocks if cancelled callback is dropped with timer lock held.
   let guard=lock(&self.state.state);
   assert!(guard.index.is_empty()||!guard.stopping);
  }
 }
 #[test]
 fn cancelled_native_capture_drop_is_outside_timer_lock(){
  let mut timer=TimerService::start(2);
  let guard=ReenterOnDrop{state:Arc::clone(&timer.shared)};
  let id=timer.schedule(Duration::from_secs(3600),move||drop(guard)).unwrap();
  assert!(timer.cancel(id));
  let guard=ReenterOnDrop{state:Arc::clone(&timer.shared)};
  timer.schedule(Duration::from_secs(3600),move||drop(guard)).unwrap();
  timer.shutdown();
 }
 #[test]
 fn fires_once_and_cancelled_task_never_runs(){
  let mut timer=TimerService::start(5);
  let (tx,rx)=mpsc::channel();
  let canceled=timer.schedule(Duration::from_secs(10),||panic!("cancelled")).unwrap();
  assert!(timer.cancel(canceled));
  assert!(!timer.cancel(canceled));
  timer.schedule(Duration::from_millis(1),move||tx.send(1).unwrap()).unwrap();
  assert_eq!(rx.recv_timeout(Duration::from_secs(1)).unwrap(),1);
  timer.shutdown();
 }
}
