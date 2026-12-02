//! Dedicated bounded timer service with cancellation and ordered deadlines.
//! Timer callbacks must be nonblocking; delivery is at-most-once (not durable).
pub mod clock;
use clock::DeadlineParker;
use std::collections::{BTreeMap,HashMap};
#[cfg(test)]
use std::sync::atomic::Ordering;
use std::sync::{Arc,Mutex,MutexGuard};
use std::thread::{self,JoinHandle};
use std::time::{Duration,Instant};
use std::panic::{catch_unwind,AssertUnwindSafe};
use ucell_runtime::{ActorRef,SendError};

fn lock<T>(m:&Mutex<T>)->MutexGuard<'_,T>{
 m.lock().unwrap_or_else(|poisoned|poisoned.into_inner())
}
type Action=Box<dyn FnOnce()+Send+'static>;
fn discard_untrusted<T>(value:T){
 if let Err(payload)=catch_unwind(AssertUnwindSafe(||drop(value))){
  let _=catch_unwind(AssertUnwindSafe(||drop(payload)));
 }
}

struct State{
 entries:BTreeMap<(Instant,u64),Action>,
 index:HashMap<u64,Instant>,
 next:u64,stopping:bool,
}
impl State {
 fn trim_index(&mut self) {
  if self.index.len() <= 1024 && self.index.capacity() >= 65_536 {
   self.index.shrink_to_fit();
  } else if self.index.is_empty() && self.index.capacity() >= 4096 {
   self.index=HashMap::new();
  }
 }
}
struct Shared{
 state:Mutex<State>,wake:DeadlineParker,capacity:usize,
}
pub struct TimerService{shared:Arc<Shared>,worker:Option<JoinHandle<()>>}
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub struct TimerId(pub u64);
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum TimerError{Full,Shutdown,DeadlineOverflow,IdExhausted,InvalidPinReason}
impl TimerService{
 pub fn start(capacity:usize)->Self{
  let shared=Arc::new(Shared{
   state:Mutex::new(State{entries:BTreeMap::new(),index:HashMap::new(),next:1,stopping:false}),
   wake:DeadlineParker::default(),capacity,
  });
  let context=Arc::clone(&shared);
  let worker=thread::spawn(move||worker_loop(context));
  Self{shared,worker:Some(worker)}
 }
 pub fn schedule(&self,delay:Duration,task:impl FnOnce()+Send+'static)->Result<TimerId,TimerError>{
  let deadline=Instant::now().checked_add(delay).ok_or(TimerError::DeadlineOverflow)?;
  // Rejected native callback captures can reenter TimerService on Drop.
  // Keep ownership outside the mutex until admission succeeds and
  // destroy rejected tasks only AFTER the state lock is released.
  let mut task:Option<Action>=Some(Box::new(task));
  let result={
   let mut state=lock(&self.shared.state);
   if state.stopping{Err(TimerError::Shutdown)}
   else if state.entries.len()>=self.shared.capacity{Err(TimerError::Full)}
   else{
    // IDs never wrap, preserving stale TimerId cancellation safety.
    match state.next.checked_add(1) {
     None=>Err(TimerError::IdExhausted),
     Some(next)=>{
      let id=state.next;
      state.next=next;
      let key=(deadline,id);
      let earlier=state.entries.first_key_value().is_none_or(|(first,_)|deadline<first.0);
      state.index.insert(id,deadline);
      state.entries.insert(key,task.take().expect("task owned by admission"));
      if earlier { self.shared.wake.notify(); }
      Ok(TimerId(id))
     }
    }
   }
  };
  discard_untrusted(task);
  result
 }
 /// Returns false if already fired or cancelled. The single Timer worker
 /// removes a deadline under lock before dispatching its callback.
 pub fn cancel(&self,id:TimerId)->bool{
  let mut state=lock(&self.shared.state);
  let Some(deadline)=state.index.remove(&id.0) else{return false;};
  let cancelled=state.entries.remove(&(deadline,id.0));
  // The old wake is safe: new earlier insertions still signal the worker.
  state.trim_index();
  drop(state);
  // A cancelled timer's captured native callback/drop glue must NEVER
  // run under the timer service's mutex: it may re-enter scheduling.
  discard_untrusted(cancelled);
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
  // A panicking callback can carry native destructor glue in its
  // panic payload. Retain a second pin until that payload is disposed.
  let unwind_guard=pin.clone();
  let protected=ucell_lifecycle::PinnedCallback::new(callback,pin);
  self.schedule(delay,move||{
   let caught=std::panic::catch_unwind(std::panic::AssertUnwindSafe(||
    drop(protected.run(|f|f()))
   ));
   // Drop guest-owned unwind payload before the separate guard goes away.
   if let Err(payload)=caught{discard_untrusted(payload);}
   discard_untrusted(unwind_guard);
  })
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
   state.index=HashMap::new();
   self.shared.wake.notify();
   // Take all callback captures out of the lock. They may own native
   // CodeImage pins and their destructors can re-enter TimerService.
   std::mem::take(&mut state.entries)
  };
  // Free EVERY canceled timer individually; a panicking Drop may
  // otherwise abort collection teardown and leak remaining captures.
  for (_,action) in pending{discard_untrusted(action);}
  if let Some(worker)=self.worker.take(){
   if worker.thread().id()==thread::current().id(){
    // A timer callback may own and shut down its own service.
    // The worker observes stopping=true after this callback returns.
    drop(worker);
   }else{
    let _=worker.join();
   }
  }
 }
}
impl Drop for TimerService{fn drop(&mut self){self.shutdown();}}
fn worker_loop(shared:Arc<Shared>){
 loop{
  let action={
   let mut state=lock(&shared.state);
   if state.stopping { return; }
   let next=state.entries.first_key_value().map(|(key,_)|*key);
   if next.is_some_and(|(at,_)|at<=Instant::now()) {
    let ((_,id),action)=state.entries.pop_first().unwrap();
    state.index.remove(&id);
    state.trim_index();
    Some(action)
   } else {
    drop(state);
    shared.wake.wait_until(next.map(|(at,_)|at));
    None
   }
  };
  if let Some(action)=action{
   // Timer closure panics should not kill the timer service.
   if let Err(payload)=catch_unwind(AssertUnwindSafe(action)){
    discard_untrusted(payload);
   }
  }
 }
}
#[cfg(test)]
mod tests{
 use super::*;
 use std::sync::mpsc;
 #[test]
 fn earlier_callback_interrupts_long_sleep_and_cancel_has_one_winner() {
  let mut service=TimerService::start(1025);
  let far=service.schedule(Duration::from_secs(3600),||panic!("cancelled long timer ran")).unwrap();
  let (tx,rx)=mpsc::channel();
  let due=Instant::now()+Duration::from_millis(40);
  let handles:Vec<_>=(0..1024).map(|id|{
   let tx=tx.clone();
   service.schedule(due.saturating_duration_since(Instant::now()),move||{
    tx.send((id,Instant::now())).unwrap();
   }).unwrap()
  }).collect();
  drop(tx);
  let cancelled:Vec<_>=std::thread::scope(|scope|{
   let producers:Vec<_>=handles.chunks(128).map(|chunk| {
    let service=&service;
    scope.spawn(move||chunk.iter().enumerate().map(|(i,id)| i%2==0 && service.cancel(*id)).collect::<Vec<_>>())
   }).collect();
   producers.into_iter().flat_map(|p|p.join().unwrap()).collect()
  });
  let mut seen=[false;1024];
  for _ in 0..cancelled.iter().filter(|&&cancelled|!cancelled).count() {
   let (id,observed)=rx.recv_timeout(Duration::from_secs(2)).unwrap();
   assert!(observed>=due);
   assert!(!cancelled[id]&&!seen[id]);
   seen[id]=true;
  }
  assert!(service.cancel(far));
  service.shutdown();
  assert!(rx.try_recv().is_err());
 }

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
 struct PanickingDrop(Arc<std::sync::atomic::AtomicUsize>);
 impl Drop for PanickingDrop{
  fn drop(&mut self){
   self.0.fetch_add(1,Ordering::SeqCst);
   panic!("native timer capture destructor");
  }
 }
 #[test]
 fn timer_worker_survives_nested_panic_payload_drop(){
  let mut timer=TimerService::start(8);
  let dropped=Arc::new(std::sync::atomic::AtomicUsize::new(0));
  let (tx,rx)=mpsc::channel();
  let pin=Arc::clone(&dropped);
  timer.schedule(Duration::ZERO,move||{
   std::panic::panic_any(PanickingDrop(pin));
  }).unwrap();
  timer.schedule(Duration::from_millis(20),move||{
   tx.send(()).unwrap();
  }).unwrap();
  rx.recv_timeout(Duration::from_secs(5))
   .expect("timer worker must survive nested panic in a callback");
  timer.shutdown();
  assert_eq!(dropped.load(Ordering::SeqCst),1);
 }
 #[test]
 fn cancel_and_shutdown_drop_all_timer_captures_despite_panicking_drop(){
  let mut timer=TimerService::start(8);
  let dropped=Arc::new(std::sync::atomic::AtomicUsize::new(0));
  let mut one=Some(PanickingDrop(Arc::clone(&dropped)));
  let token=timer.schedule(Duration::from_secs(3600),move||{
   drop(one.take());
  }).unwrap();
  assert!(timer.cancel(token));
  for _ in 0..3{
   let capture=PanickingDrop(Arc::clone(&dropped));
   timer.schedule(Duration::from_secs(3600),move||drop(capture)).unwrap();
  }
  timer.shutdown();
  assert_eq!(dropped.load(Ordering::SeqCst),4);
 }
 #[test]
 fn callback_may_shutdown_its_own_service_without_self_join(){
  let timer=TimerService::start(2);
  let holder=Arc::new(Mutex::new(None::<TimerService>));
  let captured=Arc::clone(&holder);
  let (ready_tx,ready_rx)=mpsc::channel();
  let (done_tx,done_rx)=mpsc::channel();
  timer.schedule(Duration::ZERO,move||{
   ready_rx.recv().unwrap();
   let mut service=lock(&captured).take().expect("timer in holder");
   service.shutdown();
   done_tx.send(()).unwrap();
  }).unwrap();
  *lock(&holder)=Some(timer);
  ready_tx.send(()).unwrap();
  done_rx.recv_timeout(Duration::from_secs(5))
   .expect("timer must not self-join");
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

 #[test]
 fn saturated_timer_rejection_drops_callback_outside_schedule_lock(){
  let mut timer=TimerService::start(1);
  let one=timer.schedule(Duration::from_secs(3600),||{}).unwrap();
  let capture=ReenterOnDrop{state:Arc::clone(&timer.shared)};
  let result=timer.schedule(Duration::from_secs(3600),move||drop(capture));
  assert_eq!(result,Err(TimerError::Full));
  assert!(timer.cancel(one));
  timer.shutdown();
  let capture=ReenterOnDrop{state:Arc::clone(&timer.shared)};
  let result=timer.schedule(Duration::from_secs(1),move||drop(capture));
  assert_eq!(result,Err(TimerError::Shutdown));
 }
 #[test]
 fn native_timer_panic_payload_keeps_original_code_pin_until_drop(){
  use std::sync::atomic::{AtomicBool,Ordering};
  use ucell_code_lifetime::CodeImage;
  use ucell_lifecycle::{ResidencyRegistry,RetainReason};
  struct ReenterPin{
   registry:Arc<ResidencyRegistry>,
   id:[u8;32],
   dropped:Arc<AtomicBool>,
  }
  impl Drop for ReenterPin{
   fn drop(&mut self){
    assert!(self.registry.pins(self.id).unwrap()>0,
     "timer panic payload destructor must run before old image unload");
    self.dropped.store(true,Ordering::Release);
   }
  }
  let registry=Arc::new(ResidencyRegistry::new());
  let id=[101u8;32];
  registry.register(Arc::new(CodeImage::new(101,id,1,()))).unwrap();
  let dropped=Arc::new(AtomicBool::new(false));
  let flag=Arc::clone(&dropped);
  let native=Arc::clone(&registry);
  let mut timer=TimerService::start(4);
  timer.schedule_pinned(Duration::from_millis(1),
   registry.pin(id,RetainReason::Timer).unwrap(),move||{
    std::panic::panic_any(ReenterPin{
     registry:Arc::clone(&native),id,dropped:Arc::clone(&flag)
    })
   }
  ).unwrap();
  let until=Instant::now()+Duration::from_secs(3);
  while !dropped.load(Ordering::Acquire){
   assert!(Instant::now()<until);
   thread::yield_now();
  }
  timer.shutdown();
  assert_eq!(registry.pins(id),Ok(0));
  assert!(registry.reclaim(id));
 }
}
