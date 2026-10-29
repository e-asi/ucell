//! Bounded, supervised external-effect worker pool.
//! Never execute blocking external API calls on Actor scheduler workers.
//! This pool is a transitional blocking-I/O offload; real IOCP/epoll and
//! dedicated async drivers should normally handle high-rate operations.
use std::panic::{catch_unwind,AssertUnwindSafe};
use std::sync::{Arc,Mutex,mpsc::{self,SyncSender,Receiver,TrySendError}};
use std::sync::atomic::{AtomicUsize,Ordering};
use std::thread::{self,JoinHandle};

type Task=Box<dyn FnOnce()+Send+'static>;

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum SubmitError{Full,Closed}
#[derive(Clone,Copy,Debug,Default,PartialEq,Eq)]
pub struct Stats{pub submitted:usize,pub completed:usize,pub panicked:usize,pub rejected:usize}
#[derive(Default)]
struct Counts{
 submitted:AtomicUsize,completed:AtomicUsize,
 panicked:AtomicUsize,rejected:AtomicUsize,
}
struct Inner{sender:Mutex<Option<SyncSender<Task>>>,counts:Counts}
#[derive(Clone)]
pub struct EffectHandle{inner:Arc<Inner>}
impl EffectHandle{
 /// Nonblocking. Submission never waits on the underlying effect or a
 /// saturated bounded queue. Every accepted task has one owned closure.
 pub fn try_submit(&self,task:impl FnOnce()+Send+'static)->Result<(),SubmitError>{
  let sender=self.inner.sender.lock().unwrap_or_else(|p|p.into_inner());
  let Some(sender)=sender.as_ref() else{
   self.inner.counts.rejected.fetch_add(1,Ordering::Relaxed);
   return Err(SubmitError::Closed);
  };
  match sender.try_send(Box::new(task)){
   Ok(())=>{
    self.inner.counts.submitted.fetch_add(1,Ordering::Relaxed);Ok(())
   }
   Err(TrySendError::Full(_))=>{
    self.inner.counts.rejected.fetch_add(1,Ordering::Relaxed);
    Err(SubmitError::Full)
   }
   Err(TrySendError::Disconnected(_))=>{
    self.inner.counts.rejected.fetch_add(1,Ordering::Relaxed);
    Err(SubmitError::Closed)
   }
  }
 }
 pub fn stats(&self)->Stats{
  let c=&self.inner.counts;
  Stats{submitted:c.submitted.load(Ordering::Relaxed),
   completed:c.completed.load(Ordering::Relaxed),
   panicked:c.panicked.load(Ordering::Relaxed),
   rejected:c.rejected.load(Ordering::Relaxed)}
 }
 pub fn is_closed(&self)->bool{
  self.inner.sender.lock().unwrap_or_else(|p|p.into_inner()).is_none()
 }
}
pub struct EffectExecutor{
 handle:EffectHandle,
 workers:Vec<JoinHandle<()>>,
}
impl EffectExecutor{
 pub fn new(worker_count:usize,queue_capacity:usize)->Result<Self,&'static str>{
  if worker_count==0||queue_capacity==0{
   return Err("effect executor worker count and capacity must be positive");
  }
  let (sender,receiver)=mpsc::sync_channel::<Task>(queue_capacity);
  let shared=Arc::new(Mutex::new(receiver));
  let inner=Arc::new(Inner{
   sender:Mutex::new(Some(sender)),counts:Counts::default()
  });
  let mut workers=Vec::with_capacity(worker_count);
  for _ in 0..worker_count{
   let rx=Arc::clone(&shared);
   let counts=Arc::clone(&inner);
   workers.push(thread::spawn(move||{
    loop{
     let message={rx.lock().unwrap_or_else(|p|p.into_inner()).recv()};
     let Ok(task)=message else{break};
     // A third-party blocking adapter's panic must not kill the pool.
     let result=catch_unwind(AssertUnwindSafe(task));
     if result.is_err(){counts.counts.panicked.fetch_add(1,Ordering::Relaxed);}
     counts.counts.completed.fetch_add(1,Ordering::Relaxed);
    }
   }));
  }
  Ok(Self{handle:EffectHandle{inner},workers})
 }
 pub fn handle(&self)->EffectHandle{self.handle.clone()}
 /// Stop admissions and join the workers. If an external API never
 /// returns, shutdown is allowed to wait indefinitely; the caller must
 /// arrange separate I/O timeouts or external cancellation.
 pub fn shutdown(&mut self){
  self.handle.inner.sender.lock().unwrap_or_else(|p|p.into_inner()).take();
  for worker in self.workers.drain(..){let _=worker.join();}
 }
}
impl Drop for EffectExecutor{fn drop(&mut self){self.shutdown();}}
#[cfg(test)]
mod tests{
 use super::*;
 use std::sync::atomic::AtomicBool;
 use std::time::{Instant,Duration};
 #[test]
 fn accepted_tasks_run_without_using_the_actor_scheduler(){
  let mut pool=EffectExecutor::new(2,8).unwrap();
  let completed=Arc::new(AtomicUsize::new(0));
  for _ in 0..8{
   let flag=Arc::clone(&completed);
   pool.handle().try_submit(move||{flag.fetch_add(1,Ordering::SeqCst);}).unwrap();
  }
  pool.shutdown();
  assert_eq!(completed.load(Ordering::SeqCst),8);
  assert_eq!(pool.handle().stats().completed,8);
  assert!(pool.handle().is_closed());
 }
 #[test]
 fn panicking_effect_does_not_destroy_the_pool(){
  let mut pool=EffectExecutor::new(1,4).unwrap();
  let flag=Arc::new(AtomicBool::new(false));
  pool.handle().try_submit(||panic!("isolated effect panic")).unwrap();
  let done=Arc::clone(&flag);
  pool.handle().try_submit(move||{done.store(true,Ordering::Release);}).unwrap();
  pool.shutdown();
  assert!(flag.load(Ordering::Acquire));
  assert_eq!(pool.handle().stats().panicked,1);
 }
}
