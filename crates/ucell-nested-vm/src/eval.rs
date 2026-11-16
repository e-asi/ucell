//! Bounded ordinary-function execution of verified Typed MIR, without clang.
//!
//! This is an in-process synchronous interpreter, not an OS sandbox. It shares
//! the Actor machine's value operations, but has its own ordinary call stack
//! and return protocol: no Actor recoverable flag, state commit or native code
//! image is involved. A data-only CodeImage pin satisfies the shared register
//! machine's ownership invariant and never loads native code.
//!
//! Fuel is cumulative across calls and charged for input size before bulk
//! operations. Cancellation/deadlines are checked at instruction boundaries;
//! they cannot preempt a Rust collection primitive already in progress. Memory
//! accounting conservatively includes live register/value storage, logical Vec
//! capacity, captured output and operation scratch. It excludes immutable MIR,
//! allocator metadata and host RSS, and is not a hard process memory limit.
use std::collections::HashMap;
use std::fmt;
use std::mem::size_of;
use std::sync::atomic::{AtomicBool,Ordering};
use std::sync::Arc;
use std::time::Instant;
use ucell_code_lifetime::CodeImage;
use ucellc_mir::nested::{self,Exit,Function,Op,Reg};
use ucellc_mir::sum_layout::{Value,ValueShape};
use super::{Cursor,Fault,Machine};

#[derive(Clone,Debug)]
pub struct Options{
 pub fuel:u64,
 pub max_depth:usize,
 pub max_memory_bytes:usize,
 pub max_output_bytes:usize,
 pub deadline:Option<Instant>,
 pub cancel:Option<Arc<AtomicBool>>,
}
impl Default for Options{
 fn default()->Self{Self{
  fuel:10_000_000,max_depth:128,max_memory_bytes:64*1024*1024,
  max_output_bytes:1024*1024,deadline:None,cancel:None,
 }}
}
#[derive(Clone,Debug,PartialEq,Eq)]
pub enum Error{
 InvalidPlan(String),InvalidValue(String),FuelExceeded,DepthExceeded,
 MemoryExceeded,OutputExceeded,Cancelled,DeadlineExceeded,ShutdownTimeout,Runtime(Fault),
}
impl Error{
 pub fn code(&self)->&'static str{match self{
  Self::InvalidPlan(_)=>"E_INVALID_PLAN",Self::InvalidValue(_)=>"E_INVALID_VALUE",
  Self::FuelExceeded=>"E_FUEL",Self::DepthExceeded=>"E_DEPTH",
  Self::MemoryExceeded=>"E_MEMORY",Self::OutputExceeded=>"E_OUTPUT",
  Self::Cancelled=>"E_CANCELLED",Self::DeadlineExceeded=>"E_DEADLINE",
  Self::ShutdownTimeout=>"E_SHUTDOWN_TIMEOUT",
  Self::Runtime(_)=>"E_RUNTIME",
 }}
}
impl fmt::Display for Error{
 fn fmt(&self,f:&mut fmt::Formatter<'_>)->fmt::Result{
  match self{
   Self::InvalidPlan(message)|Self::InvalidValue(message)=>write!(f,"{}: {message}",self.code()),
   Self::Runtime(fault)=>write!(f,"{}: {fault:?}",self.code()),
   _=>f.write_str(self.code()),
  }
 }
}
impl std::error::Error for Error{}
impl From<Fault> for Error{
 fn from(error:Fault)->Self{match error{
  Fault::Cancelled=>Self::Cancelled,Fault::DeadlineExceeded=>Self::DeadlineExceeded,
  Fault::FuelExceeded=>Self::FuelExceeded,Fault::DepthExceeded=>Self::DepthExceeded,Fault::MemoryExceeded=>Self::MemoryExceeded,
  Fault::OutputExceeded=>Self::OutputExceeded,
  Fault::InvalidPlan(message)=>Self::InvalidPlan(message),
  Fault::InvalidValue(message)=>Self::InvalidValue(message),
  other=>Self::Runtime(other),
 }}
}
#[derive(Clone,Copy,Debug,Default,PartialEq,Eq)]
pub struct Stats{
 pub fuel_used:u64,pub steps:u64,pub max_depth:usize,
 /// Conservative accounted live bytes plus operation scratch, not host RSS.
 pub peak_memory_bytes:usize,
}
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct Outcome{
 pub reply:Option<Value>,pub output:Vec<u8>,pub stats:Stats,pub error:Option<Error>,
}
/// A successful session return carries bindings separately from its ordinary
/// reply. Errors always discard every candidate binding, while preserving the
/// invocation's captured output and statistics.
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct SessionOutcome{pub outcome:Outcome,pub bindings:Vec<Value>}

