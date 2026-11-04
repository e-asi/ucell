//! Scheduler-owned bridge between source-level async functions,
//! the verified PlanMachine, and the event-driven Actor wait registry.
//! A waiter consumes no worker thread. A reply resumes the exact Frame
//! instead of replaying source code before the await expression.
use std::sync::atomic::{AtomicBool,Ordering};
use std::sync::{Arc,Mutex,MutexGuard,Weak};
use std::time::{Duration,Instant};
use ucell_async_vm::{AwaitRequest,PlanMachine,RequestOutbox};
use ucell_code_lifetime::CodeImage;
use ucell_coro::{Event,Frame,ResumeError,Step};
use ucell_scheduler::Runnable;
use ucellc_continuation::ContinuationPlan;
use ucell_schema::Value;
use crate::wait_registry::{
 WaitDelivery,WaitError,WaitEvent,WaitRegistry,WaitSource,WaitTicket,
};

fn lock<T>(m:&Mutex<T>)->MutexGuard<'_,T>{
 m.lock().unwrap_or_else(|e|e.into_inner())
}
const MAX_SLICE:u32=16_384;

/// Owned effect intent. The caller must submit it only once.
pub struct PendingEffect{
 pub request:AwaitRequest,
 /// Actor namespace in high 64 bits, per-instance request in low 64.
 pub correlation_id:u128,
 pub ticket:WaitTicket,
}
#[derive(Clone,Debug,PartialEq,Eq)]
pub enum AsyncWakeError{
 InvalidNamespace,InvalidTimeout,Plan(String),Frame(ResumeError),
 Wait(WaitError),MissingRegistry,MissingRequest,RequestMismatch,
 UnexpectedEvent,Cancelled,Deadline,
}
#[derive(Clone,Debug,PartialEq,Eq)]
pub enum AsyncOutcome{
 Complete(Vec<u8>),
 Failed(AsyncWakeError),
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
struct Awaiting{
 ticket:WaitTicket,request_id:u64,correlation_id:u128,
}
struct TaskState{
 started:bool,awaiting:Option<Awaiting>,
 effect:Option<PendingEffect>,finished:bool,
 result:Option<AsyncOutcome>,
}
/// An initial run uses the same scheduler as its later wakeups.
/// A suspended task holds its CodeImage pin but never occupies a worker.
pub struct AsyncWakeTask{
 frame:Frame,
 outbox:RequestOutbox,
 registry:Weak<WaitRegistry>,
 myself:Weak<AsyncWakeTask>,
 namespace:u64,
 await_timeout:Duration,
 state:Mutex<TaskState>,
 admitted:AtomicBool,
 cancel_requested:AtomicBool,
}
impl AsyncWakeTask{
 pub fn new(
  registry:&Arc<WaitRegistry>,code:Arc<CodeImage>,
  plan:Arc<ContinuationPlan>,instance:u32,
  parameters:Vec<Value>,namespace:u64,
  await_timeout:Duration,
 )->Result<Arc<Self>,AsyncWakeError>{
  if namespace==0{return Err(AsyncWakeError::InvalidNamespace);}
  if await_timeout.is_zero(){return Err(AsyncWakeError::InvalidTimeout);}
  let (machine,outbox)=PlanMachine::new(plan,instance,parameters)
   .map_err(AsyncWakeError::Plan)?;
  let frame=Frame::new(code,machine);
  Ok(Arc::new_cyclic(|weak|Self{
   frame,outbox,registry:Arc::downgrade(registry),
   myself:weak.clone(),namespace,await_timeout,
   state:Mutex::new(TaskState{
    started:false,awaiting:None,effect:None,
    finished:false,result:None,
   }),
   admitted:AtomicBool::new(false),
   cancel_requested:AtomicBool::new(false),
  }))
 }
 pub fn code_image(&self)->Arc<CodeImage>{self.frame.code_image()}
 pub fn is_finished(&self)->bool{lock(&self.state).finished}
 pub fn is_waiting(&self)->bool{lock(&self.state).awaiting.is_some()}
 pub fn current_ticket(&self)->Option<WaitTicket>{
  lock(&self.state).awaiting.map(|a|a.ticket)
 }
 /// Taking the effect transfers the only dispatchable request object.
 pub fn take_effect(&self)->Option<PendingEffect>{
  let mut s=lock(&self.state);
  if s.finished||self.cancel_requested.load(Ordering::Acquire){
   return None;
  }
  s.effect.take()
 }
 pub fn take_result(&self)->Option<AsyncOutcome>{
  lock(&self.state).result.take()
 }
 pub fn start(self:&Arc<Self>)->Result<(),AsyncWakeError>{
  if self.admitted.compare_exchange(false,true,
   Ordering::AcqRel,Ordering::Acquire).is_err(){
   return Err(AsyncWakeError::Plan("task already admitted".into()));
  }
  let Some(registry)=self.registry.upgrade() else{
   self.admitted.store(false,Ordering::Release);
   return Err(AsyncWakeError::MissingRegistry);
  };
  let runnable:Arc<dyn Runnable>=self.clone();
  if registry.enqueue_initial(runnable){Ok(())}else{
   self.admitted.store(false,Ordering::Release);
   Err(AsyncWakeError::Plan("scheduler closed".into()))
  }
 }
 /// Cooperative cancel: an already-suspended Frame is notified
 /// through its exact wait ticket. Kernel I/O cancellation is separate.
 pub fn cancel(&self){
  self.cancel_requested.store(true,Ordering::Release);
  let ticket=lock(&self.state).awaiting.map(|a|a.ticket);
  if let (Some(ticket),Some(registry))=(ticket,self.registry.upgrade()){
   let _=registry.cancel(ticket);
  }
 }
 fn finish(&self,state:&mut TaskState,outcome:AsyncOutcome){
  state.awaiting=None;
  state.effect=None;
  state.finished=true;
  state.result=Some(outcome);
 }
 fn incoming(
  &self,awaiting:Awaiting,delivery:WaitDelivery
 )->Result<Event,AsyncWakeError>{
  let current=self.frame.code_image();
  if delivery.ticket!=awaiting.ticket||
     delivery.source!=WaitSource::Rpc(awaiting.correlation_id)||
     delivery.code.version!=current.version||
     delivery.code.release_id!=current.release_id{
   return Err(AsyncWakeError::RequestMismatch);
  }
  match delivery.event{
   WaitEvent::Rpc(body)=>Ok(Event::Reply{
    request_id:awaiting.request_id,body,
   }),
   WaitEvent::Deadline=>Ok(Event::Timeout{
    request_id:awaiting.request_id,
   }),
   WaitEvent::Cancelled=>Ok(Event::Cancel),
   WaitEvent::Io(_)|WaitEvent::Timer=>Err(AsyncWakeError::UnexpectedEvent),
  }
 }
 fn run_slice(&self,budget:u32)->bool{
  let mut s=lock(&self.state);
  if s.finished{return false;}
  if self.cancel_requested.load(Ordering::Acquire){
   // A cancelled waiting task may already have been scheduled by its
   // ticket. Reclaim that exact ready entry before finishing; otherwise
   // the registry would retain a strong Arc to a terminal task forever.
   if let Some(wait)=s.awaiting.take(){
    if let Some(registry)=self.registry.upgrade(){
     // cancel() can race after storing the atomic flag but before
     // signalling the ticket. Force Pending -> Ready here if needed.
     let _=registry.cancel(wait.ticket);
     let _=registry.take_ready(wait.ticket);
    }
   }
   let _=self.frame.resume(Event::Cancel,1);
   self.finish(&mut s,AsyncOutcome::Failed(AsyncWakeError::Cancelled));
   return false;
  }
  let event=if let Some(waiting)=s.awaiting.take(){
   let Some(registry)=self.registry.upgrade() else{
    self.finish(&mut s,AsyncOutcome::Failed(AsyncWakeError::MissingRegistry));
    return false;
   };
   let Some(delivery)=registry.take_ready(waiting.ticket) else{
    s.awaiting=Some(waiting);
    return false;
   };
   s.effect=None;
   match self.incoming(waiting,delivery){
    Ok(event)=>event,
    Err(error)=>{
     let _=self.frame.resume(Event::Cancel,1);
     self.finish(&mut s,AsyncOutcome::Failed(error));
     return false;
    }
   }
  }else if s.started{Event::Continue}else{
   s.started=true;Event::Start
  };
  let next=self.frame.resume(event,budget.min(MAX_SLICE));
  match next{
   Ok(Step::Yield)=>true,
   Ok(Step::Complete(bytes))=>{
    let outcome=if self.cancel_requested.load(Ordering::Acquire){
     AsyncOutcome::Failed(AsyncWakeError::Cancelled)
    }else{AsyncOutcome::Complete(bytes)};
    self.finish(&mut s,outcome);false
   }
   Ok(Step::Failed(reason))=>{
    let error=if self.cancel_requested.load(Ordering::Acquire){
     AsyncWakeError::Cancelled
    }else if reason=="await timeout"{
     AsyncWakeError::Deadline
    }else{
     AsyncWakeError::Plan(reason)
    };
    self.finish(&mut s,AsyncOutcome::Failed(error));false
   }
   Err(err)=>{
    self.finish(&mut s,AsyncOutcome::Failed(AsyncWakeError::Frame(err)));
    false
   }
   Ok(Step::Waiting{request_id})=>{
    if self.cancel_requested.load(Ordering::Acquire){
     let _=self.frame.resume(Event::Cancel,1);
     self.finish(&mut s,AsyncOutcome::Failed(AsyncWakeError::Cancelled));
     return false;
    }
    let Some(request)=self.outbox.take() else{
     self.finish(&mut s,AsyncOutcome::Failed(AsyncWakeError::MissingRequest));
     return false;
    };
    if request.request_id!=request_id{
     self.finish(&mut s,AsyncOutcome::Failed(AsyncWakeError::RequestMismatch));
     return false;
    }
    let correlation_id=((self.namespace as u128)<<64)|(request_id as u128);
    let Some(registry)=self.registry.upgrade() else{
     self.finish(&mut s,AsyncOutcome::Failed(AsyncWakeError::MissingRegistry));
     return false;
    };
    let Some(me)=self.myself.upgrade() else{
     self.finish(&mut s,AsyncOutcome::Failed(AsyncWakeError::MissingRegistry));
     return false;
    };
    let runnable:Arc<dyn Runnable>=me;
    let Some(deadline)=Instant::now().checked_add(self.await_timeout) else{
     self.finish(&mut s,AsyncOutcome::Failed(AsyncWakeError::InvalidTimeout));
     return false;
    };
    match registry.register(
     WaitSource::Rpc(correlation_id),
     self.frame.code_image(),runnable,Some(deadline),
    ){
     Ok(ticket)=>{
      s.awaiting=Some(Awaiting{ticket,request_id,correlation_id});
      // Publish only after the registry owns this exact wait ticket.
      s.effect=Some(PendingEffect{request,correlation_id,ticket});
      if self.cancel_requested.load(Ordering::Acquire){
       let _=registry.cancel(ticket);
      }
     }
     Err(err)=>{
      let _=self.frame.resume(Event::Cancel,1);
      self.finish(&mut s,AsyncOutcome::Failed(AsyncWakeError::Wait(err)));
     }
    }
    false
   }
  }
 }
}
impl Runnable for AsyncWakeTask{
 fn run(&self,budget:usize)->bool{
  self.run_slice(budget.min(u32::MAX as usize) as u32)
 }
}
