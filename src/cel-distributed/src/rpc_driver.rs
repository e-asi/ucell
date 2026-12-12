//! Each reactor shard has one I/O owner at a time. Serial single-peer callers
//! can retain idle ownership briefly and concurrent callers can assist ready I/O.
use super::*;
const GRACE:Duration=Duration::from_millis(1);
pub(super) struct Driver {
 reactor:Mutex<Option<crate::transport::reactor::Reactor>>,
 wake:crate::transport::reactor::Handle,
 origin:Instant,until:AtomicU64,driving:AtomicUsize,polling:AtomicBool,failed:AtomicBool,
 idle:Mutex<()>,changed:Condvar,cooperative:bool,pub eligible:bool,
}
impl Driver {
 pub fn new(reactor:crate::transport::reactor::Reactor,eligible:bool)->Self{
  // Instrumented anatomy comparison only. Ordinary builds always use the
  // automatic policy and never read this diagnostic environment variable.
  #[cfg(feature="handoff-profile")]
  let cooperative=std::env::var_os("CEL_PROFILE_BACKGROUND_RECEIVE").is_none();
  #[cfg(not(feature="handoff-profile"))]
  let cooperative=true;
  let wake=reactor.handle();Self{reactor:Mutex::new(Some(reactor)),wake,origin:Instant::now(),until:AtomicU64::new(0),driving:AtomicUsize::new(0),polling:AtomicBool::new(false),failed:AtomicBool::new(false),idle:Mutex::new(()),changed:Condvar::new(),cooperative,eligible:eligible&&cooperative}
 }
 fn now(&self)->u64{self.origin.elapsed().as_micros().min(u128::from(u64::MAX)) as u64}
 fn claim(&self){self.until.store(self.now().saturating_add(GRACE.as_micros() as u64),Ordering::SeqCst);}
 fn remaining(&self)->Duration{Duration::from_micros(self.until.load(Ordering::SeqCst).saturating_sub(self.now()))}
 pub fn active(&self)->bool{self.driving.load(Ordering::SeqCst)!=0}
 pub fn serial(&self,shared:&Shared)->bool{
  let peer=shared.peers.values().next().unwrap();let state=lock(&peer.state);
  state.credit.in_flight().frames<=1&&state.responses.in_flight().frames<=1&&state.batch_until.is_none_or(|at|Instant::now()>=at)
 }
 pub fn yield_background(&self){
  if self.until.swap(0,Ordering::SeqCst)!=0{let _idle=lock(&self.idle);self.changed.notify_one();}
 }
 pub fn yield_idle_background(&self){
  if self.eligible && self.until.load(Ordering::Relaxed) != 0 && !self.active(){
   self.yield_background();
  }
 }
 pub fn receive(&self,shared:&Arc<Shared>,timeout:Duration)->Result<(),Error>{
  self.poll_until(shared,timeout,||shared.incoming[0].pending())
 }
 pub fn poll_until(&self,shared:&Arc<Shared>,timeout:Duration,ready:impl Fn()->bool)->Result<(),Error>{
  self.drive(shared,timeout,ready,false).map(|_|())
 }
 pub fn try_poll_until(&self,shared:&Arc<Shared>,timeout:Duration,ready:impl Fn()->bool)->Result<bool,Error>{
  self.drive(shared,timeout,ready,true)
 }
 /// Under concurrency, opportunistically drain ready I/O on this shard.
 /// A competing caller leaves the current driver in charge and waits only
 /// for its own completion. A successful assist never takes the idle grace.
 pub fn try_poll_ready(&self,shared:&Arc<Shared>,ready:impl Fn()->bool)->Result<bool,Error>{
  if !self.cooperative || self.active() || self.polling.load(Ordering::Acquire) {
   return Ok(false);
  }
  let mut owned=match self.reactor.try_lock(){
   Ok(owned) => owned,
   Err(std::sync::TryLockError::Poisoned(error)) => error.into_inner(),
   Err(std::sync::TryLockError::WouldBlock) => return Ok(false),
  };
  if ready(){
   return Ok(true);
  }
  let reactor=owned.as_mut().ok_or(Error::Closed)?;
  self.poll_owned(shared,reactor,Duration::ZERO,&ready)?;
  Ok(ready())
 }
 fn drive(&self,shared:&Arc<Shared>,timeout:Duration,ready:impl Fn()->bool,try_only:bool)->Result<bool,Error>{
  if self.failed.load(Ordering::Acquire){return Err(Error::Closed);}
  let deadline=Instant::now()+timeout.min(Duration::from_millis(100));
  struct Driving<'a>(&'a AtomicUsize);
  impl Drop for Driving<'_>{fn drop(&mut self){self.0.fetch_sub(1,Ordering::SeqCst);}}
  self.driving.fetch_add(1,Ordering::SeqCst);let _driving=Driving(&self.driving);
  self.claim();
  // The background checks the claim after publishing polling=true. SeqCst
  // makes either this wake or that recheck cover a race with entering poll.
  if self.polling.load(Ordering::SeqCst){self.wake.wake();}
  let mut owned=if try_only{match self.reactor.try_lock(){Ok(owned)=>owned,Err(std::sync::TryLockError::Poisoned(e))=>e.into_inner(),Err(std::sync::TryLockError::WouldBlock)=>return Ok(false)}}else{lock(&self.reactor)};
  let reactor=owned.as_mut().ok_or(Error::Closed)?;
  // Publication may win between Endpoint's empty check and acquiring this
  // lock. With exclusive I/O ownership, recheck before entering a long poll.
  if ready(){self.claim();return Ok(true);}
  let remaining=deadline.saturating_duration_since(Instant::now());if remaining.is_zero(){return Ok(true);}
  self.poll_owned(shared,reactor,remaining,ready)?;
  self.claim();Ok(true)
 }
 fn poll_owned(&self,shared:&Arc<Shared>,reactor:&mut crate::transport::reactor::Reactor,timeout:Duration,ready:impl Fn()->bool)->Result<(),Error>{
  let began=crate::perf::Marker::new();let ok=io::poll_until(shared,reactor,timeout,ready);began.record(crate::perf::Stage::ConsumerPoll);
  if !ok{self.failed.store(true,Ordering::Release);return Err(Error::Closed);}
  Ok(())
 }
 pub fn run(&self,shared:Arc<Shared>){
  while !shared.closed.load(Ordering::Acquire)&&!self.failed.load(Ordering::Acquire){
   if self.eligible {
    let remaining=self.remaining();
    if self.active()||!remaining.is_zero(){
     let guard=lock(&self.idle);let remaining=self.remaining();
     if self.active()||!remaining.is_zero(){drop(self.changed.wait_timeout(guard,if remaining.is_zero(){GRACE}else{remaining}).unwrap_or_else(|e|e.into_inner()));}
     continue;
    }
   }
   // A slow Handler holds no reactor lock. It only gets a 1ms grace before
   // this background owner resumes heartbeats, writes and bounded admission.
   let mut reactor=match self.reactor.try_lock(){Ok(guard)=>guard,Err(std::sync::TryLockError::Poisoned(e))=>e.into_inner(),Err(std::sync::TryLockError::WouldBlock)=>{
    let guard=lock(&self.idle);drop(self.changed.wait_timeout(guard,GRACE).unwrap_or_else(|e|e.into_inner()));continue;
   }};
   self.polling.store(true,Ordering::SeqCst);
   if self.eligible&&(self.active()||!self.remaining().is_zero()){self.polling.store(false,Ordering::SeqCst);continue;}
   let Some(reactor)=reactor.as_mut() else{break};
   let began=crate::perf::Marker::new();let ok=io::poll_once(&shared,reactor,Duration::from_millis(100));began.record(crate::perf::Stage::BackgroundPoll);
   self.polling.store(false,Ordering::SeqCst);
   if !ok{self.failed.store(true,Ordering::Release);break;}
  }
  // Shutdown must retire queued writes before joining their producers. The
  // driver is retained by Shared, so relying on its eventual Drop deadlocks.
  let reactor=lock(&self.reactor).take();drop(reactor);
 }
}
