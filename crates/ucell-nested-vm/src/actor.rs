//! Actor admission and state-commit fence for resumable nested SSA.
//! An invocation pins the original CodeImage and source state revision.
//! The result can be published at most once and only if Host state has
//! NOT changed while this task yielded. The Host is responsible for
//! serializing commits under its mailbox/revision CAS.
use std::collections::HashMap;
use std::sync::Arc;
use ucell_code_lifetime::CodeImage;
use ucell_schema::Value as WireValue;
use ucellc_actor::nested_contract::{ActorTypeContract,decode_typed,encode_typed};
use ucellc_actor::nested_guest_llvm::lower_actor_plan;
use ucellc_mir::nested::{Function,Signature};
use ucellc_mir::sum_layout::Value;
use ucellc_parser::Program;
use ucell_scheduler::SchedulerHandle;
use crate::{Completed,Fault,Poll,Task};

fn invalid(text:impl Into<String>)->Fault{Fault::InvalidValue(text.into())}
#[derive(Clone)]
pub struct ActorPlan{
 contract:Arc<ActorTypeContract>,
 functions:HashMap<u32,Arc<Function>>,
 symbols:HashMap<String,Signature>,
}
impl ActorPlan{
 pub fn compile(program:&Program,actor:&str,version:u32)->Result<Self,Fault>{
  let (contract,functions)=lower_actor_plan(program,actor,version)
   .map_err(|e|Fault::InvalidPlan(e.0))?;
  let symbols=functions.iter().map(|f|
   (f.name.clone(),f.signature.clone())
  ).collect::<HashMap<_,_>>();
  let mut by_id=HashMap::new();
  for handler in &contract.handlers{
   let name=format!("__ucell_actor_{}_{}",actor,handler.name);
   let f=functions.iter().find(|f|f.name==name)
    .ok_or_else(||Fault::InvalidPlan("Handler MIR missing".into()))?;
   by_id.insert(handler.id,Arc::new(f.clone()));
  }
  Ok(Self{contract:Arc::new(contract),functions:by_id,symbols})
 }
 pub fn contract(&self)->&ActorTypeContract{&self.contract}
 /// The caller supplies its monotonic Actor state revision. It must be
 /// advanced by the Host when any state mutation/upgrade publishes.
 pub fn start(
  &self,code:Arc<CodeImage>,state:&WireValue,revision:u64,
  handler_id:u32,args:&[Value]
 )->Result<ActorInvocation,Fault>{
  if code.state_schema!=self.contract.version{
   return Err(Fault::InvalidPlan("CodeImage state schema version differs".into()));
  }
  let normalized=self.contract.validate_state(state)
   .map_err(|e|invalid(e.0))?;
  let WireValue::Record(fields)=&normalized else{
   return Err(invalid("Actor state is not a record"));
  };
  let handler=self.contract.handlers.iter().find(|h|h.id==handler_id)
   .ok_or_else(||invalid("unknown Actor Handler ID"))?;
  if args.len()!=handler.arguments.len(){
   return Err(invalid("Actor Handler argument count mismatch"));
  }
  let mut parameters=Vec::with_capacity(self.contract.state.len()+args.len());
  for field in &self.contract.state{
   let stored=fields.get(&field.id).ok_or_else(||
    invalid("state field absent after materialization")
   )?;
   parameters.push(decode_typed(&field.shape,stored)
    .map_err(|e|invalid(e.0))?);
  }
  for (arg,field) in args.iter().zip(&handler.arguments){
   // Strict type check even when two recursive shapes share the
   // same native layout size or tag byte.
   encode_typed(&field.shape,arg).map_err(|e|invalid(e.0))?;
   parameters.push(arg.clone());
  }
  let f=Arc::clone(self.functions.get(&handler_id)
   .ok_or_else(||invalid("missing Handler executable"))?);
  let task=Task::new(code,f,&self.symbols,&parameters)?;
  Ok(ActorInvocation{
   task,contract:Arc::clone(&self.contract),
   handler_id,revision,original:normalized,
  })
 }
}
pub struct ActorInvocation{
 task:Arc<Task>,
 contract:Arc<ActorTypeContract>,
 handler_id:u32,
 revision:u64,
 original:WireValue,
}
impl ActorInvocation{
 pub fn task(&self)->Arc<Task>{Arc::clone(&self.task)}
 pub fn enqueue(&self,scheduler:&SchedulerHandle)->bool{
  self.task.enqueue(scheduler)
 }
 pub fn run_slice(&self,budget:usize)->bool{self.task.run_slice(budget)}
 pub fn cancel(&self){self.task.cancel();}
 pub fn code_image(&self)->Arc<CodeImage>{self.task.code_image()}
 pub fn is_finished(&self)->bool{self.task.is_finished()}
 /// A single-consumer handoff of a terminal result. The Host MUST
 /// protect the read-revision/write-revision boundary with its Actor
 /// mailbox lock or atomic CAS. This check alone is not a distributed
 /// transaction and cannot protect against a concurrent Host commit
 /// between this call and its actual publication.
 pub fn try_finish(
  &self,current:&WireValue,current_revision:u64
 )->Result<Option<(WireValue,WireValue)>,Fault>{
  let Some(result)=self.task.take_result() else{return Ok(None);};
  let completed=match result{
   Poll::Yielded=>return Err(Fault::InvalidPlan("terminal queue yielded".into())),
   Poll::Failed(fault)=>return Err(fault),
   Poll::Complete(done)=>done,
  };
  if current_revision!=self.revision{
   return Err(Fault::InvalidPlan("Actor state revision changed while yielded".into()));
  }
  let current=self.contract.validate_state(current).map_err(|e|invalid(e.0))?;
  if current!=self.original{
   return Err(Fault::InvalidPlan("Actor state differs from invocation snapshot".into()));
  }
  self.finish_value(completed).map(Some)
 }
 fn finish_value(&self,completed:Completed)
  ->Result<(WireValue,WireValue),Fault>{
  let handler=self.contract.handlers.iter()
   .find(|h|h.id==self.handler_id)
   .ok_or_else(||invalid("Handler removed"))?;
  if completed.state.len()!=self.contract.state.len(){
   return Err(invalid("captured Actor state field count mismatch"));
  }
  let mut updates=Vec::new();
  for (value,field) in completed.state.iter().zip(&self.contract.state){
   updates.push((field.id,value.clone()));
  }
  // Stage and validate BOTH value products before returning either
  // to the Host's atomic state/reply publication path.
  let next=self.contract.apply_state_patch(&self.original,&updates)
   .map_err(|e|invalid(e.0))?;
  let reply=match (&handler.output,completed.reply){
   (None,None)=>WireValue::Null,
   (Some(shape),Some(value))=>encode_typed(shape,&value)
    .map_err(|e|invalid(e.0))?,
   _=>return Err(invalid("Actor reply signature mismatch")),
  };
  Ok((next,reply))
 }
}
