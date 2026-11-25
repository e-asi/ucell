//! In-process Owned async SSA frames with explicit, one-shot await intents.
//!
//! Frame::new yields explicit intents. Frame::with_program executes declared
//! async bodies with explicit parent frames; only external effects yield an
//! intent. I/O/native callbacks never run here, and print stays in a bounded
//! per-invocation buffer. A send/take is not a remote execution acknowledgement.
//! Poll slices retain the exact MIR cursor; resume never replays earlier code.
//! Cancellation/deadlines are cooperative at instruction boundaries. Bulk Rust
//! primitives are indivisible, with cumulative input-size fuel charged before
//! execution and initial/resumed frame copies. The shared Machine enforces a
//! 64 MiB logical live-value budget.
//! This is neither an OS sandbox, durable checkpoint nor the native frame ABI.
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool,AtomicU64,AtomicUsize,Ordering};
use std::sync::Arc;
use std::time::Instant;
use ucell_code_lifetime::CodeImage;
use ucellc_async_mir::owned::{OwnedPlan,OwnedProgram,SegmentExit,is_print};
use ucellc_mir::nested;
use ucellc_mir::sum_layout::{Value,ValueShape};
use crate::{Fault,Machine};
#[path="owned_async_calls.rs"]
mod calls;
#[cfg(test)]
#[path="owned_async_control_tests.rs"]
mod control_tests;

