//! Explicitly driven async Actor mailbox. A suspended Handler retains the
//! exclusive turn; subsequent messages stay in a bounded queue. No background
//! scheduler/effect thread, native image or network request is started here.
use std::collections::{BTreeMap,VecDeque};
use std::sync::{Arc,Mutex,mpsc};
use std::sync::atomic::AtomicBool;
use std::time::Instant;
use ucell_code_lifetime::CodeImage;
use ucell_schema::Value as WireValue;
use ucellc_actor::nested_contract::{ActorTypeContract,decode_typed,encode_typed};
use ucellc_async_mir::owned::{OwnedPlan,OwnedProgram};
use ucellc_mir::sum_layout::Value;
use crate::{Completed,Fault,actor::ActorStore,owned_async};
use crate::vm_actor_bridge::VmActorCall;
pub use owned_async::{AwaitRequest,AwaitTicket};
#[path="async_actor_upgrade.rs"]
mod upgrade;
pub use upgrade::{Upgrade,UpgradeStatus};
pub(crate) use upgrade::Replacement;
#[cfg(test)]
#[path="async_actor_upgrade_tests.rs"]
mod upgrade_tests;

pub struct Plan{contract:Arc<ActorTypeContract>,handlers:BTreeMap<u32,Arc<owned_async::Executable>>,shared_cell:bool,shell_entry:bool}
impl Plan{
 pub fn native_programs(&self)->Vec<Arc<OwnedProgram>>{self.handlers.values().map(|exe|exe.program_arc()).collect()}
 pub fn with_native(&self,registry:&crate::native_segments::Registry)->Result<Self,String>{
  let handlers=self.handlers.iter().map(|(id,exe)|Ok((*id,exe.with_native(registry.engine(&exe.program_arc())?)))).collect::<Result<_,String>>()?;
  Ok(Self{contract:Arc::clone(&self.contract),handlers,shared_cell:self.shared_cell,shell_entry:self.shell_entry})
 }
 pub fn compile(program:&ucellc_parser::Program,name:&str,version:u32)->Result<Self,Fault>{
  Self::compile_external(program,name,version,&[])
 }
 /// Explicit host-effect names keep the previous intent-only semantics;
 /// every other declared async body runs as an internal async call.
 pub fn compile_external(program:&ucellc_parser::Program,name:&str,version:u32,external:&[&str])->Result<Self,Fault>{
  let (contract,handlers)=ucellc_actor::async_actor::lower_programs(program,name,version,external)
   .map_err(|error|Fault::InvalidPlan(error.0))?;
  let handlers=handlers.into_iter().map(|(id,plan)|owned_async::Executable::prepare(Arc::new(plan)).map(|executable|(id,executable)).map_err(|error|fault(&error))).collect::<Result<_,_>>()?;
  Ok(Self{contract:Arc::new(contract),handlers,shared_cell:name.starts_with("__ucell_shared_actor_"),shell_entry:name==crate::scheduled_actor::SHELL_ENTRY_ACTOR})
 }
 pub fn contract(&self)->&ActorTypeContract{&self.contract}
 pub(crate) fn require_shell_compatible(&self,next:&Self)->Result<(),Fault>{
  if self.contract.directory_hash!=next.contract.directory_hash
   ||self.contract.state!=next.contract.state||self.contract.handlers!=next.contract.handlers{
   return Err(invalid("Shell reload changes an Actor contract; reset the session before changing its schema"));
  }
  Ok(())
 }
 pub(crate) fn is_shared_cell(&self)->bool{self.shared_cell}
 pub fn handler_plan(&self,id:u32)->Option<&OwnedPlan>{self.handlers.get(&id).map(|program|program.program().entry())}
 pub fn handler_program(&self,id:u32)->Option<&OwnedProgram>{self.handlers.get(&id).map(|program|program.program())}
}
#[derive(Debug)]
pub enum Poll{Idle,Yielded,Awaiting(AwaitTicket),Finished{handler_id:u32,committed:bool}}
#[derive(Debug)]
pub struct Rejected{pub fault:Fault,pub arguments:Vec<Value>}
#[derive(Clone,Debug,Default)]
pub struct CallReport{pub stats:crate::eval::Stats,pub output:Vec<u8>}
pub struct Invocation{pub receiver:mpsc::Receiver<Result<WireValue,Fault>>,report:Arc<Mutex<CallReport>>,pub(crate) resources:Option<crate::shared_resources::Lease>}
impl Invocation{pub fn report(&self)->CallReport{crate::lock(&self.report).clone()}}
struct Custody{active:crate::shared_resources::Lease,reply:crate::shared_resources::Lease}
struct Queued{call:VmActorCall,bytes:usize,options:owned_async::Options,report:Arc<Mutex<CallReport>>,resources:Option<Custody>}
struct Active{call:VmActorCall,frame:owned_async::Frame,revision:u64,original:Option<Arc<WireValue>>,failure:Option<Fault>,report:Arc<Mutex<CallReport>>,resources:Option<Custody>,turn:Option<crate::service_events::Turn>,log_offset:usize}
/// An embedding can poll this owner explicitly, or use scheduled_actor::Service
/// to arrange scheduler/timer wakeups. Waiting does not re-enter Actor state.
pub struct Actor{
 events:Option<(u64,Arc<crate::service_events::Journal>)>,
 plan:Arc<Plan>,image:Arc<CodeImage>,store:ActorStore,capacity:usize,
 queue:VecDeque<Queued>,queued_bytes:usize,current:Option<Active>,closed:bool,
 options:owned_async::Options,
 last_stats:crate::eval::Stats,
 admission_closed:bool,
 last_failure:Option<Fault>,
 last_options:Option<owned_async::Options>,
 queued_upgrade:Option<upgrade::Queued>,
 shared:Option<Arc<crate::shared_resources::Registry>>,
}
fn invalid(message:impl Into<String>)->Fault{Fault::InvalidValue(message.into())}
pub(crate) fn fault(error:&owned_async::Error)->Fault{
 match error{
  owned_async::Error::Cancelled=>Fault::Cancelled,owned_async::Error::DeadlineExceeded=>Fault::DeadlineExceeded,
  owned_async::Error::Machine(fault)=>fault.clone(),
  owned_async::Error::FuelExceeded=>Fault::FuelExceeded,owned_async::Error::DepthExceeded=>Fault::DepthExceeded,
  owned_async::Error::MemoryExceeded=>Fault::MemoryExceeded,
  owned_async::Error::OutputExceeded=>Fault::OutputExceeded,
  other=>invalid(format!("async execution: {other:?}")),
 }
}
impl Actor{
 pub(crate) fn replace_shell_entry(&mut self,plan:Arc<Plan>,image:Arc<CodeImage>)->Result<(),Fault>{
  if !self.plan.shell_entry||!plan.shell_entry||self.pending()!=0||self.queued_upgrade.is_some()||self.admission_closed
   ||self.contract().actor_type_id!=plan.contract().actor_type_id
   ||!self.contract().state.is_empty()||!plan.contract().state.is_empty(){
   return Err(invalid("Shell entry replacement requires the same idle stateless Actor"));
  }
  let mut next=Self::new(plan,image,self.capacity,self.options.clone())?;
  next.events=self.events.clone();next.shared=self.shared.clone();
  *self=next;Ok(())
 }
 pub fn new(plan:Arc<Plan>,image:Arc<CodeImage>,capacity:usize,options:owned_async::Options)->Result<Self,Fault>{
  if !(1..=4096).contains(&capacity){return Err(invalid("async mailbox capacity must be 1..=4096"));}
  let store=ActorStore::new_async(&plan.contract,Arc::clone(&image))?;
  Ok(Self{events:None,plan,image,store,capacity,queue:VecDeque::new(),queued_bytes:0,current:None,closed:false,options,last_stats:Default::default(),admission_closed:false,last_failure:None,last_options:None,queued_upgrade:None,shared:None})
 }
 pub(crate) fn track_events(&mut self,id:u64,journal:Arc<crate::service_events::Journal>){self.events=Some((id,journal));}
 fn event_turn(&self,frame:&owned_async::Frame,handler:u32)->Option<crate::service_events::Turn>{
  let(id,journal)=self.events.as_ref()?;if !journal.enabled(){return None;}
  let(version,schema,release)=frame.event_version();
  Some(crate::service_events::Turn{actor_id:*id,actor_type:self.plan.contract.actor_type_id,handler_id:handler,handler:crate::service_events::clipped(&self.plan.contract.handlers.iter().find(|h|h.id==handler)?.name,512),invocation:frame.turn_id(),version,schema,release,native:frame.is_native()})
 }
 fn flush_logs(&self,active:&mut Active){
  let(Some((_,journal)),Some(turn))=(&self.events,&mut active.turn)else{return;};if !journal.enabled(){return;}
  (turn.version,turn.schema,turn.release)=active.frame.event_version();turn.native=active.frame.is_native();
  let output=active.frame.output();
  while active.log_offset<output.len(){
   let mut end=(active.log_offset+crate::service_events::LOG_CHUNK).min(output.len());
   // print emits UTF-8. Split large output without splitting a code point.
   while end<output.len()&&(output[end]&0xc0)==0x80{end-=1;}
   let text=String::from_utf8_lossy(&output[active.log_offset..end]).into_owned();
   journal.publish(turn.clone(),crate::service_events::Kind::Log{offset:active.log_offset,text});active.log_offset=end;
  }
 }
 fn publish_failure(&self,active:&Active,error:&Fault,phase:&'static str){
  let(Some((_,journal)),Some(turn))=(&self.events,&active.turn)else{return;};if !journal.enabled(){return;}
  let mut turn=turn.clone();(turn.version,turn.schema,turn.release)=active.frame.event_version();turn.native=active.frame.is_native();
  journal.publish(turn,crate::service_events::Kind::Failure{error:crate::service_events::clipped(&format!("{error:?}"),4096),phase,stack:active.frame.diagnostic_stack()});
 }
 pub(crate) fn track_shared(&mut self,registry:Arc<crate::shared_resources::Registry>){self.shared=Some(registry);}
 pub(crate) fn is_shared_cell(&self)->bool{self.plan.is_shared_cell()}
 pub(crate) fn contract(&self)->&ActorTypeContract{self.plan.contract()}
 pub(crate) fn check_shell_plan(&self,next:&Plan,image:&CodeImage)->Result<(),Fault>{
  if self.queued_upgrade.is_some(){return Err(invalid("an Actor upgrade is already pending"));}
  self.plan.require_shell_compatible(next)?;
  self.store.check_contract(next.contract())?;
  self.store.check_code(image)
 }
 pub(crate) fn install_shell_plan(&mut self,next:Arc<Plan>){
  // A running Frame retains its executable. Its commit uses the same
  // contract and CodeImage, and the next turn selects the new Handler code.
  self.plan=next;
 }
 pub(crate) fn current_shared(&self)->Option<crate::shared_resources::Lease>{self.current.as_ref()?.resources.as_ref().map(|r|r.active.clone())}
 pub(crate) fn trace_shared_frame(&self,domain:u64,roots:&mut crate::shared_resources::Edges){if let Some(active)=&self.current{active.frame.trace_shared(domain,roots);}}
 pub fn snapshot(&self)->(u64,WireValue){self.store.snapshot()}
 pub fn code_image(&self)->Arc<CodeImage>{Arc::clone(&self.image)}
 pub fn pending(&self)->usize{self.queue.len()+usize::from(self.current.is_some())}
 pub(crate) fn at_handler_boundary(&self)->bool{self.current.is_none()}
 pub fn statistics(&self)->crate::eval::Stats{self.current.as_ref().map_or(self.last_stats,|active|active.frame.statistics())}
 pub(crate) fn current_turn_id(&self)->Option<u64>{self.current.as_ref().map(|active|active.turn.as_ref().map_or_else(||active.frame.turn_id(),|turn|turn.invocation))}
 pub(crate) fn diagnostic_stack(&self)->(Option<String>,Vec<owned_async::FrameLocation>){
  self.current.as_ref().map_or((None,vec![]),|active|(
   self.plan.contract.handlers.iter().find(|handler|handler.id==active.call.handler_id).map(|handler|handler.name.clone()),active.frame.diagnostic_stack()))
 }
 pub(crate) fn current_deadline(&self)->Option<Instant>{self.current.as_ref().and_then(|active|active.frame.deadline())}
 pub(crate) fn current_options(&self)->Option<owned_async::Options>{self.current.as_ref().map(|active|active.frame.execution_options())}
 pub(crate) fn current_lifetime(&self)->Option<std::sync::Weak<AtomicBool>>{self.current.as_ref().map(|active|active.frame.task_lifetime())}
 pub(crate) fn take_failure(&mut self)->Option<Fault>{self.last_failure.take()}
 pub(crate) fn last_options(&self)->Option<owned_async::Options>{self.last_options.clone()}
 pub(crate) fn seal(&mut self){self.admission_closed=true;self.discard_pending_upgrade();self.queue.clear();self.queued_bytes=0;}
 pub(crate) fn cancel_budget(&mut self,budget:&Arc<owned_async::SharedBudget>)->bool{
  let mut keep=VecDeque::new();
  while let Some(queued)=self.queue.pop_front(){
   if queued.options.shared.as_ref().is_some_and(|current|Arc::ptr_eq(current,budget)){
    self.queued_bytes-=queued.bytes;let _=queued.call.reply.send(Err(Fault::Cancelled));
   }else{keep.push_back(queued);}
  }
  self.queue=keep;
  if self.current.as_ref().is_some_and(|active|active.frame.uses_budget(budget)){self.cancel_current()}else{false}
 }
 pub(crate) fn cancel_flag(&mut self,flag:&Arc<AtomicBool>)->bool{
  let mut keep=VecDeque::new();
  while let Some(queued)=self.queue.pop_front(){
   if queued.options.cancel.as_ref().is_some_and(|candidate|Arc::ptr_eq(candidate,flag)){
    self.queued_bytes-=queued.bytes;let _=queued.call.reply.send(Err(Fault::Cancelled));
   }else{keep.push_back(queued);}
  }
  self.queue=keep;
  if self.current.as_ref().is_some_and(|active|active.frame.uses_cancel_flag(flag)){
   self.cancel_current()
  }else{false}
 }
 pub fn try_call(&mut self,handler:u32,arguments:Vec<Value>)->Result<mpsc::Receiver<Result<WireValue,Fault>>,Rejected>{
  self.try_call_with_options(handler,arguments,self.options.clone())
 }
 pub fn try_call_with_options(&mut self,handler:u32,arguments:Vec<Value>,options:owned_async::Options)->Result<mpsc::Receiver<Result<WireValue,Fault>>,Rejected>{
  self.try_call_reported(handler,arguments,options).map(|invocation|invocation.receiver)
 }
 pub fn try_call_reported(&mut self,handler:u32,arguments:Vec<Value>,options:owned_async::Options)->Result<Invocation,Rejected>{
  let admitted=(||{
   if self.closed||self.admission_closed{return Err(Fault::Cancelled);}
   if self.pending()>=self.capacity{return Err(invalid("async Actor mailbox is full"));}
   let signature_idx=self.plan.contract.handlers.iter().position(|candidate|candidate.id==handler)
    .ok_or_else(||invalid("unknown async Handler"))?;
   let signature=&self.plan.contract.handlers[signature_idx];
   if signature.arguments.len()!=arguments.len(){return Err(invalid("async Handler argument count differs"));}
   let mut bytes=0usize;
   for (value,field) in arguments.iter().zip(&signature.arguments){
    encode_typed(&field.shape,value).map_err(|error|invalid(error.0))?;
    bytes=bytes.checked_add(crate::eval::logical_value_bytes(value)?).ok_or_else(||invalid("mailbox size overflow"))?;
   }
   if self.queued_bytes.checked_add(bytes).is_none_or(|total|total>8*1024*1024){return Err(invalid("async mailbox exceeds 8 MiB logical arguments"));}
   Ok((bytes,signature_idx))
  })();
  let (bytes,signature_idx)=match admitted{Ok(ok)=>ok,Err(fault)=>return Err(Rejected{fault,arguments})};
  let (sender,receiver)=mpsc::channel();
  let report=Arc::new(Mutex::new(CallReport::default()));
  let resources=self.shared.as_ref().and_then(|registry|Some(Custody{active:registry.lease()?,reply:registry.lease()?}));
  if let Some(resources)=&resources{let signature=&self.plan.contract.handlers[signature_idx];for (field,value) in signature.arguments.iter().zip(&arguments){resources.active.add(&field.shape,value);}}
  let reply_resources=resources.as_ref().map(|r|r.reply.clone());
  self.queue.push_back(Queued{call:VmActorCall::new(handler,arguments,sender),bytes,options,report:Arc::clone(&report),resources});
  self.queued_bytes+=bytes;Ok(Invocation{receiver,report,resources:reply_resources})
 }
 fn start(&self,mut call:VmActorCall,options:owned_async::Options,report:Arc<Mutex<CallReport>>,resources:Option<Custody>)->Result<Active,(VmActorCall,Fault)>{
  let _profile=crate::perf::Span::new(crate::perf::Stage::ActorStart);
  let arguments=call.arguments.len();
  let result=(||{
   let plan=self.plan.handlers.get(&call.handler_id).cloned().ok_or_else(||invalid("Handler plan missing"))?;
   let (revision,original,image)=self.store.snapshot_release(&self.plan.contract)?;
   let WireValue::Record(fields)=original.as_ref() else{return Err(invalid("async state must be a record"));};
   for field in &self.plan.contract.state{
    call.arguments.push(decode_typed(&field.shape,fields.get(&field.id).ok_or_else(||invalid("async state field missing"))?)
     .map_err(|error|invalid(error.0))?);
   }
   let states=call.arguments.len()-arguments;call.arguments.rotate_right(states);
   if let Some(resources)=&resources{for(field,value)in self.plan.contract.state.iter().zip(&call.arguments){resources.active.add(&field.shape,value);}}
   let params=std::mem::take(&mut call.arguments);
   let frame=match owned_async::Frame::with_executable_owned(image,plan,params,options){
    Ok(frame)=>frame,
    Err((error,mut restored))=>{
     if restored.len()==arguments+states{restored.rotate_left(states);restored.truncate(arguments);call.arguments=restored;}
     return Err(fault(&error));
    }
   };
   Ok((frame,revision,original))
  })();
  match result{
   Ok((mut frame,revision,original))=>{if let Some(resources)=&resources{resources.active.clear();}let turn=self.event_turn(&frame,call.handler_id);if turn.is_some(){frame.trace_terminal();}Ok(Active{call,frame,revision,original:Some(original),failure:None,report,resources,turn,log_offset:0})}
   Err(fault)=>{call.arguments.truncate(arguments);Err((call,fault))},
  }
 }
 fn finish(&mut self,result:Result<Option<Value>,Fault>)->Poll{
  let mut active=self.current.take().expect("active async turn");
  self.flush_logs(&mut active);let execution_failed=result.is_err();
  self.last_stats=active.frame.statistics();
  *crate::lock(&active.report)=CallReport{stats:self.last_stats,output:active.frame.take_output()};
  let handler=active.call.handler_id;
  let result=result.and_then(|reply|{
   let _profile=crate::perf::Span::new(crate::perf::Stage::Commit);
   let Some(Value::Record(mut values))=reply else{return Err(invalid("async Actor did not return candidate state"));};
   let signature=self.plan.contract.handlers.iter().find(|candidate|candidate.id==handler).ok_or_else(||invalid("Handler missing"))?;
   let reply=if signature.output.is_some(){
    if values.is_empty(){return Err(invalid("async Actor reply missing"));}
    Some(values.remove(0))
   }else{None};
   if signature.output.is_none()&&self.plan.contract.state.is_empty(){values.clear();}
   let completed=Completed{reply,state:values};
   let roots=completed.reply.as_ref().zip(signature.output.as_ref());
   if let (Some(resources),Some((value,shape)))=(&active.resources,roots){resources.reply.add(shape,value);}
   self.store.commit_async(&self.plan.contract,&self.image,handler,active.revision,active.original.take().expect("active original snapshot"),completed)
  });
  if result.is_err(){if let Some(resources)=&active.resources{resources.reply.clear();}}
  if let Err(error)=&result{self.publish_failure(&active,error,if execution_failed{"execute"}else{"commit"});}
  self.last_failure=result.as_ref().err().cloned();
  let committed=result.is_ok();let _=active.call.reply.send(result);
  Poll::Finished{handler_id:handler,committed}
 }
 pub fn poll(&mut self,budget:u32)->Poll{
  if self.closed{return Poll::Idle;}
  self.apply_pending_upgrade();
  if self.current.is_none(){
   let Some(queued)=self.queue.pop_front() else{return Poll::Idle;};
   self.queued_bytes-=queued.bytes;
   self.last_stats=Default::default();
   self.last_options=Some(queued.options.clone());
   match self.start(queued.call,queued.options,queued.report,queued.resources){
    Ok(active)=>self.current=Some(active),
    Err((call,fault))=>{
     self.last_failure=Some(fault.clone());let handler=call.handler_id;
     if let Some((id,journal))=&self.events{if journal.enabled(){
      let turn=crate::service_events::Turn{actor_id:*id,actor_type:self.plan.contract.actor_type_id,handler_id:handler,handler:self.plan.contract.handlers.iter().find(|h|h.id==handler).map_or_else(||handler.to_string(),|h|crate::service_events::clipped(&h.name,512)),invocation:0,version:self.image.version,schema:self.image.state_schema,release:self.image.release_id,native:self.plan.handlers.get(&handler).is_some_and(|exe|exe.native_enabled())};
      journal.publish(turn,crate::service_events::Kind::Failure{error:crate::service_events::clipped(&format!("{fault:?}"),4096),phase:"admission",stack:vec![]});
     }}
     let _=call.reply.send(Err(fault));return Poll::Finished{handler_id:handler,committed:false};
    }
   }
  }
  let active=self.current.as_mut().unwrap();
  if let Some(fault)=active.failure.take(){return self.finish(Err(fault));}
  let step={let _profile=crate::perf::Span::new(crate::perf::Stage::Run);active.frame.poll(budget)};
  // The frame has yielded or parked, so this copies new bytes without
  // holding a scheduler thread in stderr I/O or waiting for turn completion.
  if self.current.as_ref().is_some_and(|active|active.turn.is_some()){let mut active=self.current.take().unwrap();self.flush_logs(&mut active);self.current=Some(active);}
  match step{
   owned_async::Poll::Yielded=>Poll::Yielded,
   owned_async::Poll::Awaiting(ticket)=>Poll::Awaiting(ticket),
   owned_async::Poll::Complete(reply)=>self.finish(Ok(reply)),
   owned_async::Poll::Failed(error)=>self.finish(Err(fault(&error))),
  }
 }
 pub fn take_request(&mut self)->Option<AwaitRequest>{let active=self.current.as_mut()?;if let Some(resources)=&active.resources{active.frame.retain_request(&resources.active);}active.frame.take_request()}
 pub fn resume(&mut self,ticket:AwaitTicket,reply:Option<Value>)->Result<(),owned_async::Error>{
  let active=self.current.as_mut().ok_or(owned_async::Error::NotWaiting)?;
  let result=active.frame.resume(ticket,reply);
  if result.is_ok()||active.frame.is_finished(){if let Some(resources)=&active.resources{resources.active.clear();}}
  if let Err(error)=&result{if active.frame.is_finished(){active.failure=Some(fault(error));}}
  result
 }
 pub fn cancel_current(&mut self)->bool{
  let cancelled=self.abort_current(Fault::Cancelled);
  if cancelled{self.apply_pending_upgrade();}cancelled
 }
 pub(crate) fn abort_current(&mut self,fault:Fault)->bool{
  let Some(mut active)=self.current.take() else{return false;};
  self.flush_logs(&mut active);self.publish_failure(&active,&fault,"retire");
  self.last_stats=active.frame.statistics();
  *crate::lock(&active.report)=CallReport{stats:self.last_stats,output:active.frame.take_output()};
  self.last_failure=Some(fault.clone());active.frame.cancel();let _=active.call.reply.send(Err(fault));true
 }
 pub fn shutdown(&mut self){
  self.closed=true;self.discard_pending_upgrade();self.cancel_current();self.queue.clear();self.queued_bytes=0;
 }
}
impl Drop for Actor{fn drop(&mut self){self.shutdown();}}

