//! Bounded, indexed selective mailbox -> one-Actor-at-a-time
//! cooperative Handler execution.
//!
//! Reuses ucell-mailbox's O(1) per-Handler queue indexes instead of
//! scanning thousands of unrelated messages. The Coordinator keeps
//! at most ONE in-flight Actor invocation. A bounded selective burst
//! prefers chosen tags without starving the oldest unselected message.
//! All Sender/Receiver/Host operations are nonblocking. Network I/O,
//! distributed routing, persistence and request deduplication are
//! separate follow-up integrations.
use std::sync::{Arc,Mutex,MutexGuard};
use ucell_code_lifetime::CodeImage;
use ucell_mailbox::{TaggedMailbox,Tag,SendError};
use ucell_scheduler::SchedulerHandle;
use ucell_schema::Value as WireValue;
use ucellc_mir::sum_layout::Value;
use crate::Fault;
use crate::actor::{ActorPlan,ActorStore,ActorInvocation};

const MAX_SELECT_BURST:usize=8;
fn lock<T>(mutex:&Mutex<T>)->MutexGuard<'_,T>{
 mutex.lock().unwrap_or_else(|p|p.into_inner())
}
#[derive(Debug)]
pub struct QueuedCall{
 pub request_id:u128,
 pub handler_id:u32,
 pub arguments:Vec<Value>,
 /// The release observed when this call was admitted to the queue.
 /// If a hot update replaces it before dispatch, the call fails
 /// explicitly instead of silently executing under another image.
 pub code:Arc<CodeImage>,
}
#[derive(Debug)]
pub enum IngressError{
 Invalid(Fault,QueuedCall),
 Queue(SendError<QueuedCall>),
}
#[derive(Debug,Clone,PartialEq,Eq)]
pub struct Receipt{
 pub request_id:u128,
 pub handler_id:u32,
 pub result:Result<WireValue,Fault>,
}
struct Active{
 queued:QueuedCall,
 invocation:ActorInvocation,
}
struct Drive{
 running:Option<Active>,
 selected_streak:usize,
}
pub struct ActorInbox{
 plan:Arc<ActorPlan>,
 store:Arc<ActorStore>,
 scheduler:SchedulerHandle,
 pending:TaggedMailbox<QueuedCall>,
 drive:Mutex<Drive>,
}
impl ActorInbox{
 pub fn new(
  plan:Arc<ActorPlan>,store:Arc<ActorStore>,
  scheduler:SchedulerHandle,capacity:usize
 )->Self{
  Self{
   plan,store,scheduler,
   pending:TaggedMailbox::new(capacity),
   drive:Mutex::new(Drive{running:None,selected_streak:0}),
  }
 }
 pub fn len(&self)->usize{self.pending.len()}
 pub fn available_capacity(&self)->usize{
  self.pending.available_capacity()
 }
 pub fn has_active(&self)->bool{lock(&self.drive).running.is_some()}
 /// Admit only messages with complete recursive parameter shapes and
 /// the currently installed Actor contract. Backpressure returns the
 /// ORIGINAL owned request, including its pinned CodeImage.
 pub fn try_send(&self,call:QueuedCall)->Result<(),IngressError>{
  if let Err(fault)=self.store.check_contract(self.plan.contract()){
   return Err(IngressError::Invalid(fault,call));
  }
  if let Err(fault)=self.store.check_code(&call.code){
   return Err(IngressError::Invalid(fault,call));
  }
  let Some(handler)=self.plan.contract().handlers.iter()
   .find(|handler|handler.id==call.handler_id) else{
   return Err(IngressError::Invalid(
    Fault::InvalidPlan("unknown Actor inbox Handler".into()),call
   ));
  };
  if handler.arguments.len()!=call.arguments.len(){
   return Err(IngressError::Invalid(
    Fault::InvalidValue("Actor inbox argument count mismatch".into()),call
   ));
  }
  let validation=call.arguments.iter().zip(&handler.arguments)
   .try_for_each(|(argument,field)|field.shape.encode(argument)
    .map(|_|()).map_err(|e|Fault::InvalidValue(e.0))
   );
  if let Err(fault)=validation{
   return Err(IngressError::Invalid(fault,call));
  }
  self.pending.try_send(Tag::from(call.handler_id),call)
   .map_err(IngressError::Queue)
 }
 /// Stop new admissions; existing pending and in-flight calls may
 /// still finish. A closed empty queue yields no further results.
 pub fn close(&self){self.pending.close();}
 /// Cancel only the currently running Handler. Queued requests are
 /// retained; they remain owned by the mailbox until dispatched.
 pub fn cancel_active(&self)->bool{
  let guard=lock(&self.drive);
  if let Some(active)=guard.running.as_ref(){
   active.invocation.cancel();
   true
  }else{false}
 }
 /// Stop admission and return pending requests without dropping their
 /// CodeImage pins or original payloads inside a mailbox lock.
 pub fn close_and_take_pending(&self)->Vec<QueuedCall>{
  self.pending.close_and_take_pending()
   .into_iter().map(|(_,message)|message).collect()
 }
 /// Drive at most ONE completion or start at most ONE new execution.
 /// The operation never waits for a Handler or Scheduler thread.
 ///
 /// In selected mode, seven consecutive preferred messages may jump
 /// ahead of older unmatched tags; the eighth dispatch always takes
 /// the oldest global message. A preferred miss falls back to global
 /// FIFO immediately. This prevents starvation with an indexed
 /// selective receive cost proportional to preferred.len().
 pub fn pump(&self,preferred:&[Tag])->Option<Receipt>{
  let mut drive=lock(&self.drive);
  if let Some(active)=drive.running.as_ref(){
   if !active.invocation.is_finished(){return None;}
  }
  if let Some(active)=drive.running.take(){
   return Some(Receipt{
    request_id:active.queued.request_id,
    handler_id:active.queued.handler_id,
    result:self.store.commit(&active.invocation),
   });
  }
  let choose_preferred=!preferred.is_empty()&&
    drive.selected_streak<MAX_SELECT_BURST-1;
  let selected=if choose_preferred{
   self.pending.try_recv_select(preferred).ok().flatten()
  }else{None};
  let (preferred_hit,next)=if let Some(selected)=selected{
   (true,Some(selected))
  }else{
   (false,self.pending.try_recv_any().ok().flatten())
  };
  let (_,call)=next?;
  if preferred_hit{
   drive.selected_streak+=1;
  }else{drive.selected_streak=0;}
  match self.store.start(
   &self.plan,Arc::clone(&call.code),
   call.handler_id,&call.arguments
  ){
   Ok(invocation)=>{
    if !invocation.enqueue(&self.scheduler){
     return Some(Receipt{
      request_id:call.request_id,handler_id:call.handler_id,
      result:Err(Fault::InvalidPlan(
       "Actor Scheduler refused invocation admission".into()
      )),
     });
    }
    drive.running=Some(Active{queued:call,invocation});
    None
   }
   Err(fault)=>Some(Receipt{
    request_id:call.request_id,handler_id:call.handler_id,
    result:Err(fault),
   })
  }
 }
}