/// Interpreter-only retained values at the root return. Ordinary MIR and its
/// reply ABI stay unchanged; the verified side table cannot be invoked through
/// a helper or through Program::run.
pub struct SessionProgram{
 program:Program,entry:String,bindings:Vec<ValueShape>,returns:HashMap<usize,Vec<Reg>>,
}
impl SessionProgram{
 pub fn new(plan:nested::session::Plan)->Result<Self,Error>{
  nested::session::verify(&plan).map_err(|error|Error::InvalidPlan(error.0))?;
  let program=Program::new(plan.functions)?;
  Ok(Self{program,entry:plan.entry,bindings:plan.bindings,
   returns:plan.returns.into_iter().map(|site|(site.block.0,site.values)).collect()})
 }
 pub fn run(&self,parameters:&[Value],options:Options)->SessionOutcome{
  self.run_with_output(parameters,options,Vec::new())
 }
 /// Continue an invocation's captured output without copying previous chunks.
 /// The supplied buffer counts against this segment's total memory/output
 /// limits; only new execution is charged to the returned fuel statistics.
 pub(super) fn run_with_output(&self,parameters:&[Value],mut options:Options,output:Vec<u8>)->SessionOutcome{
  // Runner counts the logical output length. Preserve and separately reserve
  // capacity already allocated by previous async segments, without charging
  // their old bytes to this segment's fuel a second time.
  let memory_limit=options.max_memory_bytes;
  let output_spare=output.capacity().saturating_sub(output.len());
  options.max_memory_bytes=options.max_memory_bytes.saturating_sub(output_spare);
  let mut runner=Runner{program:&self.program,session:Some(self),remaining:options.fuel,options,frames:Vec::new(),
   live_bytes:0,retained:Vec::new(),retained_bytes:0,output,stats:Stats::default()};
  let result=if runner.output.len()>runner.options.max_output_bytes{Err(Error::OutputExceeded)}
   else if runner.output.capacity()>memory_limit{Err(Error::MemoryExceeded)}
   else{runner.memory(0).and_then(|()|runner.execute(&self.entry,parameters))};
  runner.stats.peak_memory_bytes=runner.stats.peak_memory_bytes.saturating_add(output_spare).max(runner.output.capacity());
  let (reply,error,bindings)=match result{
   Ok(reply)=>(reply,None,std::mem::take(&mut runner.retained)),
   Err(error)=>{runner.retained.clear();(None,Some(error),Vec::new())},
  };
  SessionOutcome{outcome:Outcome{reply,output:runner.output,stats:runner.stats,error},bindings}
 }
}
/// A closed set of concrete, synchronous ordinary functions. Construction
/// verifies every function against exactly these definitions and four print
/// intrinsics; unresolved/external calls and Actor captures are rejected.
pub struct Program{
 functions:HashMap<String,Arc<Function>>,pin:Arc<CodeImage>,
}
impl Program{
 pub fn new(functions:Vec<Function>)->Result<Self,Error>{
  if functions.is_empty()||functions.len()>4096{
   return Err(Error::InvalidPlan("ordinary program needs 1..=4096 functions".into()));
  }
  let mut signatures=nested::intrinsic_signatures();
  for function in &functions{
   if function.recoverable||!function.captures.is_empty()||function.blocks.iter()
    .any(|block|matches!(block.exit,Some(Exit::ReturnCaptured{..}))){
    return Err(Error::InvalidPlan("ordinary execution does not accept Actor captures/recoverable functions".into()));
   }
   if signatures.insert(function.name.clone(),function.signature.clone()).is_some(){
    return Err(Error::InvalidPlan(format!("duplicate or reserved function {}",function.name)));
   }
  }
  for function in &functions{
   nested::verify(function,&signatures).map_err(|error|Error::InvalidPlan(error.0))?;
  }
  Ok(Self{functions:functions.into_iter().map(|f|(f.name.clone(),Arc::new(f))).collect(),
   pin:Arc::new(CodeImage::new(0,[0;32],0,()))})
 }
 pub fn run(&self,entry:&str,parameters:&[Value],options:Options)->Outcome{
  let mut runner=Runner{program:self,session:None,remaining:options.fuel,options,frames:Vec::new(),
   live_bytes:0,retained:Vec::new(),retained_bytes:0,output:Vec::new(),stats:Stats::default()};
  let result=runner.execute(entry,parameters);
  let (reply,error)=match result{Ok(reply)=>(reply,None),Err(error)=>(None,Some(error))};
  Outcome{reply,output:runner.output,stats:runner.stats,error}
 }
}

