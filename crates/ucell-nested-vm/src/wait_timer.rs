//! A bounded clock sweep driver. It only notifies the scheduler; guest code
//! and effect submission never execute on this thread.
use std::sync::{Arc,Condvar,Mutex};
use std::thread::{self,JoinHandle};
use std::time::{Duration,Instant};
use crate::wait_registry::WaitRegistry;

pub struct TimerDriver{stop:Arc<(Mutex<bool>,Condvar)>,thread:Option<JoinHandle<()>>}
impl TimerDriver{
 pub fn start(registry:&Arc<WaitRegistry>,tick:Duration,limit:usize)->std::io::Result<Self>{
  Self::start_with_poll(registry,tick,limit,||{})
 }
 pub(crate) fn start_with_poll(registry:&Arc<WaitRegistry>,tick:Duration,limit:usize,poll:impl Fn()+Send+'static)->std::io::Result<Self>{
  if tick<Duration::from_millis(1)||tick>Duration::from_secs(1)||limit==0||limit>4096{
   return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput,"clock tick must be 1ms..=1s, sweep limit 1..=4096"));
  }
  let stop=Arc::new((Mutex::new(false),Condvar::new()));
  let signal=Arc::clone(&stop);let registry=Arc::downgrade(registry);
  let thread=thread::Builder::new().name("ucell-await-clock".into()).spawn(move||loop{
   let (mutex,condvar)=&*signal;
   let stopped=mutex.lock().unwrap_or_else(|p|p.into_inner());
   let (stopped,_)=condvar.wait_timeout_while(stopped,tick,|stopped|!*stopped)
    .unwrap_or_else(|p|p.into_inner());
   if *stopped{break;}drop(stopped);
   let Some(registry)=registry.upgrade() else{break;};
   registry.expire_due(Instant::now(),limit);
   poll();
  })?;
  Ok(Self{stop,thread:Some(thread)})
 }
 pub fn stop(&mut self){
  let (mutex,condvar)=&*self.stop;
  *mutex.lock().unwrap_or_else(|p|p.into_inner())=true;condvar.notify_all();
  if let Some(thread)=self.thread.take(){let _=thread.join();}
 }
}
impl Drop for TimerDriver{fn drop(&mut self){self.stop();}}