#[cfg(test)]
mod prepared_tests{
 use super::*;
 fn plan(increment:u64,version:u32)->Arc<Plan>{
  let source=format!("actor Counter {{ state {{ total:u64=0 }} on Add(value:u64)->u64 {{ state.total+=value+{increment};return state.total; }} }}");
  Arc::new(Plan::compile(&ucellc_parser::parse(&source).unwrap(),"Counter",version).unwrap())
 }
 fn call(actor:&mut Actor)->WireValue{
  let reply=actor.try_call(1,vec![Value::U64(1)]).unwrap();
  for _ in 0..100{if matches!(actor.poll(32),Poll::Finished{committed:true,..}){return reply.recv().unwrap().unwrap();}}
  panic!("Actor did not finish")
 }
 #[test]
 fn rejected_frame_restores_arguments_and_leaves_state_uncommitted(){
  let mut actor=Actor::new(plan(0,1),Arc::new(CodeImage::new(1,[1;32],1,())),8,owned_async::Options::default()).unwrap();
  let (sender,_receiver)=mpsc::channel();
  let request=VmActorCall::new(1,vec![Value::U64(3)],sender);
  let options=owned_async::Options{fuel:0,..Default::default()};
  match actor.start(request,options,Arc::new(Mutex::new(CallReport::default())),None){
   Err((call,Fault::FuelExceeded))=>assert_eq!(call.arguments,vec![Value::U64(3)]),
   _=>panic!("expected frame admission to reject the fuel budget"),
  }
  assert_eq!(call(&mut actor),encode_typed(&ucellc_mir::sum_layout::ValueShape::U64,&Value::U64(1)).unwrap());
 }
 #[test]
 fn upgrade_uses_new_executable_and_preserves_committed_state(){
  let mut actor=Actor::new(plan(0,1),Arc::new(CodeImage::new(1,[1;32],1,())),8,owned_async::Options::default()).unwrap();
  assert_eq!(call(&mut actor),encode_typed(&ucellc_mir::sum_layout::ValueShape::U64,&Value::U64(1)).unwrap());
  actor.upgrade_when_idle(plan(10,2),Arc::new(CodeImage::new(2,[2;32],2,()))).unwrap();
  assert_eq!(call(&mut actor),encode_typed(&ucellc_mir::sum_layout::ValueShape::U64,&Value::U64(12)).unwrap());
  assert_eq!(actor.code_image().version,2);
 }
 #[test]
 fn shell_state_migration_keeps_admitted_mailbox_messages(){
  let mut actor=Actor::new(plan(0,1),Arc::new(CodeImage::new(1,[1;32],1,())),8,owned_async::Options::default()).unwrap();
  assert_eq!(call(&mut actor),WireValue::U64(1));
  let first=actor.try_call(1,vec![Value::U64(20)]).unwrap();
  let second=actor.try_call(1,vec![Value::U64(22)]).unwrap();
  let source="actor Counter { state { total:u64=100, bonus:u64=1 } Add(value:u64)->u64 { state.total += value + state.bonus; state.total } }";
  let next=Arc::new(Plan::compile(&ucellc_parser::parse(source).unwrap(),"Counter",2).unwrap());
  let replacement=actor.prepare_state_migration(Arc::clone(&next),Arc::new(CodeImage::new(2,[2;32],2,())),|state|
   actor.contract().migrate_state(next.contract(),state).map_err(|error|invalid(error.0))).unwrap();
  actor.swap_replacement(replacement);
  assert_eq!(actor.pending(),2);
  for (receiver,expected) in [(first,22),(second,45)]{
   assert!(matches!(actor.poll(1024),Poll::Finished{committed:true,..}));
   assert_eq!(receiver.recv_timeout(std::time::Duration::from_secs(1)).unwrap().unwrap(),WireValue::U64(expected));
  }
 }
}