#[derive(Clone,Copy,Debug,Default)]
struct Metric{bytes:usize,work:u64}
fn add(a:usize,b:usize)->Result<usize,Error>{a.checked_add(b).ok_or(Error::MemoryExceeded)}
fn mul(a:usize,b:usize)->Result<usize,Error>{a.checked_mul(b).ok_or(Error::MemoryExceeded)}
fn work_add(a:u64,b:u64)->Result<u64,Error>{a.checked_add(b).ok_or(Error::FuelExceeded)}
fn children_metric(result:&mut Metric,values:&[Value],capacity:usize)->Result<(),Error>{
 result.bytes=add(result.bytes,mul(capacity,size_of::<Value>())?)?;
 for value in values{
  let child=metric(value)?;
  result.bytes=add(result.bytes,child.bytes-size_of::<Value>())?;
  result.work=work_add(result.work,child.work)?;
 }
 Ok(())
}
fn metric(value:&Value)->Result<Metric,Error>{
 let mut result=Metric{bytes:size_of::<Value>(),work:1};
 match value{
  Value::Text(text)=>{result.bytes=add(result.bytes,text.capacity())?;result.work=work_add(result.work,text.len() as u64)?;}
  Value::Bytes(bytes)=>{result.bytes=add(result.bytes,bytes.capacity())?;result.work=work_add(result.work,bytes.len() as u64)?;}
  Value::Array(values)|Value::Slice(values)|Value::Record(values)=>children_metric(&mut result,values,values.capacity())?,
  Value::Vector{elements,capacity}=>children_metric(&mut result,elements,(*capacity).max(elements.capacity()))?,
  Value::Map(entries)=>{
   result.bytes=add(result.bytes,mul(entries.capacity(),size_of::<(Value,Value)>())?)?;
   for (key,value) in entries{
    for child in [key,value]{
     let child=metric(child)?;result.bytes=add(result.bytes,child.bytes-size_of::<Value>())?;
     result.work=work_add(result.work,child.work)?;
    }
   }
  }
  Value::Some(child)|Value::Ok(child)|Value::Err(child)|Value::Variant{payload:Some(child),..}=>{
   let child=metric(child)?;result.bytes=add(result.bytes,child.bytes)?;
   result.work=work_add(result.work,child.work)?;
  }
  Value::I64(_)|Value::U64(_)|Value::Bool(_)|Value::None|Value::Variant{payload:None,..}=>{},
 }
 Ok(result)
}
pub(super) fn logical_value_bytes(value:&Value)->Result<usize,Fault>{
 metric(value).map(|metric|metric.bytes).map_err(|error|Fault::InvalidValue(error.to_string()))
}
struct Frame{machine:Machine,metrics:Vec<Metric>,bytes:usize,return_to:Option<Reg>}
impl Frame{
 fn storage(function:&Function)->Result<usize,Error>{
  add(size_of::<Self>(),mul(function.kinds.len(),size_of::<Option<Value>>()+size_of::<Metric>())?)
 }
 fn new(function:Arc<Function>,values:Vec<Value>,return_to:Option<Reg>,pin:Arc<CodeImage>)->Result<Self,Error>{
  if function.parameters.len()!=values.len(){return Err(Error::InvalidValue("parameter count mismatch".into()));}
  let mut bytes=Self::storage(&function)?;
  let mut registers=vec![None;function.kinds.len()];
  let mut metrics=vec![Metric::default();function.kinds.len()];
  for ((reg,value),shape) in function.parameters.iter().zip(values).zip(&function.signature.parameters){
   shape.validate_value(&value).map_err(|e|Error::InvalidValue(e.0))?;
   let cost=metric(&value)?;bytes=add(bytes,cost.bytes-size_of::<Value>())?;
   metrics[reg.0]=cost;registers[reg.0]=Some(value);
  }
  Ok(Self{machine:Machine{code:pin,function,registers,
   cursor:Cursor{block:0,next_op:0,entered:false,predecessor:None},terminal:false,memory:None,calls:None},
   metrics,bytes,return_to})
 }
 fn get(&self,reg:Reg)->Result<Metric,Error>{
  let value=self.metrics.get(reg.0).copied().filter(|m|m.bytes!=0)
   .ok_or_else(||Error::InvalidPlan(format!("SSA register {} unavailable",reg.0)))?;
  Ok(value)
 }
 fn refresh(&mut self,registers:&[Reg])->Result<(),Error>{
  for reg in registers{
   let value=self.machine.registers.get(reg.0).and_then(Option::as_ref)
    .ok_or_else(||Error::InvalidPlan("defined register unavailable".into()))?;
   let cost=metric(value)?;let old=self.metrics[reg.0];
   self.bytes-=old.bytes.saturating_sub(size_of::<Value>());
   self.bytes=add(self.bytes,cost.bytes-size_of::<Value>())?;self.metrics[reg.0]=cost;
  }
  Ok(())
 }
}
struct Runner<'a>{
 program:&'a Program,options:Options,remaining:u64,frames:Vec<Frame>,live_bytes:usize,
 session:Option<&'a SessionProgram>,retained:Vec<Value>,retained_bytes:usize,
 output:Vec<u8>,stats:Stats,
}
impl Runner<'_>{
 fn control(&self)->Result<(),Error>{
  if self.options.cancel.as_ref().is_some_and(|flag|flag.load(Ordering::Acquire)){return Err(Error::Cancelled);}
  if self.options.deadline.is_some_and(|deadline|Instant::now()>=deadline){return Err(Error::DeadlineExceeded);}
  Ok(())
 }
 fn charge(&mut self,work:u64)->Result<(),Error>{
  self.control()?;
  if work>self.remaining{return Err(Error::FuelExceeded);}
  self.remaining-=work;self.stats.fuel_used+=work;Ok(())
 }
 fn memory(&mut self,extra:usize)->Result<(),Error>{
  let total=add(add(add(self.live_bytes,self.retained_bytes)?,self.output.len())?,extra)?;
  if total>self.options.max_memory_bytes{return Err(Error::MemoryExceeded);}
  self.stats.peak_memory_bytes=self.stats.peak_memory_bytes.max(total);Ok(())
 }
 fn preflight(&mut self,inputs:Metric,growth:usize)->Result<(),Error>{
  // Shared Machine operations may clone inputs, validate an output and build
  // a temporary result/hash index. Reserve a deliberately conservative bound.
  self.charge(work_add(inputs.work.checked_mul(4).ok_or(Error::FuelExceeded)?,1)?)?;
  self.memory(add(mul(inputs.bytes,4)?,growth)?)
 }
 fn input(&self,registers:&[Reg])->Result<Metric,Error>{
  let frame=self.frames.last().ok_or_else(||Error::InvalidPlan("missing frame".into()))?;
  let mut total=Metric::default();
  for reg in registers{let cost=frame.get(*reg)?;total.bytes=add(total.bytes,cost.bytes)?;total.work=work_add(total.work,cost.work)?;}
  Ok(total)
 }
 fn refresh(&mut self,registers:&[Reg])->Result<(),Error>{
  let frame=self.frames.last_mut().ok_or_else(||Error::InvalidPlan("missing frame".into()))?;
  let before=frame.bytes;frame.refresh(registers)?;
  self.live_bytes-=before;self.live_bytes=add(self.live_bytes,frame.bytes)?;
  self.memory(0)
 }
 fn push(&mut self,function:Arc<Function>,values:Vec<Value>,return_to:Option<Reg>)->Result<(),Error>{
  if self.frames.len()>=self.options.max_depth{return Err(Error::DepthExceeded);}
  let frame=Frame::new(function,values,return_to,Arc::clone(&self.program.pin))?;
  self.live_bytes=add(self.live_bytes,frame.bytes)?;self.memory(0)?;
  self.frames.push(frame);self.stats.max_depth=self.stats.max_depth.max(self.frames.len());Ok(())
 }
 fn execute(&mut self,entry:&str,parameters:&[Value])->Result<Option<Value>,Error>{
  self.control()?;
  let function=self.program.functions.get(entry).cloned().ok_or_else(||Error::InvalidPlan(format!("unknown entry {entry}")))?;
  if parameters.len()!=function.signature.parameters.len(){return Err(Error::InvalidValue("entry parameter count mismatch".into()));}
  if self.options.max_depth==0{return Err(Error::DepthExceeded);}
  let mut input=Metric::default();
  for (value,shape) in parameters.iter().zip(&function.signature.parameters){
   shape.validate_value(value).map_err(|e|Error::InvalidValue(e.0))?;
   let cost=metric(value)?;input.bytes=add(input.bytes,cost.bytes)?;input.work=work_add(input.work,cost.work)?;
  }
  self.preflight(input,Frame::storage(&function)?)?;
  self.push(function,parameters.to_vec(),None)?;
  loop{
   self.control()?;
   let function=Arc::clone(&self.frames.last().unwrap().machine.function);
   let cursor=self.frames.last().unwrap().machine.cursor;
   let block=function.blocks.get(cursor.block).ok_or_else(||Error::InvalidPlan("unknown block".into()))?;
   if !cursor.entered{
    let mut sources=Vec::new();let mut targets=Vec::new();
    for op in &block.operations{
     let Op::Phi{dest,sources:incoming}=op else{break};
     let previous=cursor.predecessor.ok_or_else(||Error::InvalidPlan("Phi has no predecessor".into()))?;
     let source=incoming.iter().find(|(pred,_)|pred.0==previous)
      .ok_or_else(||Error::InvalidPlan("missing Phi predecessor".into()))?.1;
     sources.push(source);targets.push(*dest);
    }
    self.preflight(self.input(&sources)?,mul(targets.len(),size_of::<Value>())?)?;
    self.stats.steps=self.stats.steps.saturating_add(1);
    self.frames.last_mut().unwrap().machine.enter()?;self.refresh(&targets)?;
   }else if let Some(op)=block.operations.get(cursor.next_op){
    let mut inputs=self.input(&operands(op))?;
    if let Op::Const{value,..}=op{inputs=metric(value)?;}
    let growth=self.growth(op)?;
    self.preflight(inputs,growth)?;
    self.stats.steps=self.stats.steps.saturating_add(1);
    match op{
     Op::Call{dest,name,args}=>self.call(name,args,Some(*dest))?,
     Op::CallUnit{name,args}=>self.call(name,args,None)?,
     _=>{
      self.frames.last_mut().unwrap().machine.operation(op)?;
      self.frames.last_mut().unwrap().machine.cursor.next_op+=1;
      self.refresh(&nested::defined_registers(op))?;
     }
    }
   }else{
    let exit=block.exit.as_ref().ok_or_else(||Error::InvalidPlan("unterminated block".into()))?;
    let mut inputs=match exit{Exit::Return(reg)=>vec![*reg],Exit::Branch{condition,..}=>vec![*condition],_=>Vec::new()};
    let retained=if self.frames.len()==1&&matches!(exit,Exit::Return(_)|Exit::ReturnUnit){
     self.session.map(|session|session.returns.get(&cursor.block)
      .ok_or_else(||Error::InvalidPlan("session return has no binding side table".into())))
      .transpose()?
    }else{None};
    // Include every independently returned snapshot, even if several entries
    // alias the same SSA register or the ordinary result. Reserve before any
    // value clone; a root result is still a normal Return/ReturnUnit.
    if let Some(registers)=retained{inputs.extend_from_slice(registers);}
    self.preflight(self.input(&inputs)?,retained.map_or(Ok(0),|registers|mul(registers.len(),size_of::<Value>()))?)?;
    if let Some(registers)=retained{self.retain(registers)?;}
    self.stats.steps=self.stats.steps.saturating_add(1);
    match exit{
     Exit::Return(reg)=>{
      let value=self.frames.last_mut().unwrap().machine.registers[reg.0].take()
       .ok_or_else(||Error::InvalidPlan("return register unavailable".into()))?;
      if let Some(reply)=self.finish(Some(value))?{self.control()?;return Ok(reply);}
     }
     Exit::ReturnUnit=>if let Some(reply)=self.finish(None)?{self.control()?;return Ok(reply);},
     Exit::Jump(to)=>self.frames.last_mut().unwrap().machine.jump(to.0)?,
     Exit::Branch{condition,yes,no}=>{
      let value=self.frames.last().unwrap().machine.registers[condition.0].as_ref();
      let Some(Value::Bool(test))=value else{return Err(Error::InvalidPlan("non-bool branch".into()));};
      let target=if *test{yes.0}else{no.0};self.frames.last_mut().unwrap().machine.jump(target)?;
     }
     Exit::Trap=>return Err(Error::Runtime(Fault::ExplicitTrap)),
     Exit::ReturnCaptured{..}=>return Err(Error::InvalidPlan("Actor return in ordinary function".into())),
    }
   }
  }
 }
 /// Populate the private candidate vector only after its full copy/validation
 /// cost was included in the root return preflight. Reading instead of taking
 /// makes duplicate captures and reply/capture aliases independent snapshots.
 fn retain(&mut self,registers:&[Reg])->Result<(),Error>{
  let session=self.session.ok_or_else(||Error::InvalidPlan("retention without session".into()))?;
  if !self.retained.is_empty()||registers.len()!=session.bindings.len(){
   return Err(Error::InvalidPlan("invalid session binding count".into()));
  }
  let mut values=Vec::new();
  values.try_reserve_exact(registers.len()).map_err(|_|Error::MemoryExceeded)?;
  let mut bytes=mul(values.capacity(),size_of::<Value>())?;
  for (register,shape) in registers.iter().zip(&session.bindings){
   self.control()?;
   let frame=self.frames.last().ok_or_else(||Error::InvalidPlan("session return without frame".into()))?;
   let source=frame.machine.registers.get(register.0).and_then(Option::as_ref)
    .ok_or_else(||Error::InvalidPlan("session binding register unavailable".into()))?;
   shape.validate_value(source).map_err(|error|Error::InvalidValue(error.0))?;
   let value=source.clone();
   bytes=add(bytes,metric(&value)?.bytes-size_of::<Value>())?;
   values.push(value);
  }
  self.control()?;
  self.memory(bytes)?;
  self.retained=values;self.retained_bytes=bytes;
  Ok(())
 }
 /// Outer Option distinguishes completing the entry from a unit child return.
 fn finish(&mut self,value:Option<Value>)->Result<Option<Option<Value>>,Error>{
  if self.frames.len()==1&&self.session.is_some(){
   let expected=self.frames.last().and_then(|frame|frame.machine.function.signature.result.as_ref());
   match (expected,value.as_ref()){
    (Some(shape),Some(value))=>shape.validate_value(value).map_err(|error|Error::InvalidValue(error.0))?,
    (None,None)=>{},
    _=>return Err(Error::InvalidPlan("session reply kind mismatch".into())),
   }
  }
  let frame=self.frames.pop().ok_or_else(||Error::InvalidPlan("missing return frame".into()))?;
  self.live_bytes-=frame.bytes;
  let return_to=frame.return_to;
  drop(frame);
  if self.frames.is_empty(){return Ok(Some(value));}
  match (return_to,value){
   (Some(dest),Some(value))=>{
    self.frames.last_mut().unwrap().machine.write(dest,value)?;self.refresh(&[dest])?;
   }
   (None,None)=>{},
   _=>return Err(Error::InvalidPlan("call/return value mismatch".into())),
  }
  Ok(None)
 }
 fn call(&mut self,name:&str,args:&[Reg],dest:Option<Reg>)->Result<(),Error>{
  if ucellc_mir::codecs::is_builtin(name){let destination=dest.ok_or_else(||Error::InvalidPlan("missing intrinsic destination".into()))?;self.frames.last_mut().unwrap().machine.value_builtin(name,args,dest)?;self.refresh(&[destination])?;return Ok(());}
  if matches!(name,"print"|"print_i64"|"print_u64"|"print_bool"){
   self.print(name,args)?;self.frames.last_mut().unwrap().machine.cursor.next_op+=1;return Ok(());
  }
  let function=self.program.functions.get(name).cloned().ok_or_else(||Error::InvalidPlan(format!("unknown function {name}")))?;
  if self.frames.len()>=self.options.max_depth{return Err(Error::DepthExceeded);}
  // Ordinary arguments are value snapshots; frontend ownership already decides
  // whether the source expression may be consumed. No host function is invoked.
  let frame=self.frames.last().unwrap();
  let values=args.iter().map(|reg|frame.machine.read(*reg)).collect::<Result<Vec<_>,_>>()?;
  self.frames.last_mut().unwrap().machine.cursor.next_op+=1;
  self.push(function,values,dest)
 }
 fn print(&mut self,name:&str,args:&[Reg])->Result<(),Error>{
  let [reg]=args else{return Err(Error::InvalidPlan("print requires one parameter".into()));};
  let value=self.frames.last().unwrap().machine.registers[reg.0].as_ref()
   .ok_or_else(||Error::InvalidPlan("print parameter unavailable".into()))?;
  let bytes=match (name,value){
   ("print",Value::Text(value))=>value.as_bytes().to_vec(),
   ("print_i64",Value::I64(value))=>value.to_string().into_bytes(),
   ("print_u64",Value::U64(value))=>value.to_string().into_bytes(),
   ("print_bool",Value::Bool(value))=>if *value{b"1".to_vec()}else{b"0".to_vec()},
   _=>return Err(Error::InvalidPlan("print parameter type mismatch".into())),
  };
  let needed=add(self.output.len(),bytes.len())?;
  if needed>self.options.max_output_bytes{return Err(Error::OutputExceeded);}
  self.memory(bytes.len())?;
  self.output.try_reserve_exact(bytes.len()).map_err(|_|Error::MemoryExceeded)?;
  self.output.extend_from_slice(&bytes);Ok(())
 }
 fn growth(&self,op:&Op)->Result<usize,Error>{
  let frame=self.frames.last().unwrap();
  let scalar=|reg:Reg|->Result<usize,Error>{
   match frame.machine.registers.get(reg.0).and_then(Option::as_ref){
    Some(Value::U64(value))=>usize::try_from(*value).map_err(|_|Error::MemoryExceeded),
    Some(Value::I64(value))=>usize::try_from(*value).map_err(|_|Error::InvalidValue("sequence size must be nonnegative".into())),
    _=>Err(Error::InvalidPlan("sequence size requires an integer".into())),
   }
  };
  let bytes=match op{
   Op::VecNew{capacity,..}=>mul(scalar(*capacity)?,size_of::<Value>())?,
   Op::VecReserve{source,additional,..}=>{
    let Some(Value::Vector{elements,capacity})=frame.machine.registers[source.0].as_ref()
     else{return Err(Error::InvalidPlan("reservation requires Vec".into()));};
    let needed=add(elements.len(),scalar(*additional)?)?;
    mul(needed.max(capacity.saturating_mul(2)),size_of::<Value>())?
   }
   Op::Call{name,args,..}if ucellc_mir::codecs::is_builtin(name)=>add(mul(self.input(args)?.bytes,40)?,1024)?,
   Op::Call{name,..}|Op::CallUnit{name,..}=>self.program.functions.get(name)
    .map(|function|Frame::storage(function)).transpose()?.unwrap_or(0),
   _=>mul(nested::defined_registers(op).len()+1,size_of::<Value>()*4)?,
  };
  // Allocation growth and argument/frame storage are part of the preflight,
  // even if the operation will later fail its stricter language-level quota.
  Ok(bytes)
 }
}

