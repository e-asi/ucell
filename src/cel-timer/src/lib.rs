//! Dedicated bounded timer service with cancellation and ordered deadlines.
//! Timer callbacks must be nonblocking; delivery is at-most-once (not durable).
pub mod clock;
pub mod sharded;
pub mod wheel;
use clock::DeadlineParker;
use wheel::{HierarchicalWheel, TimerHandle};
use std::sync::atomic::{AtomicBool,Ordering};
use std::sync::{Arc,Mutex,MutexGuard};
use std::thread::{self,JoinHandle};
use std::time::{Duration,Instant};
use std::panic::{catch_unwind,AssertUnwindSafe};
use cel_runtime::{ActorRef,SendError};

fn lock<T>(m:&Mutex<T>)->MutexGuard<'_,T>{
 m.lock().unwrap_or_else(|poisoned|poisoned.into_inner())
}
type Action=Box<dyn FnOnce()+Send+'static>;
fn discard_untrusted<T>(value:T){
 if let Err(payload)=catch_unwind(AssertUnwindSafe(||drop(value))){
  let _=catch_unwind(AssertUnwindSafe(||drop(payload)));
 }
}

#[derive(Clone,Copy,PartialEq,Eq)]
enum WorkerSleep{
 Awake,
 ParkedInfinite,
 ParkedUntil(Instant),
}
struct State{
 wheel:HierarchicalWheel<Action>,
 sleep:WorkerSleep,
 stopping:bool,
}
struct Shared{
 state:Mutex<State>,wake:DeadlineParker,capacity:usize,stopping:AtomicBool,
}
pub struct TimerService{shared:Arc<Shared>,worker:Option<JoinHandle<()>>}
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub struct TimerId(pub u64);
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum TimerError{Full,Shutdown,DeadlineOverflow,IdExhausted,InvalidPinReason}
impl TimerService{
 pub fn start(capacity:usize)->Self{
  let shared=Arc::new(Shared{
   state:Mutex::new(State{wheel:HierarchicalWheel::new(),sleep:WorkerSleep::Awake,stopping:false}),
   wake:DeadlineParker::default(),capacity,stopping:AtomicBool::new(false),
  });
  let context=Arc::clone(&shared);
  let worker=thread::spawn(move||worker_loop(context));
  Self{shared,worker:Some(worker)}
 }
 pub fn schedule(&self,delay:Duration,task:impl FnOnce()+Send+'static)->Result<TimerId,TimerError>{
  let now=Instant::now();
  let deadline=now.checked_add(delay).ok_or(TimerError::DeadlineOverflow)?;
  // Rejected native callback captures can reenter TimerService on Drop.
  // Keep ownership outside the mutex until admission succeeds and
  // destroy rejected tasks only AFTER the state lock is released.
  let mut task:Option<Action>=Some(Box::new(task));
  let (result,wake)={
   let mut state=lock(&self.shared.state);
   if state.stopping{(Err(TimerError::Shutdown),false)}
   else if state.wheel.len()>=self.shared.capacity{(Err(TimerError::Full),false)}
   else{
    let handle=state.wheel.insert_with_now(now,deadline,task.take().expect("task owned by admission"));
    let wake=match state.sleep{
     WorkerSleep::Awake=>false,
     WorkerSleep::ParkedInfinite=>{state.sleep=WorkerSleep::Awake;true}
     WorkerSleep::ParkedUntil(armed) if deadline<armed=>{state.sleep=WorkerSleep::Awake;true}
     WorkerSleep::ParkedUntil(_)=>false,
    };
    (Ok(TimerId(handle.raw())),wake)
   }
  };
  if wake { self.shared.wake.notify(); }
  if let Some(rejected)=task{discard_untrusted(rejected);}
  result
 }
 /// Returns false if already fired or cancelled. The single Timer worker
 /// removes a deadline under lock before dispatching its callback.
 pub fn cancel(&self,id:TimerId)->bool{
  let Some(handle)=TimerHandle::from_raw(id.0) else{return false;};
  let cancelled={
   let mut state=lock(&self.shared.state);
   state.wheel.remove(handle)
  };
  let Some(action)=cancelled else{return false;};
  // A cancelled timer's captured native callback/drop glue must NEVER
  // run under the timer service's mutex: it may re-enter scheduling.
  discard_untrusted(action);
  true
 }
 /// Timer callback does not block on mailbox capacity; accepted delivery is
 /// best-effort, and application must explicitly handle overload.
 /// Native guest timer callbacks must carry a RetainReason::Timer pin.
 /// PinnedCallback ensures that callback captures run their drop glue while
 /// the original CodeImage is still loaded, even if the timer is cancelled.
 pub fn schedule_pinned<F>(
  &self,delay:Duration,pin:cel_lifecycle::ImagePin,callback:F
 )->Result<TimerId,TimerError>
 where F:FnOnce()+Send+'static{
  if pin.reason()!=cel_lifecycle::RetainReason::Timer{
   return Err(TimerError::InvalidPinReason);
  }
  // A panicking callback can carry native destructor glue in its
  // panic payload. Retain a second pin until that payload is disposed.
  let unwind_guard=pin.clone();
  let protected=cel_lifecycle::PinnedCallback::new(callback,pin);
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
 pub fn pending(&self)->usize{lock(&self.shared.state).wheel.len()}
 pub fn shutdown(&mut self){
  let pending={
   let mut state=lock(&self.shared.state);
   state.stopping=true;
   state.sleep=WorkerSleep::Awake;
   self.shared.stopping.store(true,Ordering::Release);
   self.shared.wake.notify();
   // Take all callback captures out of the lock. They may own native
   // CodeImage pins and their destructors can re-enter TimerService.
   let mut pending=Vec::with_capacity(state.wheel.len());
   state.wheel.drain_all(&mut pending);
   pending
  };
  // Free EVERY canceled timer individually; a panicking Drop may
  // otherwise abort collection teardown and leak remaining captures.
  for action in pending{discard_untrusted(action);}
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
 const BATCH_LIMIT:usize=64;
 let mut fired=Vec::with_capacity(BATCH_LIMIT);
 loop{
  fired.clear();
  {
   let mut state=lock(&shared.state);
   state.sleep=WorkerSleep::Awake;
   if state.stopping { return; }
   let next=state.wheel.next_due();
   let now=Instant::now();
   if next.is_some_and(|at|at<=now) {
    state.wheel.expire_due(now,BATCH_LIMIT,&mut fired);
   } else {
    state.sleep=match next{
     Some(at)=>WorkerSleep::ParkedUntil(at),
     None=>WorkerSleep::ParkedInfinite,
    };
    drop(state);
    shared.wake.wait_until(next);
    continue;
   }
  }
  for action in fired.drain(..){
   if shared.stopping.load(Ordering::Acquire){
    discard_untrusted(action);
    continue;
   }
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
   assert!(guard.wheel.is_empty()||!guard.stopping);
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
  use cel_code_lifetime::CodeImage;
  use cel_lifecycle::{ResidencyRegistry,RetainReason};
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