#[derive(Clone,Debug)]
pub struct Options{
 pub fuel:u64,pub deadline:Option<Instant>,pub cancel:Option<Arc<AtomicBool>>,
 pub max_depth:usize,pub max_memory_bytes:usize,
 pub max_output_bytes:usize,
 pub shared:Option<Arc<SharedBudget>>,
}
/// Finite request quotas do not restart on child messages or suspension.
/// Only explicitly trusted service control uses rolling external-effect fuel.
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
enum BudgetKind{Finite,Control,Request,Startup}
#[derive(Debug)]
pub struct SharedBudget{initial:u64,fuel:AtomicU64,used:AtomicU64,output:Arc<AtomicUsize>,kind:BudgetKind,failed:AtomicBool,failure:std::sync::Mutex<Option<Fault>>}
impl SharedBudget{
 pub fn new(fuel:u64,output:usize)->Self{Self{initial:fuel,fuel:AtomicU64::new(fuel),used:AtomicU64::new(0),output:Arc::new(AtomicUsize::new(output)),kind:BudgetKind::Finite,failed:AtomicBool::new(false),failure:std::sync::Mutex::new(None)}}
 /// Trusted service control replenishes fuel only after a validated external
 /// completion. CPU-only loops still exhaust a finite slice of work.
 pub fn service_control(fuel:u64,output:usize)->Self{Self{kind:BudgetKind::Control,..Self::new(fuel,output)}}
 pub(crate) fn fork_service(&self,control:bool)->Arc<Self>{Arc::new(Self{output:Arc::clone(&self.output),kind:if control{BudgetKind::Control}else{BudgetKind::Request},..Self::new(self.initial,0)})}
 pub(crate) fn fork_startup(&self)->Arc<Self>{Arc::new(Self{output:Arc::clone(&self.output),kind:BudgetKind::Startup,..Self::new(self.initial,0)})}
 pub(crate) fn is_control(&self)->bool{self.kind==BudgetKind::Control}
 pub(crate) fn is_request(&self)->bool{self.kind==BudgetKind::Request}
 pub(crate) fn is_startup(&self)->bool{self.kind==BudgetKind::Startup}
 pub(crate) fn is_scoped_work(&self)->bool{matches!(self.kind,BudgetKind::Request|BudgetKind::Startup)}
 fn replenish_control(&self){if self.is_control(){self.fuel.store(self.initial,Ordering::Release);}}
 pub fn fuel_used(&self)->u64{if self.is_control(){self.used.load(Ordering::Acquire)}else{self.initial-self.fuel.load(Ordering::Acquire)}}
 pub fn failure(&self)->Option<Fault>{if self.failed.load(Ordering::Acquire){crate::lock(&self.failure).clone()}else{None}}
 pub(crate) fn fail(&self,fault:Fault){let mut failure=crate::lock(&self.failure);if failure.is_none(){*failure=Some(fault);self.failed.store(true,Ordering::Release);}}
 pub(crate) fn charge(&self,work:u64)->Result<(),Error>{
  self.fuel.fetch_update(Ordering::AcqRel,Ordering::Acquire,|remaining|remaining.checked_sub(work))
   .map(|_|{if self.is_control(){let _=self.used.fetch_update(Ordering::AcqRel,Ordering::Acquire,|used|Some(used.saturating_add(work)));}}).map_err(|_|{self.fail(Fault::FuelExceeded);Error::FuelExceeded})
 }
 pub(crate) fn charge_output(&self,bytes:usize)->Result<(),Error>{
  self.output.fetch_update(Ordering::AcqRel,Ordering::Acquire,|remaining|remaining.checked_sub(bytes))
   .map(|_|()).map_err(|_|{self.fail(Fault::OutputExceeded);Error::OutputExceeded})
 }
}
impl Default for Options{
 fn default()->Self{Self{fuel:10_000_000,deadline:None,cancel:None,max_depth:128,max_memory_bytes:64*1024*1024,max_output_bytes:1024*1024,shared:None}}
}
#[derive(Clone,Debug,PartialEq,Eq)]
pub enum Error{
 Plan(String),Machine(Fault),Cancelled,DeadlineExceeded,FuelExceeded,
 AlreadyFinished,NotWaiting,StaleTicket,RequestNotTaken,ReplyType(String),TicketExhausted,
 DepthExceeded,MemoryExceeded,OutputExceeded,
}
impl From<Fault> for Error{fn from(error:Fault)->Self{Self::Machine(error)}}
/// A process-local invocation and await generation. This is a correlation
/// fence, not authentication or a reusable durable request identity.
#[derive(Clone,Copy,Debug,PartialEq,Eq,Hash)]
pub struct AwaitTicket{invocation:u64,ordinal:u64,version:u64,release:[u8;32]}
impl AwaitTicket{
 pub fn invocation(&self)->u64{self.invocation}
 pub fn ordinal(&self)->u64{self.ordinal}
 pub fn code_version(&self)->u64{self.version}
 pub fn release_id(&self)->[u8;32]{self.release}
}
/// Intentionally not Clone: taking a request transfers its effect intent.
#[derive(Debug,PartialEq,Eq)]
pub struct AwaitRequest{
 pub ticket:AwaitTicket,pub callee:String,pub arguments:Vec<Value>,
 pub result_shape:Option<ValueShape>,
}
#[derive(Debug,PartialEq,Eq)]
pub enum Poll{Yielded,Awaiting(AwaitTicket),Complete(Option<Value>),Failed(Error)}
struct Waiting{ticket:AwaitTicket,carry:Vec<Value>,result:Option<ValueShape>,bind_result:bool,next:usize}
struct Parent{plan:Arc<OwnedPlan>,segment:usize,invocation:u64,ordinal:u64,waiting:Waiting,bytes:usize}
/// Logical positions only; diagnostics never copy captured/user values.
#[derive(Clone,Debug)]
pub struct FrameLocation{pub function:String,pub segment:usize,pub waiting_for:Option<String>,pub block:Option<usize>,pub operation:Option<usize>,pub precision:&'static str}
pub struct Frame{
 trace_terminal:bool,terminal_stack:Vec<FrameLocation>,
 lifetime:Arc<AtomicBool>,
 plan:Arc<OwnedPlan>,code:Arc<CodeImage>,machine:Option<Machine>,segment:usize,
 invocation:u64,ordinal:u64,remaining:u64,options:Options,
 waiting:Option<Waiting>,request:Option<AwaitRequest>,finished:bool,terminal_error:Option<Error>,
 stats:crate::eval::Stats,
 program:Option<Arc<OwnedProgram>>,parents:Vec<Parent>,parent_bytes:usize,output:Vec<u8>,output_used:usize,
 executable:Option<Arc<Executable>>,
}
const OWNED_ASYNC_JIT_MIN_BUDGET:u32=1024;
const OWNED_ASYNC_JIT_FUEL_MULTIPLIER:u64=1024;

struct SegmentJit{
 plan:Arc<OwnedPlan>,
 compiled:crate::cranelift_jit::EntryCache,
 helper_ids:HashMap<String,usize>,
 threshold:AtomicU64,
 call_counts:Vec<AtomicU64>,
 fuel_counts:Vec<AtomicU64>,
}
impl SegmentJit{
 fn new(plan:Arc<OwnedPlan>)->Self{
  let n=plan.segments().len();
  let helper_ids:HashMap<_,_>=plan.helpers().iter().enumerate().map(|(i,f)|(f.name.clone(),i)).collect();
  let compiled=crate::cranelift_jit::EntryCache::new(n+helper_ids.len());
  Self{
   plan,
   compiled,helper_ids,
   threshold:AtomicU64::new(crate::eval::initial_jit_promotion_threshold()),
   call_counts:(0..n).map(|_|AtomicU64::new(0)).collect(),
   fuel_counts:(0..n).map(|_|AtomicU64::new(0)).collect(),
  }
 }
 fn should_promote(&self,segment:usize)->bool{
  let threshold=self.threshold.load(Ordering::Relaxed);
  if threshold==0||segment>=self.call_counts.len(){return false;}
  let calls=self.call_counts[segment].fetch_add(1,Ordering::Relaxed)+1;
  let fuel=self.fuel_counts[segment].load(Ordering::Relaxed);
  calls>=threshold||fuel>=threshold.saturating_mul(OWNED_ASYNC_JIT_FUEL_MULTIPLIER)
 }
 fn record_fuel(&self,segment:usize,fuel:u64){
  if let Some(counter)=self.fuel_counts.get(segment){
   counter.fetch_add(fuel,Ordering::Relaxed);
  }
 }
 fn compiled(&self,segment:usize,name:&str)->Option<&crate::cranelift_jit::CompiledProgram>{
  let segments=self.plan.segments();
  let root=&segments.get(segment)?.function;
  self.compiled.get(name,|name|{
   if name==root.name { return Some((segment,root)); }
   let id=*self.helper_ids.get(name)?;
   Some((segments.len()+id,&self.plan.helpers()[id]))
  })
 }
}

pub struct Executable{
 program:Arc<OwnedProgram>,machines:HashMap<String,Vec<crate::call_stack::Prepared>>,
 native:Option<Arc<crate::native_segments::Engine>>,
 jit:HashMap<String,Arc<SegmentJit>>,
}
impl Executable{
 pub(crate) fn native_enabled(&self)->bool{self.native.is_some()}
 pub fn set_jit_promotion_threshold(&self,threshold:u64){
  for entry in self.jit.values(){entry.threshold.store(threshold,Ordering::Relaxed);}
 }
 pub fn is_jit_compiled(&self,name:&str)->bool{
  self.jit.get(name).is_some_and(|entry|entry.compiled.is_compiled())
 }
}
impl Frame{
 pub(crate) fn diagnostic_stack(&self)->Vec<FrameLocation>{
  if !self.terminal_stack.is_empty(){return self.terminal_stack.clone();}
  let position=|plan:&OwnedPlan,segment:usize,waiting:bool|FrameLocation{function:crate::service_events::clipped(plan.name(),512),segment,waiting_for:if waiting{match &plan.segments()[segment].exit{SegmentExit::Await{callee,..}=>Some(crate::service_events::clipped(callee,512)),_=>None}}else{None},block:None,operation:None,precision:"segment"};
  let mut stack=self.parents.iter().skip(self.parents.len().saturating_sub(63)).map(|parent|position(&parent.plan,parent.segment,true)).collect::<Vec<_>>();
  if let Some(machine)=&self.machine{let locations=machine.diagnostic_locations();let count=locations.len();for(index,(function,block,operation))in locations.into_iter().enumerate(){let function=if function.starts_with("__ucell_owned_async_segment"){crate::service_events::clipped(self.plan.name(),512)}else{function};stack.push(FrameLocation{function,segment:self.segment,waiting_for:None,block:Some(block),operation:Some(operation),precision:if index+1<count{"continuation"}else if self.is_native(){"native-checkpoint"}else{"mir-operation"}});}}
  else{stack.push(position(&self.plan,self.segment,self.waiting.is_some()));}
  if stack.len()>64{stack.drain(..stack.len()-64);}stack
 }
 pub(crate) fn trace_terminal(&mut self){self.trace_terminal=true;}
 pub(crate) fn is_native(&self)->bool{self.executable.as_ref().is_some_and(|exe|exe.native.is_some())}
 pub(crate) fn turn_id(&self)->u64{self.parents.first().map_or(self.invocation,|parent|parent.invocation)}
 pub(crate) fn event_version(&self)->(u64,u32,[u8;32]){(self.code.version,self.code.state_schema,self.code.release_id)}
 pub(crate) fn can_rebind(&self,next:&Executable)->bool{
  self.parked()&&self.program.as_deref().is_some_and(|old|old==next.program.as_ref())
 }
 pub(crate) fn parked(&self)->bool{!self.finished&&self.machine.is_none()&&self.waiting.is_some()&&self.request.is_none()}
 pub(crate) fn rebind(&mut self,next:Arc<Executable>,image:Arc<CodeImage>){
  debug_assert!(self.can_rebind(&next));
  self.plan=Arc::clone(&next.program.functions()[self.plan.name()]);
  for parent in &mut self.parents{parent.plan=Arc::clone(&next.program.functions()[parent.plan.name()]);}
  self.code=image;self.program=Some(Arc::clone(&next.program));self.executable=Some(next);
 }
 pub(crate) fn trace_shared(&self,domain:u64,roots:&mut crate::shared_resources::Edges){
  if let Some(machine)=&self.machine{machine.trace_shared(domain,roots);}
  let scan=|plan:&OwnedPlan,segment:usize,waiting:&Waiting,roots:&mut crate::shared_resources::Edges|{
   if let SegmentExit::Await{carry,..}=&plan.segments()[segment].exit{for(shape,value)in carry.iter().zip(&waiting.carry){crate::shared_resources::trace(shape,value,domain,&mut roots.cells);crate::shared_resources::trace_refs(shape,value,&mut roots.refs);}}
  };
  if let Some(waiting)=&self.waiting{scan(&self.plan,self.segment,waiting,roots);}
  for parent in &self.parents{scan(&parent.plan,parent.segment,&parent.waiting,roots);}
  if let (Some(request),SegmentExit::Await{arguments,..})=(&self.request,&self.plan.segments()[self.segment].exit){for(shape,value)in arguments.iter().zip(&request.arguments){crate::shared_resources::trace(shape,value,domain,&mut roots.cells);crate::shared_resources::trace_refs(shape,value,&mut roots.refs);}}
 }
 pub(crate) fn retain_request(&self,lease:&crate::shared_resources::Lease){
  if let (Some(request),SegmentExit::Await{arguments,..})=(&self.request,&self.plan.segments()[self.segment].exit){for(shape,value)in arguments.iter().zip(&request.arguments){lease.add(shape,value);}}
 }
}
impl Executable{
 pub fn prepare(program:Arc<OwnedProgram>)->Result<Arc<Self>,Error>{
  program.verify().map_err(|error|Error::Plan(error.0))?;
  let mut machines=HashMap::new();
  let mut jit=HashMap::new();
  for (name,plan) in program.functions(){
   let helpers=plan.helpers().iter().map(|f|(f.name.clone(),Arc::new(f.clone()))).collect::<HashMap<_,_>>();
   let mut segments=Vec::with_capacity(plan.segments().len());
   for segment in plan.segments(){
    let function=Arc::new(segment.function.clone());let mut table=helpers.clone();
    table.insert(function.name.clone(),Arc::clone(&function));
    segments.push(Machine::prepare_functions(function,Arc::new(table),true)?);
   }machines.insert(name.clone(),segments);
   jit.insert(name.clone(),Arc::new(SegmentJit::new(Arc::clone(plan))));
  }Ok(Arc::new(Self{program,machines,native:None,jit}))
 }
 pub fn program(&self)->&OwnedProgram{&self.program}
 pub(crate) fn program_arc(&self)->Arc<OwnedProgram>{Arc::clone(&self.program)}
 pub(crate) fn with_native(&self,native:Arc<crate::native_segments::Engine>)->Arc<Self>{Arc::new(Self{program:Arc::clone(&self.program),machines:self.machines.clone(),native:Some(native),jit:self.jit.clone()})}
}
fn fresh_invocation()->Result<u64,Error>{
 static NEXT:AtomicU64=AtomicU64::new(1);
 NEXT.fetch_update(Ordering::Relaxed,Ordering::Relaxed,|value|value.checked_add(1)).map_err(|_|Error::TicketExhausted)
}
fn make_machine(code:Arc<CodeImage>,plan:&OwnedPlan,segment:usize,parameters:Vec<Value>,executable:Option<&Executable>)->Result<Machine,Error>{
 let _profile=crate::perf::Span::new(crate::perf::Stage::MachineBuild);
 if let Some(executable)=executable{
  let prepared=executable.machines.get(plan.name()).and_then(|segments|segments.get(segment)).ok_or_else(||Error::Plan("prepared segment missing".into()))?;
  return Machine::with_prepared_functions_owned(code,prepared,parameters).map_err(Error::from);
 }
 let segment=plan.segments().get(segment).ok_or_else(||Error::Plan("Owned async segment out of range".into()))?;
 let function=Arc::new(segment.function.clone());
 let mut functions=plan.helpers().iter().map(|function|(function.name.clone(),Arc::new(function.clone()))).collect::<HashMap<_,_>>();
 functions.insert(function.name.clone(),Arc::clone(&function));
 Machine::with_output_functions_owned(code,function,Arc::new(functions),parameters).map_err(Error::from)
}
fn values_budget<'a>(values:impl IntoIterator<Item=&'a Value>)->Result<u64,Error>{
 let mut bytes=0usize;
 for value in values{
  bytes=bytes.checked_add(crate::eval::logical_value_bytes(value)?)
   .filter(|total|*total<=crate::MAX_MANAGED_FRAME_BYTES)
   .ok_or_else(||Error::Machine(Fault::InvalidValue("Owned async boundary exceeds 64 MiB logical budget".into())))?;
 }
 Ok(1+(bytes as u64)/64)
}
pub(crate) fn control(options:&Options)->Result<(),Error>{
 if options.cancel.as_ref().is_some_and(|flag|flag.load(Ordering::Acquire)){return Err(Error::Cancelled);}
 if options.deadline.is_some_and(|deadline|Instant::now()>=deadline){return Err(Error::DeadlineExceeded);}
 if let Some(fault)=options.shared.as_ref().and_then(|budget|budget.failure()){return Err(Error::Machine(fault));}
 Ok(())
}
impl Frame{
 pub fn new(code:Arc<CodeImage>,plan:Arc<OwnedPlan>,parameters:&[Value],options:Options)->Result<Self,Error>{
  Self::create(code,plan,parameters,options,None)
 }
 fn create(code:Arc<CodeImage>,plan:Arc<OwnedPlan>,parameters:&[Value],options:Options,executable:Option<Arc<Executable>>)->Result<Self,Error>{
  control(&options)?;
  if options.max_depth==0{return Err(Error::DepthExceeded);}
  if options.max_memory_bytes==0{return Err(Error::MemoryExceeded);}
  if executable.is_none(){let _profile=crate::perf::Span::new(crate::perf::Stage::PlanVerify);plan.verify().map_err(|error|Error::Plan(error.0))?;}
  if parameters.len()!=plan.parameters().len(){return Err(Error::ReplyType("Owned async parameter count mismatch".into()));}
  for (shape,value) in plan.parameters().iter().zip(parameters){shape.validate_value(value).map_err(|e|Error::ReplyType(e.0))?;}
  let loading=values_budget(parameters.iter())?;
  let remaining=options.fuel.checked_sub(loading).ok_or(Error::FuelExceeded)?;
  let mut initial=0usize;
  for value in parameters{initial=initial.checked_add(crate::eval::logical_value_bytes(value)?).ok_or(Error::MemoryExceeded)?;}
  initial=initial.checked_mul(2).and_then(|bytes|bytes.checked_add(plan.segments()[0].function.kinds.len()*
   (std::mem::size_of::<Option<Value>>()+std::mem::size_of::<usize>()))).ok_or(Error::MemoryExceeded)?;
  if initial>options.max_memory_bytes.min(crate::MAX_MANAGED_FRAME_BYTES){return Err(Error::MemoryExceeded);}
  if let Some(shared)=&options.shared{shared.charge(loading)?;}
  let machine=make_machine(Arc::clone(&code),&plan,0,parameters.to_vec(),executable.as_deref())?;
  control(&options)?;
  Ok(Self{lifetime:Arc::new(AtomicBool::new(true)),plan,code,machine:Some(machine),segment:0,invocation:fresh_invocation()?,ordinal:0,
   remaining,options,waiting:None,request:None,finished:false,terminal_error:None,
   stats:crate::eval::Stats{fuel_used:loading,max_depth:1,peak_memory_bytes:initial,..Default::default()},
   program:executable.as_ref().map(|executable|Arc::clone(&executable.program)),executable,parents:Vec::new(),parent_bytes:0,output:Vec::new(),output_used:0,trace_terminal:false,terminal_stack:vec![]})
 }
 /// Execute declared async bodies using an explicit, budget-sharing stack.
 /// Frame::new retains its low-level external-intent behavior.
 pub fn with_program(code:Arc<CodeImage>,program:Arc<OwnedProgram>,parameters:&[Value],options:Options)->Result<Self,Error>{
  {let _profile=crate::perf::Span::new(crate::perf::Stage::ProgramVerify);program.verify().map_err(|error|Error::Plan(error.0))?;}
  let entry=Arc::clone(program.functions().get(program.entry().name()).ok_or_else(||Error::Plan("missing async entry".into()))?);
  let mut frame=Self::new(code,entry,parameters,options)?;frame.program=Some(program);Ok(frame)
 }
 pub fn with_executable(code:Arc<CodeImage>,executable:Arc<Executable>,parameters:&[Value],options:Options)->Result<Self,Error>{
  let entry=Arc::clone(executable.program.functions().get(executable.program.entry().name()).ok_or_else(||Error::Plan("missing async entry".into()))?);
  Self::create(code,entry,parameters,options,Some(executable))
 }
 pub fn code_image(&self)->Arc<CodeImage>{Arc::clone(&self.code)}
 pub fn is_finished(&self)->bool{self.finished}
 pub fn fuel_remaining(&self)->u64{self.remaining}
 pub fn statistics(&self)->crate::eval::Stats{self.stats}
 pub fn output(&self)->&[u8]{&self.output}
 pub fn take_output(&mut self)->Vec<u8>{std::mem::take(&mut self.output)}
 pub(crate) fn deadline(&self)->Option<Instant>{self.options.deadline}
 pub(crate) fn execution_options(&self)->Options{self.options.clone()}
 pub(crate) fn task_lifetime(&self)->std::sync::Weak<AtomicBool>{Arc::downgrade(&self.lifetime)}
 pub(crate) fn uses_budget(&self,budget:&Arc<SharedBudget>)->bool{self.options.shared.as_ref().is_some_and(|current|Arc::ptr_eq(current,budget))}
 pub(crate) fn uses_cancel_flag(&self,flag:&Arc<AtomicBool>)->bool{
  self.options.cancel.as_ref().is_some_and(|current|Arc::ptr_eq(current,flag))
 }
 pub fn waiting_ticket(&self)->Option<AwaitTicket>{self.waiting.as_ref().map(|waiting|waiting.ticket)}
 /// The host owns submission once this succeeds. There is no automatic
 /// resubmission, retry, remote delivery guarantee or hidden blocking I/O.
 pub fn take_request(&mut self)->Option<AwaitRequest>{
  if self.finished{return None;}
  if let Err(error)=self.check_control(){self.clear();self.finished=true;self.terminal_error=Some(error);return None;}
  self.request.take()
 }
 fn clear(&mut self){
  if self.trace_terminal&&self.terminal_stack.is_empty(){self.terminal_stack=self.diagnostic_stack();}
  if let Some(machine)=&mut self.machine{machine.clear_values();}
  self.machine=None;self.waiting=None;self.request=None;self.parents.clear();self.parent_bytes=0;
 }
 pub fn cancel(&mut self){
  if !self.finished{self.finished=true;self.clear();self.terminal_error=Some(Error::Cancelled);}
 }
 fn check_control(&self)->Result<(),Error>{
  control(&self.options)
 }
 fn fail(&mut self,error:Error)->Poll{self.finished=true;self.clear();Poll::Failed(error)}
 fn charge(&mut self,work:u64)->Result<(),Error>{
  self.check_control()?;
  if work>self.remaining{if let Some(shared)=&self.options.shared{shared.fail(Fault::FuelExceeded);}return Err(Error::FuelExceeded);}
  if let Some(shared)=&self.options.shared{shared.charge(work)?;}
  self.remaining-=work;self.stats.fuel_used+=work;Ok(())
 }
 fn instruction_budget(&self,operation:Option<&nested::Op>)->Result<(u64,usize),Error>{
  let machine=self.machine.as_ref().ok_or_else(||Error::Plan("missing Owned async machine".into()))?;
  let mut bytes=0usize;
  if let Some(operation)=operation{
   if let nested::Op::Const{value,..}=operation{bytes=crate::eval::logical_value_bytes(value)?;}
   for reg in crate::eval::operand_iter(operation){
    bytes=bytes.checked_add(machine.register_bytes(reg)?).ok_or(Error::FuelExceeded)?;
   }
  }else{
   // A block entry executes a parallel Phi group; including every available
   // register conservatively bounds its possible aggregate copies.
   bytes=machine.live_register_bytes()?;
  }
  let scalar=|reg:nested::Reg|->Result<usize,Error>{match machine.registers.get(reg.0).and_then(Option::as_ref){
   Some(Value::U64(value))=>usize::try_from(*value).map_err(|_|Error::MemoryExceeded),
   Some(Value::I64(value))=>usize::try_from(*value).map_err(|_|Error::MemoryExceeded),
   _=>Err(Error::Plan("sequence capacity needs an integer".into())),
  }};
  let growth=match operation{
   Some(nested::Op::VecNew{capacity,..})=>scalar(*capacity)?.checked_mul(std::mem::size_of::<Value>()).ok_or(Error::MemoryExceeded)?,
   Some(nested::Op::VecReserve{source,additional,..})=>{
    let Some(Value::Vector{elements,capacity})=machine.registers.get(source.0).and_then(Option::as_ref) else{return Err(Error::Plan("Vec reserve source missing".into()));};
    elements.len().checked_add(scalar(*additional)?).map(|needed|needed.max(capacity.saturating_mul(2)))
     .and_then(|capacity|capacity.checked_mul(std::mem::size_of::<Value>())).ok_or(Error::MemoryExceeded)?
   },
   Some(nested::Op::Call{name,..})if ucellc_mir::codecs::is_builtin(name)=>{
    let expanded=if name=="std::term::decode_tokens"{ucellc_mir::codecs::expanded_token_scratch(bytes)}else{0};
    bytes.checked_mul(40).and_then(|size|size.checked_add(expanded+1024)).ok_or(Error::MemoryExceeded)?
   },
   Some(nested::Op::Call{name,..}|nested::Op::CallUnit{name,..}) if !is_print(name)=>{
    if self.parents.len()+machine.call_depth()>=self.options.max_depth.min(crate::call_stack::MAX_CALL_DEPTH){return Err(Error::DepthExceeded);}
    self.plan.helpers().iter().find(|function|&function.name==name)
     .map_or(0,|function|function.kinds.len()*(std::mem::size_of::<Option<Value>>()+std::mem::size_of::<usize>()))
   },
   _=>0,
  };
  let memory=machine.managed_memory_bytes()?.checked_add(self.ancestor_bytes()?).and_then(|total|total.checked_add(bytes.checked_mul(4)?))
   .and_then(|bytes|bytes.checked_add(growth)).ok_or(Error::MemoryExceeded)?;
  Ok((1+(bytes as u64)/64,memory))
 }
 /// A scheduling slice counts instruction boundaries, independent of the
 /// total request fuel. A single bulk primitive is not resumable internally.
 pub fn poll(&mut self,budget:u32)->Poll{
  if let Some(error)=self.terminal_error.take(){return Poll::Failed(error);}
  if self.finished{return Poll::Failed(Error::AlreadyFinished);}
  if let Err(error)=self.check_control(){return self.fail(error);}
  if let Some(waiting)=&self.waiting{return Poll::Awaiting(waiting.ticket);}
  if budget==0{return Poll::Yielded;}
  if let Some(engine)=self.executable.as_ref().and_then(|exe|exe.native.clone()){
   let result=(||{
    let mut quantum=engine.quantum(budget);
    while quantum>0{
     self.check_control()?;let before=self.remaining;
     let machine=self.machine.as_ref().ok_or_else(||Error::Plan("native segment machine missing".into()))?;
     let function=Arc::clone(&machine.function);let cursor=machine.cursor;
     let operation=if cursor.entered{function.blocks[cursor.block].operations.get(cursor.next_op)}else{None};
     let owned_host=cursor.entered&&operation.is_some()&&engine.is_owned_host_op(self.plan.name(),self.segment,machine);
     let control=!cursor.entered||owned_host||operation.is_none_or(ucellc_llvm::nested_llvm::checkpoints::host_call);
     if control{
      let(work,memory)=self.instruction_budget(operation)?;
      if memory>self.options.max_memory_bytes.min(crate::MAX_MANAGED_FRAME_BYTES){return Err(Error::MemoryExceeded);}
      self.stats.peak_memory_bytes=self.stats.peak_memory_bytes.max(memory);self.charge(work)?;self.stats.steps+=1;engine.control_step();
      if let Some(completed)=self.machine.as_mut().unwrap().native_control_step(owned_host)?{
       if !completed.state.is_empty(){return Err(Error::Plan("native ordinary segment returned Actor captures".into()));}
       return self.complete_segment(completed.reply);
      }
     }else{
      let memory=machine.managed_memory_bytes()?.checked_add(self.ancestor_bytes()?).ok_or(Error::MemoryExceeded)?;
      let depth=self.parents.len()+machine.call_depth()-1;
      engine.execute(self.plan.name(),self.segment,self.machine.as_mut().unwrap(),&self.options,&mut self.remaining,&mut self.stats,memory,depth,&mut self.output,&mut self.output_used)?;
     }
     let machine=self.machine.as_ref().unwrap();self.stats.max_depth=self.stats.max_depth.max(self.parents.len()+machine.call_depth());
     let memory=machine.managed_memory_bytes()?.checked_add(self.ancestor_bytes()?).ok_or(Error::MemoryExceeded)?;
     if memory>self.options.max_memory_bytes.min(crate::MAX_MANAGED_FRAME_BYTES){return Err(Error::MemoryExceeded);}
     self.stats.peak_memory_bytes=self.stats.peak_memory_bytes.max(memory);
     quantum=quantum.saturating_sub(before.saturating_sub(self.remaining).max(1));
    }
    engine.yielded();Ok(Poll::Yielded)
   })();return match result{Ok(outcome)=>outcome,Err(error)=>self.fail(error)};
  }
  let jit_entry=if budget>=OWNED_ASYNC_JIT_MIN_BUDGET{
   self.executable.as_ref().and_then(|exe|exe.jit.get(self.plan.name()).cloned())
  }else{None};
  if let Some(seg_jit)=&jit_entry{
   let at_entry=self.machine.as_ref().is_some_and(|m|m.cursor.block==0&&m.cursor.next_op==0&&!m.cursor.entered);
   if at_entry&&seg_jit.should_promote(self.segment){
    if let Some(poll)=self.try_run_jit_segment(seg_jit){return poll;}
   }
  }
  let fuel_before=self.stats.fuel_used;
  let seg_id=self.segment;
  let ticks=budget.min(16_384);
  let mut pinned:Option<Arc<nested::Function>>=None;
  for _ in 0..ticks{
   let Some(machine)=self.machine.as_ref() else{return self.fail(Error::Plan("missing active Owned async segment".into()));};
   if pinned.as_ref().is_none_or(|function|!Arc::ptr_eq(function,&machine.function)){pinned=Some(Arc::clone(&machine.function));}
   let result=self.step(pinned.as_ref().unwrap());
   match result{
    Ok(Some(outcome))=>{
     if let Some(seg_jit)=&jit_entry{seg_jit.record_fuel(seg_id,self.stats.fuel_used.saturating_sub(fuel_before));}
     return outcome;
    }
    Ok(None)=>{},Err(error)=>return self.fail(error),
   }
  }
  if let Some(seg_jit)=&jit_entry{seg_jit.record_fuel(seg_id,self.stats.fuel_used.saturating_sub(fuel_before));}
  Poll::Yielded
 }
 fn try_run_jit_segment(&mut self,seg_jit:&SegmentJit)->Option<Poll>{
  let machine=self.machine.as_ref()?;
  let fn_name=machine.function.name.clone();
  let compiled=seg_jit.compiled(self.segment,&fn_name)?;
  let mut params=Vec::with_capacity(machine.function.parameters.len());
  for &reg in &machine.function.parameters{
   params.push(machine.registers.get(reg.0)?.as_ref()?.clone());
  }
  let ancestor=self.ancestor_bytes().ok()?;
  let max_mem=self.options.max_memory_bytes.min(crate::MAX_MANAGED_FRAME_BYTES).saturating_sub(ancestor);
  let max_depth=self.options.max_depth.min(crate::call_stack::MAX_CALL_DEPTH).saturating_sub(self.parents.len());
  let max_out=self.options.max_output_bytes.saturating_sub(self.output_used);
  let jit_opts=crate::eval::Options{
   fuel:self.remaining,
   max_depth,
   max_memory_bytes:max_mem,
   max_output_bytes:max_out,
   deadline:self.options.deadline,
   cancel:self.options.cancel.clone(),
  };
  let out=compiled.run(&fn_name,&params,&jit_opts)?;
  if !out.output.is_empty(){
   self.output.extend_from_slice(&out.output);
   self.output_used=self.output_used.saturating_add(out.output.len());
  }
  let used=out.stats.fuel_used;
  self.remaining=self.remaining.saturating_sub(used);
  self.stats.fuel_used=self.stats.fuel_used.saturating_add(used);
  self.stats.steps=self.stats.steps.saturating_add(out.stats.steps);
  self.stats.max_depth=self.stats.max_depth.max(self.parents.len().saturating_add(out.stats.max_depth));
  self.stats.peak_memory_bytes=self.stats.peak_memory_bytes.max(ancestor.saturating_add(out.stats.peak_memory_bytes));
  self.stats.backend=out.stats.backend;
  if let Some(shared)=&self.options.shared{
   if let Err(err)=shared.charge(used){return Some(self.fail(err));}
  }
  if let Some(err)=out.error{
   let mapped=match err{
    crate::eval::Error::FuelExceeded=>{
     if let Some(shared)=&self.options.shared{shared.fail(Fault::FuelExceeded);}
     Error::FuelExceeded
    }
    crate::eval::Error::DepthExceeded=>Error::DepthExceeded,
    crate::eval::Error::MemoryExceeded=>Error::MemoryExceeded,
    crate::eval::Error::OutputExceeded=>Error::OutputExceeded,
    crate::eval::Error::Cancelled=>Error::Cancelled,
    crate::eval::Error::DeadlineExceeded=>Error::DeadlineExceeded,
    crate::eval::Error::InvalidPlan(m)=>Error::Plan(m),
    crate::eval::Error::InvalidValue(m)=>Error::Machine(Fault::InvalidValue(m)),
    crate::eval::Error::Runtime(f)=>Error::Machine(f),
    crate::eval::Error::ShutdownTimeout=>Error::DeadlineExceeded,
   };
   return Some(self.fail(mapped));
  }
  match self.complete_segment(out.reply){
   Ok(poll)=>Some(poll),
   Err(err)=>Some(self.fail(err)),
  }
 }
 fn step(&mut self,function:&Arc<nested::Function>)->Result<Option<Poll>,Error>{
  // charge() checks cancellation/deadline before every instruction. Avoid
  // querying the clock twice at the same boundary; poll() checks parked frames.
  let machine=self.machine.as_ref().ok_or_else(||Error::Plan("missing active Owned async segment".into()))?;
  let cursor=machine.cursor;
  let block=function.blocks.get(cursor.block).ok_or_else(||Error::Plan("Owned async block out of range".into()))?;
  let operation=if cursor.entered{block.operations.get(cursor.next_op)}else{None};
  let (work,memory)=self.instruction_budget(operation)?;
  if memory>self.options.max_memory_bytes.min(crate::MAX_MANAGED_FRAME_BYTES){return Err(Error::MemoryExceeded);}
  self.stats.peak_memory_bytes=self.stats.peak_memory_bytes.max(memory);
  self.charge(work)?;self.stats.steps+=1;
  if let Some(nested::Op::CallUnit{name,args})=operation{
   if is_print(name){self.capture_print(name,args)?;self.machine.as_mut().unwrap().cursor.next_op+=1;return Ok(None);}
  }
  if let Some(completed)=self.machine.as_mut().unwrap().step_pinned(function)?{
   if !completed.state.is_empty(){return Err(Error::Plan("Actor capture in ordinary async segment".into()));}
   return self.complete_segment(completed.reply).map(Some);
  }
  if let Some(machine)=&self.machine{
   self.stats.max_depth=self.stats.max_depth.max(self.parents.len()+machine.call_depth());
   let memory=machine.managed_memory_bytes()?.checked_add(self.ancestor_bytes()?).ok_or(Error::MemoryExceeded)?;
   if memory>self.options.max_memory_bytes.min(crate::MAX_MANAGED_FRAME_BYTES){return Err(Error::MemoryExceeded);}
   self.stats.peak_memory_bytes=self.stats.peak_memory_bytes.max(memory);
  }
  Ok(None)
 }
 fn complete_segment(&mut self,reply:Option<Value>)->Result<Poll,Error>{
  self.check_control()?;
  match &self.plan.segments()[self.segment].exit{
   SegmentExit::Match{targets}=>{
    let Some(Value::Variant{tag,payload:Some(payload)})=reply else{return Err(Error::Plan("async match did not return a tagged packet".into()))};
    let next=*targets.get(tag as usize).ok_or_else(||Error::Plan("async match tag out of range".into()))?;
    let Value::Record(mut values)=*payload else{return Err(Error::Plan("async match payload is not a record".into()))};
    if self.plan.segments()[next].function.signature.parameters.is_empty(){values.clear();}
    self.load_segment(next,values)?;Ok(Poll::Yielded)
   },
   SegmentExit::Complete=>{
    match (self.plan.result(),reply.as_ref()){
     (None,None)=>{},(Some(shape),Some(value))=>shape.validate_value(value).map_err(|e|Error::ReplyType(e.0))?,
     _=>return Err(Error::ReplyType("Owned async return presence mismatch".into())),
    }
    self.check_control()?;
    if self.parents.is_empty(){self.finished=true;self.clear();Ok(Poll::Complete(reply))}
    else{self.return_async(reply)?;Ok(Poll::Yielded)}
   }
   SegmentExit::Await{callee,arguments,result,carry,bind_result,next}=>{
    let Some(Value::Record(values))=reply else{return Err(Error::Plan("Owned async boundary did not return a record".into()));};
    let expected=arguments.len()+carry.len();
    if values.len()!=expected.max(1){return Err(Error::Plan("Owned async boundary field count mismatch".into()));}
    values_budget(values.iter())?;
    let mut values=values.into_iter();
    let args=values.by_ref().take(arguments.len()).collect::<Vec<_>>();
    let carried=values.take(carry.len()).collect::<Vec<_>>();
    for (value,shape) in args.iter().zip(arguments){shape.validate_value(value).map_err(|e|Error::ReplyType(e.0))?;}
    for (value,shape) in carried.iter().zip(carry){shape.validate_value(value).map_err(|e|Error::ReplyType(e.0))?;}
    self.check_control()?;
    self.ordinal=self.ordinal.checked_add(1).ok_or(Error::TicketExhausted)?;
    let ticket=AwaitTicket{invocation:self.invocation,ordinal:self.ordinal,version:self.code.version,release:self.code.release_id};
    self.request=Some(AwaitRequest{ticket,callee:callee.clone(),arguments:args,result_shape:result.clone()});
    self.waiting=Some(Waiting{ticket,carry:carried,result:result.clone(),bind_result:*bind_result,next:*next});
    if let Some(machine)=&mut self.machine{machine.clear_values();}self.machine=None;
    let target=self.program.as_ref().and_then(|program|program.functions().get(callee)).cloned();
    if let Some(target)=target{self.enter_async(target)?;Ok(Poll::Yielded)}else{Ok(Poll::Awaiting(ticket))}
   }
   SegmentExit::Jump{next,carry}=>{
    let next=*next;let count=carry.len();
    let Some(Value::Record(mut values))=reply else{return Err(Error::Plan("async jump boundary did not return a record".into()));};
    if values.len()!=count.max(1){return Err(Error::Plan("async jump carrier count mismatch".into()));}
    if count==0{values.clear();}
    self.load_segment(next,values)?;Ok(Poll::Yielded)
   }
   SegmentExit::Branch{yes,no,carry}=>{
    let Some(Value::Record(mut values))=reply else{return Err(Error::Plan("async branch boundary did not return a record".into()));};
    if values.len()!=carry.len()+1{return Err(Error::Plan("async branch carrier count mismatch".into()));}
    let Value::Bool(condition)=values.remove(0) else{return Err(Error::Plan("async branch condition is not bool".into()));};
    let edge=if condition{yes.clone()}else{no.clone()};
    // Retire old registers before allocating the projected next-frame inputs.
    if let Some(machine)=&mut self.machine{machine.clear_values();}self.machine=None;
    let mut bytes=self.ancestor_bytes()?;
    for value in &values{bytes=bytes.checked_add(crate::eval::logical_value_bytes(value)?).ok_or(Error::MemoryExceeded)?;}
    bytes=bytes.checked_add(values.capacity().saturating_sub(values.len())*std::mem::size_of::<Value>()).ok_or(Error::MemoryExceeded)?;
    let storage=edge.slots.len().checked_mul(std::mem::size_of::<Value>()).ok_or(Error::MemoryExceeded)?;
    if bytes.checked_add(storage).is_none_or(|total|total>self.options.max_memory_bytes.min(crate::MAX_MANAGED_FRAME_BYTES)){return Err(Error::MemoryExceeded);}
    self.charge(values.len() as u64+1)?;
    let mut inputs=Vec::new();inputs.try_reserve_exact(edge.slots.len()).map_err(|_|Error::MemoryExceeded)?;
    let memory=bytes.checked_add(inputs.capacity()*std::mem::size_of::<Value>()).ok_or(Error::MemoryExceeded)?;
    if memory>self.options.max_memory_bytes.min(crate::MAX_MANAGED_FRAME_BYTES){return Err(Error::MemoryExceeded);}
    self.stats.peak_memory_bytes=self.stats.peak_memory_bytes.max(memory);
    let mut slots=edge.slots.iter().copied().peekable();
    for (index,value) in values.into_iter().enumerate(){if slots.peek()==Some(&index){inputs.push(value);slots.next();}}
    if slots.next().is_some(){return Err(Error::Plan("async branch projection out of range".into()));}
    self.load_segment(edge.target,inputs)?;Ok(Poll::Yielded)
   }
  }
 }
 fn load_segment(&mut self,next:usize,parameters:Vec<Value>)->Result<(),Error>{
  let segment=self.plan.segments().get(next).ok_or_else(||Error::Plan("async control target out of range".into()))?;
  let storage=segment.function.kinds.len().checked_mul(std::mem::size_of::<Option<Value>>()+std::mem::size_of::<usize>()).ok_or(Error::MemoryExceeded)?;
  let mut bytes=0usize;
  for value in &parameters{bytes=bytes.checked_add(crate::eval::logical_value_bytes(value)?).ok_or(Error::MemoryExceeded)?;}
  let memory=bytes.checked_mul(2).and_then(|bytes|bytes.checked_add(storage))
   .and_then(|bytes|bytes.checked_add(self.ancestor_bytes().ok()?)).ok_or(Error::MemoryExceeded)?;
  if memory>self.options.max_memory_bytes.min(crate::MAX_MANAGED_FRAME_BYTES){return Err(Error::MemoryExceeded);}
  self.stats.peak_memory_bytes=self.stats.peak_memory_bytes.max(memory);
  self.charge(values_budget(parameters.iter())?)?;
  if let Some(machine)=&mut self.machine{machine.clear_values();}self.machine=None;
  let machine=make_machine(Arc::clone(&self.code),&self.plan,next,parameters,self.executable.as_deref())?;
  self.check_control()?;self.machine=Some(machine);self.segment=next;Ok(())
 }
 /// Wrong/stale tickets and wrong reply types preserve the wait. A successful
 /// resume consumes it once; another response cannot overwrite a newer await.
 pub fn resume(&mut self,ticket:AwaitTicket,reply:Option<Value>)->Result<(),Error>{
  self.resume_inner(ticket,reply,true)
 }
 fn resume_inner(&mut self,ticket:AwaitTicket,reply:Option<Value>,external:bool)->Result<(),Error>{
  if self.finished{return Err(Error::AlreadyFinished);}
  if let Err(error)=self.check_control(){self.finished=true;self.clear();return Err(error);}
  let waiting=self.waiting.as_ref().ok_or(Error::NotWaiting)?;
  if waiting.ticket!=ticket{return Err(Error::StaleTicket);}
  if self.request.is_some(){return Err(Error::RequestNotTaken);}
  match (&waiting.result,reply.as_ref()){
   (None,None)=>{},(Some(shape),Some(value))=>shape.validate_value(value).map_err(|e|Error::ReplyType(e.0))?,
   _=>return Err(Error::ReplyType("Owned async reply presence mismatch".into())),
  }
  let loading=values_budget(waiting.carry.iter().chain(reply.iter()))?;
  let mut bytes=0usize;
  for value in waiting.carry.iter().chain(reply.iter()){
   bytes=bytes.checked_add(crate::eval::logical_value_bytes(value)?).ok_or(Error::MemoryExceeded)?;
  }
  let storage=self.plan.segments()[waiting.next].function.kinds.len()*(std::mem::size_of::<Option<Value>>()+std::mem::size_of::<usize>());
  let memory=bytes.checked_mul(2).and_then(|bytes|bytes.checked_add(storage))
   .and_then(|bytes|bytes.checked_add(self.ancestor_bytes().ok()?)).ok_or(Error::MemoryExceeded)?;
  if memory>self.options.max_memory_bytes.min(crate::MAX_MANAGED_FRAME_BYTES){
   self.finished=true;self.clear();return Err(Error::MemoryExceeded);
  }
  self.stats.peak_memory_bytes=self.stats.peak_memory_bytes.max(memory);
  if let Some(budget)=self.options.shared.as_ref().filter(|budget|external&&budget.is_control()){
   budget.replenish_control();self.remaining=self.options.fuel;
  }
  if let Err(error)=self.charge(loading){self.finished=true;self.clear();return Err(error);}
  let mut waiting=self.waiting.take().unwrap();
  if waiting.bind_result{waiting.carry.push(reply.unwrap());}
  let next=waiting.next;
  match make_machine(Arc::clone(&self.code),&self.plan,next,waiting.carry,self.executable.as_deref()){
   Ok(machine)=>{
    if let Err(error)=self.check_control(){self.finished=true;self.clear();return Err(error);}
    self.machine=Some(machine);self.segment=next;Ok(())
   }
   Err(error)=>{self.finished=true;self.clear();Err(error)}
  }
 }
}

impl Drop for Frame{fn drop(&mut self){self.lifetime.store(false,Ordering::Release);}}