pub(super) fn operands(op:&Op)->Vec<Reg>{operand_iter(op).collect()}
/// Allocation-free traversal, including variadic record/call/Phi inputs.
pub(super) fn operand_iter(op:&Op)->impl Iterator<Item=Reg>+'_ {
 let mut index=0usize;
 std::iter::from_fn(move||{
 let reg=match op{
  Op::Const{..}|Op::MapNew{..}|Op::BinaryNew{..}=>None,
  Op::Array{elements,..}|Op::Record{fields:elements,..}=>elements.get(index).copied(),
  Op::Index{source,index:position,..}|Op::VecRemove{source,index:position,..}=>[*source,*position].get(index).copied(),
  Op::WithIndex{source,index:position,value,..}|Op::VecInsert{source,index:position,value,..}=>[*source,*position,*value].get(index).copied(),
  Op::Slice{source,start,end,..}=>[*source,*start,*end].get(index).copied(),
  Op::Len{source,..}|Op::Capacity{source,..}|Op::TextClone{source,..}|Op::Clone{source,..}|
  Op::VecFrom{source,..}|Op::VecClear{source,..}|Op::VecClone{source,..}|Op::VecReverse{source,..}|
  Op::VecPop{source,..}|Op::Field{source,..}|Op::Test{source,..}|Op::Extract{source,..}=>[*source].get(index).copied(),
  Op::TextConcat{left,right,..}|Op::BinaryConcat{left,right,..}|Op::Equal{left,right,..}|
  Op::Binary{left,right,..}=>[*left,*right].get(index).copied(),
  Op::TextSplice{source,start,end,replacement,..}=>[*source,*start,*end,*replacement].get(index).copied(),
  Op::TextTruncate{source,length,..}|Op::VecTruncate{source,length,..}=>[*source,*length].get(index).copied(),
  Op::TextQuery{source,needle,..}=>[*source,*needle].get(index).copied(),
  Op::MapPut{source,key,value,..}=>[*source,*key,*value].get(index).copied(),
  Op::MapGet{source,key,..}|Op::MapRemove{source,key,..}=>[*source,*key].get(index).copied(),
  Op::BinaryPush{source,value,..}|Op::VecPush{source,value,..}|Op::WithField{source,value,..}=>[*source,*value].get(index).copied(),
  Op::VecNew{capacity,..}=>[*capacity].get(index).copied(),
  Op::VecReserve{source,additional,..}=>[*source,*additional].get(index).copied(),
  Op::VecExtend{source,other,..}=>[*source,*other].get(index).copied(),
  Op::VecSwap{source,left,right,..}=>[*source,*left,*right].get(index).copied(),
  Op::Make{payload,..}=>if index==0{*payload}else{None},
  Op::Unary{value,..}=>[*value].get(index).copied(),
  Op::Call{args,..}|Op::CallUnit{args,..}=>args.get(index).copied(),
  Op::Phi{sources,..}=>sources.get(index).map(|(_,reg)|*reg),
 };index+=1;reg
 })
}

#[cfg(test)]
mod session_tests{
 use super::*;
 use ucellc_parser::{Parameter,Type};

 fn plan(source:&str,bindings:&[(&str,&str)])->nested::session::Plan{
  let ast=ucellc_parser::parse(source).unwrap();
  let bindings=bindings.iter().map(|(name,ty)|Parameter{name:(*name).into(),
   ty:Type{name:(*ty).into(),arguments:Vec::new()}}).collect::<Vec<_>>();
  nested::session::lower(&ast,"entry",&bindings).unwrap()
 }

 #[test]
 fn retained_bindings_and_reply_do_not_share_an_aggregate_layout(){
  let names=(0..64).map(|index|format!("value{index}")).collect::<Vec<_>>();
  let body=names.iter().enumerate().map(|(index,name)|format!("let {name}:i64={index};"))
   .collect::<String>();
  let source=format!("fn entry()->i64{{{body}value0+value63}}");
  let bindings=names.iter().map(|name|(name.as_str(),"i64")).collect::<Vec<_>>();
  let program=SessionProgram::new(plan(&source,&bindings)).unwrap();
  let result=program.run(&[],Options::default());
  assert_eq!(result.outcome.error,None);
  assert_eq!(result.outcome.reply,Some(Value::I64(63)));
  assert_eq!(result.bindings,(0..64).map(Value::I64).collect::<Vec<_>>());
 }

 #[test]
 fn duplicate_captures_and_reply_aliases_are_independent_snapshots(){
  let mut plan=plan("fn entry(value:String)->String{let other:String=clone(value);value}",
   &[("value","String"),("other","String")]);
  // A valid MIR side table may intentionally capture the same SSA value
  // twice. It must also remain intact when Return takes that register.
  for site in &mut plan.returns{site.values[1]=site.values[0];}
  let program=SessionProgram::new(plan).unwrap();
  let mut result=program.run(&[Value::Text("saved".into())],Options::default());
  assert_eq!(result.outcome.error,None);
  let Value::Text(first)=&mut result.bindings[0] else{panic!("expected text")};
  first.push_str(" changed");
  assert_eq!(result.bindings[1],Value::Text("saved".into()));
  assert_eq!(result.outcome.reply,Some(Value::Text("saved".into())));
 }

 #[test]
 fn capture_work_and_memory_are_charged_before_publication(){
  let plan=plan("fn entry(value:String)->String{print(value);value}",&[("value","String")]);
  let ordinary=Program::new(plan.functions.clone()).unwrap();
  let parameters=[Value::Text("x".repeat(1024))];
  let baseline=ordinary.run("entry",&parameters,Options::default());
  assert_eq!(baseline.error,None);
  let program=SessionProgram::new(plan).unwrap();
  for options in [Options{fuel:baseline.stats.fuel_used,..Options::default()},
   Options{max_memory_bytes:baseline.stats.peak_memory_bytes,..Options::default()}]{
   let result=program.run(&parameters,options);
   assert!(matches!(result.outcome.error,Some(Error::FuelExceeded|Error::MemoryExceeded)));
   assert_eq!(result.outcome.output,baseline.output);
   assert_eq!(result.outcome.reply,None);
   assert!(result.bindings.is_empty());
  }
 }

 #[test]
 fn cancelled_and_failed_calls_never_return_candidate_bindings(){
  let program=SessionProgram::new(plan("fn entry()->i64{let value:i64=7;print_i64(value);assert(false);value}",
   &[("value","i64")])).unwrap();
  let cancelled=program.run(&[],Options{cancel:Some(Arc::new(AtomicBool::new(true))),..Options::default()});
  assert_eq!(cancelled.outcome.error,Some(Error::Cancelled));
  assert!(cancelled.bindings.is_empty());
  let failed=program.run(&[],Options::default());
  assert_eq!(failed.outcome.error,Some(Error::Runtime(Fault::ExplicitTrap)));
  assert_eq!(failed.outcome.output,b"7");
  assert!(failed.bindings.is_empty());
 }

 #[test]
 fn constructor_rejects_missing_return_side_table(){
  let mut plan=plan("fn entry()->i64{let value:i64=7;value}",&[("value","i64")]);
  plan.returns.clear();
  assert!(matches!(SessionProgram::new(plan),Err(Error::InvalidPlan(_))));
 }
}
