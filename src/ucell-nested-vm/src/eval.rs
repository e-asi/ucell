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
use super::eval_bundles::Bundles;
use super::eval_flow::{Flow,ScalarPhi};
use super::eval_registers::ScalarRegisters;
use super::eval_scalars::{RegisterSlot,ScalarKind};
use ucellc_mir::vector_liveness::{updated_source,Phi,PhiEdge,Transfer,VectorPlan};
pub(super) use nested::operand_iter;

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
  let returns=plan.returns.into_iter().map(|site|(site.block.0,site.values)).collect();
  let program=Program::prepare(plan.functions,Some((&plan.entry,&returns)))?;
  Ok(Self{program,entry:plan.entry,bindings:plan.bindings,returns})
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
   live_bytes:0,retained:Vec::new(),retained_bytes:0,output,stats:Stats::default(),spare:FrameBuffers::default()};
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
 functions:HashMap<String,PreparedFunction>,pin:Arc<CodeImage>,
}
struct PreparedFunction{
 function:Arc<Function>,
 vectors:Option<VectorPlan>,
 bundles:Option<Bundles>,
 flow:Flow,
 registers:ScalarRegisters,
}
impl Program{
 pub fn new(functions:Vec<Function>)->Result<Self,Error>{
  Self::prepare(functions,None)
 }
 fn prepare(functions:Vec<Function>,retained:Option<(&str,&HashMap<usize,Vec<Reg>>)>) -> Result<Self,Error>{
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
  Ok(Self{functions:functions.into_iter().map(|function|{
    let returns=retained.filter(|(entry,_)|*entry==function.name).map(|(_,sites)|sites);
    let vectors=VectorPlan::build(&function,returns);
    let registers=if returns.is_some(){ScalarRegisters::default()}else{ScalarRegisters::build(&function)};
    let bundles=Bundles::build(&function,&registers);
    let flow=Flow::build(&function,bundles.is_some(),vectors.as_ref(),&registers);
    (function.name.clone(),PreparedFunction{function:Arc::new(function),vectors,bundles,flow,registers})
   }).collect(),
   pin:Arc::new(CodeImage::new(0,[0;32],0,()))})
 }
 pub fn run(&self,entry:&str,parameters:&[Value],options:Options)->Outcome{
  let mut runner=Runner{program:self,session:None,remaining:options.fuel,options,frames:Vec::new(),
   live_bytes:0,retained:Vec::new(),retained_bytes:0,output:Vec::new(),stats:Stats::default(),spare:FrameBuffers::default()};
  let result=runner.execute(entry,parameters);
  let (reply,error)=match result{Ok(reply)=>(reply,None),Err(error)=>(None,Some(error))};
  Outcome{reply,output:runner.output,stats:runner.stats,error}
 }
}

#[derive(Clone,Copy,Debug,Default)]
struct Metric{bytes:usize,work:u64}
pub(super) const VECTOR_PHI_SLOT_BYTES:usize=size_of::<Option<(Reg,Value,Metric)>>();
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
  Value::Atom(name)=>{result.bytes=add(result.bytes,name.len())?;result.work=work_add(result.work,name.len() as u64)?;}
  Value::Bytes(bytes)=>{result.bytes=add(result.bytes,bytes.capacity())?;result.work=work_add(result.work,bytes.len() as u64)?;}
  Value::Array(values)|Value::Slice(values)|Value::Record(values)=>children_metric(&mut result,values,values.capacity())?,
  Value::Vector{elements,capacity}=>children_metric(&mut result,elements,(*capacity).max(elements.capacity()))?,
  Value::Map(entries)=>{
   result.bytes=add(result.bytes,entries.storage_bytes())?;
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
  Value::I64(_)|Value::U64(_)|Value::Wide(_)|Value::Char(_)|Value::Float(_)|Value::Bool(_)|Value::None|Value::Variant{payload:None,..}=>{},
 }
 Ok(result)
}
pub(super) fn logical_value_bytes(value:&Value)->Result<usize,Fault>{
 metric(value).map(|metric|metric.bytes).map_err(|error|Fault::InvalidValue(error.to_string()))
}
/// Shapes whose values never own child storage, so every element of a
/// container of this shape contributes exactly one `Value` slot and one unit of work.
fn fixed_scalar(shape:&ValueShape)->bool{
 matches!(shape,ValueShape::I64|ValueShape::U64|ValueShape::Narrow(_)|ValueShape::Wide(_)
  |ValueShape::Float(_)|ValueShape::Bool|ValueShape::Char)
}
/// Same result as `metric` for a value of `shape`, in O(1) for sequences and
/// maps of fixed scalars instead of walking every element.
fn typed_metric(value:&Value,shape:&ValueShape)->Result<Metric,Error>{
 let slot=size_of::<Value>();
 let sequence=|len:usize,slots:usize|->Result<Metric,Error>{
  Ok(Metric{bytes:add(slot,mul(slots,slot)?)?,work:work_add(1,len as u64)?})
 };
 match (shape,value){
  (ValueShape::Vector(element),Value::Vector{elements,capacity}) if fixed_scalar(element)=>
   sequence(elements.len(),(*capacity).max(elements.capacity())),
  (ValueShape::Array(element,_)|ValueShape::Slice(element),Value::Array(values)|Value::Slice(values))
   if fixed_scalar(element)=>sequence(values.len(),values.capacity()),
  (ValueShape::Map(_),Value::Map(entries))
   if shape.map_parts().is_ok_and(|(key,value)|fixed_scalar(key)&&fixed_scalar(value))=>Ok(Metric{
    bytes:add(slot,entries.storage_bytes())?,
    work:work_add(1,(entries.len() as u64).checked_mul(2).ok_or(Error::FuelExceeded)?)?,
   }),
  _=>metric(value),
 }
}
pub(super) fn typed_logical_bytes(value:&Value,shape:&ValueShape)->Result<usize,Fault>{
 typed_metric(value,shape).map(|metric|metric.bytes).map_err(|error|Fault::InvalidValue(error.to_string()))
}
struct Frame<'a>{machine:Machine,prepared:&'a PreparedFunction,slots:Vec<RegisterSlot>,bytes:usize,return_to:Option<Reg>}
#[derive(Default)]
struct FrameBuffers{
 registers:Vec<Option<Value>>,
 slots:Vec<RegisterSlot>,
}
const MAX_SPARE_FRAME_BYTES:usize=64*1024;

impl<'a> Frame<'a>{
 fn storage(function:&Function)->Result<usize,Error>{
  add(size_of::<Self>(),mul(function.kinds.len(),size_of::<Option<Value>>()+size_of::<RegisterSlot>())?)
 }
 fn new(
  prepared:&'a PreparedFunction,values:impl ExactSizeIterator<Item=Result<Value,Error>>,
  return_to:Option<Reg>,pin:Arc<CodeImage>,buffers:FrameBuffers,
 )->Result<Self,Error>{
  let function=&prepared.function;
  if function.parameters.len()!=values.len(){return Err(Error::InvalidValue("parameter count mismatch".into()));}
  let mut frame=Self::with_buffers(prepared,return_to,pin,buffers)?;
  for ((reg,value),shape) in function.parameters.iter().zip(values).zip(&function.signature.parameters){
   frame.store_parameter(*reg,shape,value?)?;
  }
  Ok(frame)
 }
 fn with_buffers(
  prepared:&'a PreparedFunction,return_to:Option<Reg>,pin:Arc<CodeImage>,mut buffers:FrameBuffers,
 )->Result<Self,Error>{
  let function=&prepared.function;
  let bytes=Self::storage(function)?;
  buffers.registers.resize_with(function.kinds.len(),||None);
  buffers.slots.resize(function.kinds.len(),RegisterSlot::default());
  Ok(Self{machine:Machine{code:pin,function:Arc::clone(function),registers:buffers.registers,
   cursor:Cursor{block:0,next_op:0,entered:false,predecessor:None},terminal:false,memory:None,calls:None},
   prepared,slots:buffers.slots,bytes,return_to})
 }
 fn store_parameter(&mut self,reg:Reg,shape:&ValueShape,value:Value)->Result<(),Error>{
  shape.validate_value(&value).map_err(|e|Error::InvalidValue(e.0))?;
  let cost=metric(&value)?;
  self.bytes=add(self.bytes,cost.bytes-size_of::<Value>())?;
  self.store(reg,value,cost)
 }
 fn recycle(&mut self)->FrameBuffers{
  let storage=self.machine.registers.capacity()*size_of::<Option<Value>>()
   + self.slots.capacity()*size_of::<RegisterSlot>();
  if storage>MAX_SPARE_FRAME_BYTES{return FrameBuffers::default();}
  // Drop every owned value before returning the empty buffers. Logical
  // accounting continues to use the active frame's original register count.
  self.machine.registers.clear();
  self.slots.clear();
  FrameBuffers{registers:std::mem::take(&mut self.machine.registers),slots:std::mem::take(&mut self.slots)}
 }
 fn scalar_kind(&self,reg:Reg)->Option<ScalarKind>{
  self.prepared.bundles.as_ref()?;
  ScalarKind::of(&self.prepared.function.kinds[reg.0])
 }
 fn scalar_slot(kind:ScalarKind,value:&Value)->Result<RegisterSlot,Error>{
  kind.bits(value).map(RegisterSlot::scalar)
   .ok_or_else(||Error::InvalidPlan("verified scalar register type mismatch".into()))
 }
 fn store(&mut self,reg:Reg,value:Value,cost:Metric)->Result<(),Error>{
  if let Some(kind)=self.scalar_kind(reg){
   self.slots[self.prepared.registers.get(reg).0]=Self::scalar_slot(kind,&value)?;
   self.machine.registers[reg.0]=None;
  }else{
   self.slots[reg.0]=RegisterSlot{bytes:cost.bytes,word:cost.work};
   self.machine.registers[reg.0]=Some(value);
  }
  Ok(())
 }
 fn read_value(&self,reg:Reg)->Result<Value,Error>{
  if let Some(kind)=self.scalar_kind(reg){
   Ok(kind.value(self.slot(reg)?.word))
  }else{Ok(self.machine.read(reg)?)}
 }
 /// Populate the shared Machine's Value slots only for operands of a generic
 /// operation. The inline slot remains authoritative for every scalar.
 fn materialize(&mut self,registers:impl IntoIterator<Item=Reg>)->Result<(),Error>{
  if self.prepared.bundles.is_some(){
   for reg in registers{
    if let Some(kind)=self.scalar_kind(reg){
     self.machine.registers[reg.0]=Some(kind.value(self.slot(reg)?.word));
    }
   }
  }
  Ok(())
 }
 fn slot(&self,reg:Reg)->Result<&RegisterSlot,Error>{
  let reg=if self.prepared.bundles.is_some(){self.prepared.registers.get(reg)}else{reg};
  self.slots.get(reg.0).filter(|slot|slot.bytes!=0)
   .ok_or_else(||Error::InvalidPlan(format!("SSA register {} unavailable",reg.0)))
 }
 fn get(&self,reg:Reg)->Result<Metric,Error>{
  let slot=self.slot(reg)?;
  Ok(Metric{bytes:slot.bytes,work:if self.scalar_kind(reg).is_some(){1}else{slot.word}})
 }
 fn refresh(&mut self,registers:impl IntoIterator<Item=Reg>)->Result<(),Error>{
  for reg in registers{
   if let Some(kind)=self.scalar_kind(reg){
    let value=self.machine.registers[reg.0].take()
     .ok_or_else(||Error::InvalidPlan("defined scalar register unavailable".into()))?;
    self.slots[self.prepared.registers.get(reg).0]=Self::scalar_slot(kind,&value)?;
    continue;
   }
   let cost=typed_metric(self.machine.read_ref(reg)?,&self.prepared.function.kinds[reg.0])?;
   let old=self.slots[reg.0];
   self.bytes-=old.bytes.saturating_sub(size_of::<Value>());
   self.bytes=add(self.bytes,cost.bytes-size_of::<Value>())?;
   self.slots[reg.0]=RegisterSlot{bytes:cost.bytes,word:cost.work};
  }
  Ok(())
 }
 /// Retire the accounting of a register whose value an operation consumed.
 fn release(&mut self,reg:Reg){
  let slot=std::mem::take(&mut self.slots[reg.0]);
  self.bytes-=slot.bytes.saturating_sub(size_of::<Value>());
 }
 fn take(&mut self,reg:Reg)->Result<(Value,Metric),Error>{
  // The ownership plan moves only owned (non-copy) registers. Scalar slots are copied.
  let value=self.machine.registers[reg.0].take()
   .ok_or_else(||Error::InvalidPlan("moved register unavailable".into()))?;
  let slot=std::mem::take(&mut self.slots[reg.0]);
  let cost=Metric{bytes:slot.bytes,work:slot.word};
  self.bytes-=cost.bytes-size_of::<Value>();
  Ok((value,cost))
 }
 fn put(&mut self,reg:Reg,value:Value,cost:Metric)->Result<(),Error>{
  let old=self.slots[reg.0];
  self.bytes-=old.bytes.saturating_sub(size_of::<Value>());
  self.bytes=add(self.bytes,cost.bytes-size_of::<Value>())?;
  self.store(reg,value,cost)
 }
 fn transfer_phis(&mut self,edge:&PhiEdge)->Result<(),Error>{
  let group=&edge.assignments;
  if edge.requires_staging{
   self.stage_phis(group)?;
  }else{
   // These destinations are disjoint from the incoming registers, so each
   // transfer can commit directly. The plan still accounts for parallel scratch.
   for phi in group.iter().filter(|phi|phi.source!=phi.dest){
    let (source,dest)=(phi.source.0,phi.dest.0);
    if self.scalar_kind(phi.dest).is_some(){
     let source=self.prepared.registers.get(phi.source).0;
     let dest=self.prepared.registers.get(phi.dest).0;
     self.slots[dest]=self.slots[source];
     continue;
    }
    let previous=self.slots[dest].bytes.saturating_sub(size_of::<Value>());
    match phi.transfer{
     Transfer::Move=>{
      if self.machine.registers[source].is_none(){return Err(Error::InvalidPlan("moved register unavailable".into()));}
      self.machine.registers.swap(source,dest);
      self.machine.registers[source]=None;
      self.slots[dest]=std::mem::take(&mut self.slots[source]);
      self.bytes-=previous;
     }
     Transfer::Copy=>{
      let value=match self.machine.read_ref(phi.source)?{
       Value::U64(value)=>Value::U64(*value),
       Value::I64(value)=>Value::I64(*value),
       Value::Bool(value)=>Value::Bool(*value),
       value=>value.clone(),
      };
      self.machine.registers[dest]=Some(value);
      self.slots[dest]=self.slots[source];
      self.bytes=add(self.bytes-previous,self.slots[dest].bytes-size_of::<Value>())?;
     }
    }
   }
  }
  self.machine.cursor.entered=true;
  self.machine.cursor.next_op=group.len();
  Ok(())
 }
 /// Stage overlapping Phi assignments before overwriting any destination.
 fn stage_phis(&mut self,group:&[Phi])->Result<(),Error>{
  let mut stack=[const{None};4];
  let mut heap=Vec::new();
  let staged=if let Some(slots)=stack.get_mut(..group.len()){slots}else{
   heap.try_reserve_exact(group.len()).map_err(|_|Error::MemoryExceeded)?;
   heap.resize_with(group.len(),||None);
   &mut heap
  };
  for (slot,phi) in staged.iter_mut().zip(group){
   if phi.source==phi.dest{continue;}
   let (value,cost)=match phi.transfer{
    Transfer::Move=>self.take(phi.source)?,
    Transfer::Copy=>(self.read_value(phi.source)?,self.get(phi.source)?),
   };
   *slot=Some((phi.dest,value,cost));
  }
  for (dest,value,cost) in staged.iter_mut().filter_map(Option::take){self.put(dest,value,cost)?;}
  Ok(())
 }
}
struct Runner<'a>{
 program:&'a Program,options:Options,remaining:u64,frames:Vec<Frame<'a>>,live_bytes:usize,
 session:Option<&'a SessionProgram>,retained:Vec<Value>,retained_bytes:usize,
 output:Vec<u8>,stats:Stats,spare:FrameBuffers,
}
impl<'a> Runner<'a>{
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
 fn input(&self,registers:impl IntoIterator<Item=Reg>)->Result<Metric,Error>{
  let frame=self.frames.last().ok_or_else(||Error::InvalidPlan("missing frame".into()))?;
  let mut total=Metric::default();
  for reg in registers{let cost=frame.get(reg)?;total.bytes=add(total.bytes,cost.bytes)?;total.work=work_add(total.work,cost.work)?;}
  Ok(total)
 }
 fn refresh(&mut self,registers:impl IntoIterator<Item=Reg>)->Result<(),Error>{
  self.settle(None,registers)
 }
 fn settle(&mut self,consumed:Option<Reg>,registers:impl IntoIterator<Item=Reg>)->Result<(),Error>{
  let frame=self.frames.last_mut().ok_or_else(||Error::InvalidPlan("missing frame".into()))?;
  let before=frame.bytes;
  if let Some(reg)=consumed{frame.release(reg);}
  frame.refresh(registers)?;
  self.live_bytes-=before;self.live_bytes=add(self.live_bytes,frame.bytes)?;
  self.memory(0)
 }
 fn push(&mut self,frame:Frame<'a>)->Result<(),Error>{
  self.live_bytes=add(self.live_bytes,frame.bytes)?;self.memory(0)?;
  self.frames.push(frame);self.stats.max_depth=self.stats.max_depth.max(self.frames.len());Ok(())
 }
 fn execute(&mut self,entry:&str,parameters:&[Value])->Result<Option<Value>,Error>{
  self.control()?;
  let function=self.program.functions.get(entry).ok_or_else(||Error::InvalidPlan(format!("unknown entry {entry}")))?;
  if parameters.len()!=function.function.signature.parameters.len(){return Err(Error::InvalidValue("entry parameter count mismatch".into()));}
  if self.options.max_depth==0{return Err(Error::DepthExceeded);}
  let mut input=Metric::default();
  for (value,shape) in parameters.iter().zip(&function.function.signature.parameters){
   shape.validate_value(value).map_err(|e|Error::InvalidValue(e.0))?;
   let cost=metric(value)?;input.bytes=add(input.bytes,cost.bytes)?;input.work=work_add(input.work,cost.work)?;
  }
  self.preflight(input,Frame::storage(&function.function)?)?;
  let frame=Frame::new(function,parameters.iter().cloned().map(Ok),None,
   Arc::clone(&self.program.pin),FrameBuffers::default())?;
  self.push(frame)?;
  let interruptible=self.options.cancel.is_some()||self.options.deadline.is_some();
  loop{
   if interruptible{self.control()?;}
   let frame=self.frames.last().unwrap();
   let prepared=frame.prepared;
   let mut cursor=frame.machine.cursor;
   if !interruptible&&!cursor.entered{
    if let Some(jumps)=prepared.flow.empty_jumps(cursor.block){
     let base=add(add(self.live_bytes,self.retained_bytes)?,self.output.len())?;
     if self.remaining>=jumps.fuel&&base<=self.options.max_memory_bytes{
      self.charge(jumps.fuel)?;
      self.memory(0)?;
      self.stats.steps=self.stats.steps.saturating_add(jumps.fuel);
      cursor=jumps.cursor;
      self.frames.last_mut().unwrap().machine.cursor=cursor;
     }
    }
   }
   let block=&prepared.function.blocks[cursor.block];
   if !cursor.entered{
    if !matches!(block.operations.first(),Some(Op::Phi{..})){
     self.charge(1)?;
     self.memory(0)?;
     self.stats.steps=self.stats.steps.saturating_add(1);
     self.frames.last_mut().unwrap().machine.cursor.entered=true;
    }else if let Some(phi)=cursor.predecessor.and_then(|from|prepared.flow.scalar_phi(cursor.block,from)){
     self.enter_scalar_phi(phi)?;
    }else if let Some(edge)=prepared.vectors.as_ref().zip(cursor.predecessor)
     .and_then(|(vectors,from)|vectors.phi_edge(cursor.block,from)){
     self.enter_vector_edge(edge)?;
    }else{
     self.enter_phis(&block.operations,cursor.predecessor)?;
    }
    if interruptible{continue;}
    cursor=self.frames.last().unwrap().machine.cursor;
   }
   if self.execute_bundle(cursor.block,cursor.next_op)?{continue;}
   if let Some(op)=block.operations.get(cursor.next_op){
    if let Op::Call{name,args,..}|Op::CallUnit{name,args}=op{
     // Compiler-owned codec stubs provide signatures for lowering, but
     // calls to them still execute the VM intrinsic.
     if let Some(callee)=self.program.functions.get(name).filter(|_|!is_intrinsic(name)){
      self.invoke(callee,args,nested::defined_register_iter(op).next())?;
      continue;
     }
    }
    if let Op::VecPush{dest,source,value}=op{
     if prepared.vectors.as_ref()
      .is_some_and(|plan|plan.moves_push_source(cursor.block,cursor.next_op)){
      self.push_vector(*dest,*source,*value)?;
      self.stats.steps=self.stats.steps.saturating_add(1);
      self.frames.last_mut().unwrap().machine.cursor.next_op+=1;
      continue;
     }
    }
    self.frames.last_mut().unwrap().materialize(operand_iter(op))?;
    let consumed=prepared.vectors.as_ref()
     .filter(|plan|plan.moves_update_source(cursor.block,cursor.next_op))
     .and_then(|_|updated_source(op));
    if let Some(source)=consumed{
     self.preflight_update(op,source)?;
    }else{
     let inputs=self.operation_inputs(op)?;
     let growth=self.growth(op)?;
     self.preflight(inputs,growth)?;
    }
    self.stats.steps=self.stats.steps.saturating_add(1);
    match op{
     Op::Call{dest,name,args}=>self.call(name,args,Some(*dest))?,
     Op::CallUnit{name,args}=>self.call(name,args,None)?,
     _=>{
      let machine=&mut self.frames.last_mut().unwrap().machine;
      machine.operation_moving(op,consumed.is_some())?;
      machine.cursor.next_op+=1;
      self.settle(consumed,nested::defined_register_iter(op))?;
     }
    }
   }else{
    let exit=block.exit.as_ref().ok_or_else(||Error::InvalidPlan("unterminated block".into()))?;
    let exit_input=match exit{Exit::Return(reg)=>Some(*reg),Exit::Branch{condition,..}=>Some(*condition),_=>None};
    let retained=if self.frames.len()==1&&matches!(exit,Exit::Return(_)|Exit::ReturnUnit){
     self.session.map(|session|session.returns.get(&cursor.block)
      .ok_or_else(||Error::InvalidPlan("session return has no binding side table".into())))
      .transpose()?
    }else{None};
    // Include every independently returned snapshot, even if several entries
    // alias the same SSA register or the ordinary result. Reserve before any
    // value clone; a root result is still a normal Return/ReturnUnit.
    let inputs=exit_input.into_iter().chain(retained.into_iter().flatten().copied());
    self.preflight(self.input(inputs)?,retained.map_or(Ok(0),|registers|mul(registers.len(),size_of::<Value>()))?)?;
    if let Some(registers)=retained{self.retain(registers)?;}
    self.stats.steps=self.stats.steps.saturating_add(1);
    match exit{
     Exit::Return(reg)=>{
      let frame=self.frames.last_mut().unwrap();
      let value=if frame.scalar_kind(*reg).is_some(){frame.read_value(*reg)?}else{
       frame.machine.registers[reg.0].take().ok_or_else(||Error::InvalidPlan("return register unavailable".into()))?
      };
      if let Some(reply)=self.finish(Some(value))?{self.control()?;return Ok(reply);}
     }
     Exit::ReturnUnit=>if let Some(reply)=self.finish(None)?{self.control()?;return Ok(reply);},
     Exit::Jump(to)=>self.frames.last_mut().unwrap().machine.jump(to.0)?,
     Exit::Branch{condition,yes,no}=>{
      let Value::Bool(test)=self.frames.last().unwrap().read_value(*condition)? else{
       return Err(Error::InvalidPlan("non-bool branch".into()));
      };
      let target=if test{yes.0}else{no.0};self.frames.last_mut().unwrap().machine.jump(target)?;
     }
     Exit::Trap=>return Err(Error::Runtime(Fault::ExplicitTrap)),
     Exit::ReturnCaptured{..}=>return Err(Error::InvalidPlan("Actor return in ordinary function".into())),
    }
   }
  }
 }
 fn enter_scalar_phi(&mut self,phi:&ScalarPhi)->Result<(),Error>{
  self.charge(phi.fuel)?;
  self.memory(phi.scratch)?;
  self.stats.steps=self.stats.steps.saturating_add(1);
  let frame=self.frames.last_mut().unwrap();
  phi.apply(&mut frame.slots);
  frame.machine.cursor.entered=true;
  frame.machine.cursor.next_op=phi.count;
  Ok(())
 }
 fn enter_phis(&mut self,operations:&[Op],predecessor:Option<usize>)->Result<(),Error>{
  let previous=predecessor.ok_or_else(||Error::InvalidPlan("Phi has no predecessor".into()))?;
  let mut sources=Vec::new();let mut targets=Vec::new();
  for op in operations{
   let Op::Phi{dest,sources:incoming}=op else{break};
   let source=incoming.iter().find(|(pred,_)|pred.0==previous)
    .ok_or_else(||Error::InvalidPlan("missing Phi predecessor".into()))?.1;
   sources.push(source);targets.push(*dest);
  }
  self.preflight(self.input(sources.iter().copied())?,mul(targets.len(),size_of::<Value>())?)?;
  self.stats.steps=self.stats.steps.saturating_add(1);
  let frame=self.frames.last_mut().unwrap();
  frame.materialize(sources)?;
  frame.machine.enter()?;
  self.refresh(targets)
 }
 fn execute_bundle(&mut self,block:usize,operation:usize)->Result<bool,Error>{
  // Keep individual instruction boundaries for interruptible runs.
  if self.options.cancel.is_some()||self.options.deadline.is_some(){return Ok(false);}
  let frame=self.frames.last_mut().unwrap();
  let Some(plan)=frame.prepared.bundles.as_ref()else{return Ok(false);};
  let Some(mut bundle)=plan.get(block,operation)else{return Ok(false);};
  let base=add(add(self.live_bytes,self.retained_bytes)?,self.output.len())?;
  let Some(room)=self.options.max_memory_bytes.checked_sub(base)else{return Ok(false);};
  if self.remaining<bundle.fuel||bundle.scratch>room{
   return Ok(false);
  }
  // Scalar-only edges leave heap ownership and the live-memory base
  // unchanged. Execute a bounded span and publish the exact accounting
  // once. If the next entry or bundle cannot fit, leave it for the
  // ordinary runner so that any limit failure occurs at the same step.
  let mut remaining=self.remaining;
  let mut steps=0;
  let mut scratch=0;
  let mut followed=0;
  let result=loop{
   let completed=bundle.execute(&mut frame.machine,&mut frame.slots);
   remaining-=completed.fuel;
   steps+=completed.steps;
   scratch=scratch.max(completed.scratch);
   if completed.result.is_err(){break completed.result;}
   let cursor=frame.machine.cursor;
   if cursor.entered||followed==31{break Ok(());}
   let target=&frame.prepared.function.blocks[cursor.block];
   let phi=if matches!(target.operations.first(),Some(Op::Phi{..})){
    let Some(phi)=cursor.predecessor.and_then(|from|frame.prepared.flow.scalar_phi(cursor.block,from))
     else{break Ok(());};
    Some(phi)
   }else{None};
   let (op,entry_fuel,entry_scratch)=phi.map_or((0,1,0),|phi|(phi.count,phi.fuel,phi.scratch));
   let Some(next)=plan.get(cursor.block,op)else{break Ok(());};
   if remaining<entry_fuel+next.fuel||entry_scratch.max(next.scratch)>room{break Ok(());}
   if let Some(phi)=phi{phi.apply(&mut frame.slots);}
   frame.machine.cursor.entered=true;
   frame.machine.cursor.next_op=op;
   remaining-=entry_fuel;
   steps+=1;
   scratch=scratch.max(entry_scratch);
   bundle=next;
   followed+=1;
  };
  self.stats.fuel_used+=self.remaining-remaining;
  self.remaining=remaining;
  self.stats.steps=self.stats.steps.saturating_add(steps);
  self.stats.peak_memory_bytes=self.stats.peak_memory_bytes.max(base+scratch);
  result?;
  Ok(true)
 }
 fn enter_vector_edge(&mut self,edge:&PhiEdge)->Result<(),Error>{
  let group=&edge.assignments;
  let frame=self.frames.last().unwrap();
  let mut inputs=Metric::default();
  for phi in group.iter().filter(|phi|phi.source!=phi.dest){
   match phi.transfer{
    Transfer::Move=>inputs.work=work_add(inputs.work,1)?,
    Transfer::Copy=>{
     let cost=frame.get(phi.source)?;
     inputs.bytes=add(inputs.bytes,cost.bytes)?;
     inputs.work=work_add(inputs.work,cost.work)?;
    }
   }
  }
  self.preflight(inputs,mul(group.len(),VECTOR_PHI_SLOT_BYTES)?)?;
  self.stats.steps=self.stats.steps.saturating_add(1);
  let frame=self.frames.last_mut().unwrap();
  let before=frame.bytes;
  frame.transfer_phis(edge)?;
  self.live_bytes=add(self.live_bytes-before,frame.bytes)?;
  self.memory(0)
 }
 fn operation_inputs(&self,op:&Op)->Result<Metric,Error>{
  let machine=&self.frames.last().unwrap().machine;
  match op{
   Op::Const{value,..}=>metric(value),
   Op::MapGet{source,key,..}=>{
    let Value::Map(entries)=machine.read_ref(*source)? else{
     return Err(Error::InvalidPlan("lookup requires Map".into()));
    };
    let (value,probes)=entries.lookup_work(machine.read_ref(*key)?);
    let key=self.input([*key])?;
    let value=value.map(metric).transpose()?.unwrap_or_default();
    Ok(Metric{bytes:add(key.bytes,value.bytes)?,work:work_add(value.work,
     key.work.checked_mul(probes.max(1) as u64).ok_or(Error::FuelExceeded)?)?})
   }
   Op::Index{source,index,..} if matches!(machine.read_ref(*source)?,Value::Map(_))=>{
    let Value::Map(entries)=machine.read_ref(*source)? else{unreachable!("checked Map")};
    let index=machine.sequence_index(*index)?;
    let (key,value)=entries.at(index)
     .ok_or_else(||Error::InvalidValue("map generator index out of bounds".into()))?;
    let key=metric(key)?;let value=metric(value)?;
    Ok(Metric{bytes:add(key.bytes,value.bytes)?,work:work_add(work_add(key.work,value.work)?,entries.ordinal_work() as u64)?})
   }
   Op::Index{source,index,..} if matches!(machine.read_ref(*source)?,Value::Vector{..})=>{
    let Value::Vector{elements,..}=machine.read_ref(*source)? else{unreachable!("checked Vec")};
    let index=machine.sequence_index(*index)?;
    let selected=elements.get(index)
     .ok_or_else(||Error::InvalidValue("sequence index out of bounds".into()))?;
    let cost=metric(selected)?;
    Ok(Metric{bytes:add(cost.bytes,size_of::<Value>())?,work:work_add(cost.work,1)?})
   }
   Op::Len{source,..}|Op::Capacity{source,..}
    if matches!(machine.read_ref(*source)?,Value::Vector{..}|Value::Map(_))=>
     Ok(Metric{bytes:size_of::<Value>(),work:1}),
   _=>self.input(operand_iter(op)),
  }
 }
 /// An update that consumes its source neither copies nor revalidates it.
 /// Other operands are still copied; linear scans and shifts are charged per
 /// element, and an append that may reallocate reserves the source's storage.
 fn preflight_update(&mut self,op:&Op,source:Reg)->Result<(),Error>{
  let inputs=self.input(operand_iter(op).filter(|reg|*reg!=source))?;
  let frame=self.frames.last().unwrap();
  let held=frame.get(source)?;
  if let Op::MapPut{key,..}|Op::MapRemove{key,..}=op{
   let Value::Map(entries)=frame.machine.read_ref(source)? else{
    return Err(Error::InvalidPlan("update requires Map".into()));
   };
   let work=entries.update_work(frame.machine.read_ref(*key)?,matches!(op,Op::MapPut{..}));
   let storage=if work.allocates{add(mul(entries.storage_bytes(),3)?,2048)?}else{0};
   let removed=if matches!(op,Op::MapRemove{..}){
    work.value.map(metric).transpose()?.unwrap_or_default().bytes
   }else{0};
   let probe_work=(work.probes as u64).checked_mul(frame.get(*key)?.work).ok_or(Error::FuelExceeded)?;
   let work=work_add(probe_work,if work.rebuild{held.work}else{0})?;
   self.preflight(inputs,add(self.growth(op)?,add(storage,removed)?)?)?;
   return self.charge(work);
  }
  let len=match frame.machine.read_ref(source)?{
   Value::Vector{elements,..}|Value::Array(elements)|Value::Slice(elements)=>elements.len(),
   Value::Bytes(bytes)=>bytes.len(),
   Value::Text(text)=>text.len(),
   _=>0,
  };
  let (scanned,grows)=match op{
   Op::VecInsert{..}=>(len,true),
   Op::VecRemove{..}|Op::VecReverse{..}=>(len,false),
   Op::VecPush{..}|Op::VecReserve{..}|Op::VecExtend{..}|Op::BinaryPush{..}|Op::BinaryConcat{..}|Op::TextConcat{..}=>(0,true),
   _=>(0,false),
  };
  let growth=add(self.growth(op)?,if grows{held.bytes}else{0})?;
  self.preflight(inputs,growth)?;
  self.charge(scanned as u64)
 }
 fn push_vector(&mut self,dest:Reg,source:Reg,value:Reg)->Result<(),Error>{
  let frame=self.frames.last().unwrap();
  let Value::Vector{elements,capacity}=frame.machine.read_ref(source)? else{
   return Err(Error::InvalidPlan("append requires Vec".into()));
  };
  let old_cost=frame.get(source)?;
  let element_cost=frame.get(value)?;
  let len=elements.len();
  let needed=add(len,1)?;
  let logical=frame.machine.grown_capacity(source,*capacity,needed)?;
  let allocate=elements.capacity()<needed;
  let physical=if allocate{elements.capacity().saturating_mul(2).max(4).max(needed).min(logical)}
   else{elements.capacity()};
  let growth=if allocate{mul(physical,size_of::<Value>())?}else{0};
  let old_slots=mul((*capacity).max(elements.capacity()),size_of::<Value>())?;
  let work=work_add(element_cost.work,if allocate{len as u64}else{0})?;
  self.preflight(Metric{bytes:element_cost.bytes,work},growth)?;

  let frame=self.frames.last_mut().unwrap();
  let before=frame.bytes;
  let element=frame.read_value(value)?;
  let (Value::Vector{mut elements,..},_)=frame.take(source)? else{unreachable!("checked Vec")};
  if allocate{
   elements.try_reserve_exact(physical-len).map_err(|_|Error::MemoryExceeded)?;
  }
  elements.push(element);
  let slots=mul(logical.max(elements.capacity()),size_of::<Value>())?;
  let bytes=add(add(old_cost.bytes-old_slots,slots)?,element_cost.bytes-size_of::<Value>())?;
  let cost=Metric{bytes,work:work_add(old_cost.work,element_cost.work)?};
  // Existing elements and the appended value are already typed and validated.
  frame.put(dest,Value::Vector{elements,capacity:logical},cost)?;
  self.live_bytes=add(self.live_bytes-before,frame.bytes)?;
  self.memory(0)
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
   let value=frame.read_value(*register)?;
   shape.validate_value(&value).map_err(|error|Error::InvalidValue(error.0))?;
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
  let mut frame=self.frames.pop().ok_or_else(||Error::InvalidPlan("missing return frame".into()))?;
  self.live_bytes-=frame.bytes;
  let return_to=frame.return_to;
  if self.frames.is_empty(){return Ok(Some(value));}
  self.spare=frame.recycle();
  drop(frame);
  match (return_to,value){
   (Some(dest),Some(value))=>{
    self.frames.last_mut().unwrap().machine.write(dest,value)?;self.refresh([dest])?;
   }
   (None,None)=>{},
   _=>return Err(Error::InvalidPlan("call/return value mismatch".into())),
  }
  Ok(None)
 }
 fn call(&mut self,name:&str,args:&[Reg],dest:Option<Reg>)->Result<(),Error>{
  if ucellc_mir::codecs::is_builtin(name){let destination=dest.ok_or_else(||Error::InvalidPlan("missing intrinsic destination".into()))?;self.frames.last_mut().unwrap().machine.value_builtin(name,args,dest)?;self.refresh([destination])?;return Ok(());}
  if matches!(name,"print"|"print_i64"|"print_u64"|"print_bool"){
   self.print(name,args)?;self.frames.last_mut().unwrap().machine.cursor.next_op+=1;return Ok(());
  }
  Err(Error::InvalidPlan(format!("unknown intrinsic {name}")))
 }
 fn invoke(&mut self,function:&'a PreparedFunction,args:&[Reg],dest:Option<Reg>)->Result<(),Error>{
  self.preflight(self.input(args.iter().copied())?,Frame::storage(&function.function)?)?;
  self.stats.steps=self.stats.steps.saturating_add(1);
  if self.frames.len()>=self.options.max_depth{return Err(Error::DepthExceeded);}
  let caller=self.frames.last().unwrap();
  let mut frame=Frame::with_buffers(function,dest,Arc::clone(&self.program.pin),std::mem::take(&mut self.spare))?;
  for ((source,target),shape) in args.iter().zip(&function.function.parameters).zip(&function.function.signature.parameters){
   // The verifier already matched the callee signature. Copy inline words
   // directly and keep the existing snapshots for non-scalar arguments.
   if caller.scalar_kind(*source).is_some()&&frame.scalar_kind(*target).is_some(){
    frame.slots[function.registers.get(*target).0] = *caller.slot(*source)?;
   }else{
    frame.store_parameter(*target,shape,caller.read_value(*source)?)?;
   }
  }
  self.frames.last_mut().unwrap().machine.cursor.next_op+=1;
  self.push(frame)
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
   Op::Call{name,args,..}if ucellc_mir::codecs::is_builtin(name)=>add(mul(self.input(args.iter().copied())?.bytes,40)?,1024)?,
   _=>mul(nested::defined_register_iter(op).count()+1,size_of::<Value>()*4)?,
  };
  // Allocation growth and argument/frame storage are part of the preflight,
  // even if the operation will later fail its stricter language-level quota.
  Ok(bytes)
 }
}

fn is_intrinsic(name:&str)->bool{
 ucellc_mir::codecs::is_builtin(name)||matches!(name,"print"|"print_i64"|"print_u64"|"print_bool")
}

#[cfg(test)]
mod vector_tests{
 use super::*;

 fn compile(source:&str)->Program{
  let ast=ucellc_parser::parse(source).unwrap();
  Program::new(nested::lower(&ast).unwrap()).unwrap()
 }

 fn sequence(count:usize)->Value{
  Value::Vector{elements:(0..count as u64).map(Value::U64).collect(),capacity:count}
 }

 #[test]
 fn comprehension_and_for_scale_in_default_fuel(){
  let program=compile(r#"
   fn comprehension(input: Vec<u64>) -> Vec<u64> {
    return [x * 3 + 1 || x <- input, x % 2 == 0];
   }
   fn manual(input: Vec<u64>) -> Vec<u64> {
    out: Vec<u64> = vec_new();
    for x in input begin
     if x % 2 == 0 -> begin vec_push(out, x * 3 + 1); end end
    end
    return out;
   }
  "#);
  for name in ["comprehension","manual"]{
   let mut fuel=0;
   for count in [1024,8192]{
    let result=program.run(name,&[sequence(count)],Options::default());
    assert_eq!(result.error,None,"{name} at {count}");
    let Some(Value::Vector{elements,capacity})=result.reply else{panic!("expected Vec")};
    assert_eq!(capacity,count/2);
    assert_eq!(elements,(0..count as u64).step_by(2).map(|x|Value::U64(x*3+1)).collect::<Vec<_>>());
    if fuel!=0{assert!(result.stats.fuel_used<=fuel*9,"{:?}",result.stats);}
    fuel=result.stats.fuel_used;
   }
  }
 }

 #[test]
 fn retained_vector_versions_and_parallel_loop_swaps_remain_independent(){
  let program=compile(r#"
   fn versions(input: Vec<u64>) -> u64 {
    original = input;
    vec_push(input, 9);
    return len(original) * 100 + len(input) * 10 + input[2];
   }
   fn swap() -> u64 {
    a: Vec<u64> = vec_new();
    b: Vec<u64> = vec_new();
    vec_push(a, 1);
    vec_push(b, 2);
    for x in [1, 2, 3] begin
     previous = a;
     a = b;
     b = previous;
    end
    return a[0] * 10 + b[0];
   }
  "#);
  assert_eq!(program.run("versions",&[sequence(2)],Options::default()).reply,Some(Value::U64(239)));
  assert_eq!(program.run("swap",&[],Options::default()).reply,Some(Value::U64(21)));
 }

 #[test]
 fn disjoint_phi_transfers_match_parallel_staging(){
  let program=compile(r#"
   fn slots(incoming: Vec<u64>, old: Vec<u64>, keep: Vec<u64>, n: u64, counter: u64) -> u64 {
    return n + len(incoming) + len(old) + len(keep) + counter;
   }
  "#);
  let prepared=&program.functions["slots"];
  let [incoming,old,keep,n,counter]=prepared.function.parameters.as_slice() else{panic!("expected five registers")};
  let args=vec![sequence(5),sequence(16),sequence(3),Value::U64(71),Value::U64(29)];
  let mut staged=Frame::new(prepared,args.iter().cloned().map(Ok),None,Arc::clone(&program.pin),FrameBuffers::default()).unwrap();
  let mut direct=Frame::new(prepared,args.into_iter().map(Ok),None,Arc::clone(&program.pin),FrameBuffers::default()).unwrap();
  let mut edge=PhiEdge{requires_staging:true,assignments:vec![
   Phi{dest:*old,source:*incoming,transfer:Transfer::Move},
   Phi{dest:*keep,source:*keep,transfer:Transfer::Copy},
   Phi{dest:*counter,source:*n,transfer:Transfer::Copy},
  ]};
  staged.transfer_phis(&edge).unwrap();
  edge.requires_staging=false;
  direct.transfer_phis(&edge).unwrap();
  assert_eq!(direct.machine.registers,staged.machine.registers);
  assert_eq!(direct.bytes,staged.bytes);
  assert_eq!(direct.machine.cursor.next_op,staged.machine.cursor.next_op);
  assert_eq!(direct.slots,staged.slots);
 }

 #[test]
 fn vector_growth_accounts_for_owned_elements_and_keeps_reported_capacity(){
  let program=compile(r#"
   fn capacity(item: String) -> u64 {
    out: Vec<String> = vec_with_capacity(16);
    for ignored in [1, 2, 3] begin
     vec_push(out, clone(item));
    end
    return vec_capacity(out);
   }
   fn grow(input: Vec<u64>, item: String) -> Vec<String> {
    return [clone(item) || ignored <- input];
   }
  "#);
  let item=Value::Text("x".repeat(200));
  assert_eq!(program.run("capacity",std::slice::from_ref(&item),Options::default()).reply,Some(Value::U64(16)));
  let limited=program.run("grow",&[sequence(512),item],
   Options{max_memory_bytes:96*1024,..Default::default()});
  assert_eq!(limited.error,Some(Error::MemoryExceeded));
 }

 #[test]
 fn bundled_loops_match_individual_execution_and_limits(){
  let mut program=compile(r#"
   fn fold(input: Vec<u64>) -> u64 {
    sum: u64 = 0;
    for x in input begin
     if x % 2 == 0 -> begin sum += x * 3 + 1; end end
    end
    return sum;
   }
   fn index(input: Vec<u64>, i: u64) -> u64 {
    return input[i] + 1;
   }
  "#);
  let values=[sequence(32)];
  let overflow=[Value::Vector{elements:vec![Value::U64(u64::MAX-1)],capacity:1}];
  let invalid_index=[sequence(1),Value::U64(2)];
  let success=program.run("fold",&values,Options::default());
  assert_eq!(success.reply,Some(Value::U64(736)));
  let cases=[
   ("fold",values.as_slice(),Options::default()),
   ("fold",values.as_slice(),Options{fuel:success.stats.fuel_used-20,..Options::default()}),
   ("fold",values.as_slice(),Options{max_memory_bytes:success.stats.peak_memory_bytes-1,..Options::default()}),
   ("fold",overflow.as_slice(),Options::default()),
   ("index",invalid_index.as_slice(),Options::default()),
  ];
  let bundled=cases.iter().map(|(name,args,options)|program.run(name,args,options.clone())).collect::<Vec<_>>();
  assert_eq!(bundled[1].error,Some(Error::FuelExceeded));
  assert_eq!(bundled[2].error,Some(Error::MemoryExceeded));
  assert!(matches!(bundled[3].error,Some(Error::Runtime(_))));
  assert!(matches!(bundled[4].error,Some(Error::InvalidValue(_))));
  for function in program.functions.values_mut(){
   assert!(function.bundles.take().is_some());
   function.flow=Flow::default();
  }
  for ((name,args,options),expected) in cases.into_iter().zip(bundled){
   assert_eq!(program.run(name,args,options),expected,"{name}");
  }
 }

 #[test]
 fn indexed_scalar_loop_keeps_mixed_phi_costs_and_bounds_failures(){
  let mut program=compile(r#"
   fn find(values: Vec<u64>, start: u64, x: u64) -> u64 {
    pos = start;
    while pos > 0 andalso values[pos - 1] > x { pos -= 1; }
    return pos;
   }
  "#);
  let function=&program.functions["find"];
  assert!(function.vectors.is_some());
  assert!(function.function.blocks.iter().flat_map(|block|&block.operations).any(|op|
   matches!(op,Op::Phi{dest,sources} if sources.iter().any(|(_,src)|src!=dest&&
    function.registers.get(*src)==function.registers.get(*dest)))));
  assert!(function.function.blocks.iter().enumerate().any(|(from,block)|
   matches!(block.exit,Some(Exit::Jump(to)) if function.flow.scalar_phi(to.0,from).is_some())));
  let success_args=[sequence(6),Value::U64(6),Value::U64(2)];
  let bad_args=[sequence(6),Value::U64(7),Value::U64(2)];
  let success=program.run("find",&success_args,Options::default());
  assert_eq!(success.reply,Some(Value::U64(3)));
  let mut limits=(0..=success.stats.fuel_used).step_by(7).map(|fuel|Options{fuel,..Options::default()}).collect::<Vec<_>>();
  limits.push(Options{max_memory_bytes:success.stats.peak_memory_bytes-1,..Options::default()});
  limits.push(Options::default());
  let measured=limits.iter().map(|options|program.run("find",&success_args,options.clone())).collect::<Vec<_>>();
  let bad=program.run("find",&bad_args,Options::default());
  assert!(matches!(bad.error,Some(Error::InvalidValue(_))));
  let function=program.functions.get_mut("find").unwrap();
  function.bundles=None;
  function.flow=Flow::default();
  for (options,expected) in limits.into_iter().zip(measured){
   assert_eq!(program.run("find",&success_args,options),expected);
  }
  assert_eq!(program.run("find",&bad_args,Options::default()),bad);
 }

 #[test]
 fn typed_scalar_registers_match_generic_operations_and_fault_prefixes(){
  let mut program=compile(r#"
   fn shift(n: i64, choose: bool) -> i64 {
    return if choose -> n + 1; _ -> n - 1 end;
   }
   fn mixed(values: Vec<i64>, flags: Vec<bool>, index: u64) -> i64 {
    n = values[index];
    offset: i64 = -n * 2;
    choose = flags[0] != not flags[1];
    out: Vec<i64> = vec_new();
    vec_push(out, offset);
    result = shift(out[0], choose);
    print_i64(result);
    return result;
   }
   fn signed_div(a: i64, b: i64) -> i64 { return a / b + 1; }
   fn signed_rem(a: i64, b: i64) -> i64 { return a % b + 1; }
   fn signed_neg(a: i64) -> i64 { return -a + 1; }
   fn unsigned_add(a: u64) -> u64 { return a + 1; }
   fn unsigned_sub(a: u64, b: u64) -> u64 { return a - b + 1; }
   fn signed_index(values: Vec<i64>, index: i64) -> i64 { return values[index] + 1; }
  "#);
  let values=Value::Vector{elements:vec![Value::I64(4),Value::I64(-8)],capacity:2};
  let flags=Value::Vector{elements:vec![Value::Bool(false),Value::Bool(true)],capacity:2};
  let cases=[
   ("mixed",vec![values.clone(),flags,Value::U64(1)]),
   ("signed_div",vec![Value::I64(i64::MIN),Value::I64(-1)]),
   ("signed_div",vec![Value::I64(1),Value::I64(0)]),
   ("signed_rem",vec![Value::I64(i64::MIN),Value::I64(-1)]),
   ("signed_neg",vec![Value::I64(i64::MIN)]),
   ("unsigned_add",vec![Value::U64(u64::MAX)]),
   ("unsigned_sub",vec![Value::U64(0),Value::U64(1)]),
   ("signed_index",vec![values,Value::I64(-1)]),
  ];
  let mut checked=Vec::new();
  for (index,(name,args)) in cases.into_iter().enumerate(){
   assert!(program.functions[name].bundles.is_some(),"{name}");
   let result=program.run(name,&args,Options::default());
   match index{
    0=>{
     assert_eq!(result.error,None);
     assert_eq!(result.reply,Some(Value::I64(15)));
     assert_eq!(result.output,b"15");
    }
    7=>assert_eq!(result.error,Some(Error::InvalidValue("sequence index must be nonnegative".into()))),
    _=>assert_eq!(result.error,Some(Error::Runtime(Fault::Arithmetic))),
   }
   let fuel=result.stats.fuel_used;
   for allowance in [fuel.saturating_sub(1),fuel,fuel+1]{
    let options=Options{fuel:allowance,..Options::default()};
    checked.push((name,args.clone(),options.clone(),program.run(name,&args,options)));
   }
  }
  for function in program.functions.values_mut(){function.bundles=None;function.flow=Flow::default();}
  for (name,args,options,expected) in checked{
   assert_eq!(program.run(name,&args,options),expected,"{name}");
  }
 }

 #[test]
 fn scalar_flow_and_float_bundles_preserve_parallel_values_and_budget_boundaries(){
  use ucellc_mir::sum_layout::FloatValue;
  let mut program=compile(r#"
   fn swap(a: f64, b: f64, rounds: u64) -> f64 {
    x = a;
    y = b;
    i: u64 = 0;
    while i < rounds {
     old = x;
     x = y;
     y = old;
     i += 1;
    }
    return x * 10.0 + y;
   }
   fn branch(a: f64, b: f64, n: u64) -> bool {
    i: u64 = 0;
    hits: u64 = 0;
    while i < n {
     if i % 2 == 0 -> begin hits += 1; end end
     i += 1;
    }
    return hits == (n + 1) / 2 andalso a == b;
   }
   fn classify(a: f32, b: f32) -> bool {
    x = -(a / b);
    return x != x;
   }
   fn negate(a: f64) -> f64 { return a * 1.0 * -1.0; }
  "#);
  let f64_value=|n:f64|Value::Float(FloatValue::F64(n.to_bits()));
  let f32_value=|n:f32|Value::Float(FloatValue::F32(n.to_bits()));
  let swap=&program.functions["swap"];
  assert!(swap.function.blocks.iter().enumerate().any(|(from,block)|
   matches!(block.exit,Some(Exit::Jump(to)) if swap.flow.scalar_phi(to.0,from).is_some())));
  let branch=&program.functions["branch"];
  assert!((0..branch.function.blocks.len()).any(|block|branch.flow.empty_jumps(block).is_some()));
  let cases=[
   ("swap",vec![f64_value(1.25),f64_value(3.5),Value::U64(3)],f64_value(36.25)),
   ("branch",vec![f64_value(-0.0),f64_value(0.0),Value::U64(7)],Value::Bool(true)),
   ("branch",vec![f64_value(f64::NAN),f64_value(f64::NAN),Value::U64(1)],Value::Bool(false)),
   ("classify",vec![f32_value(0.0),f32_value(0.0)],Value::Bool(true)),
   ("negate",vec![f64_value(0.0)],f64_value(-0.0)),
  ];
  let mut checked=Vec::new();
  for (name,args,reply) in cases{
   let result=program.run(name,&args,Options::default());
   assert_eq!(result.error,None,"{name}");
   assert_eq!(result.reply,Some(reply),"{name}");
   for fuel in 0..=result.stats.fuel_used{
    let options=Options{fuel,..Options::default()};
    checked.push((name,args.clone(),options.clone(),program.run(name,&args,options)));
   }
   let options=Options{max_memory_bytes:result.stats.peak_memory_bytes-1,..Options::default()};
   checked.push((name,args.clone(),options.clone(),program.run(name,&args,options)));
   let options=Options{cancel:Some(Arc::new(AtomicBool::new(false))),..Options::default()};
   checked.push((name,args.clone(),options.clone(),program.run(name,&args,options)));
  }
  for function in program.functions.values_mut(){function.bundles=None;function.flow=Flow::default();}
  for (name,args,options,expected) in checked{
   let fuel=options.fuel;
   assert_eq!(program.run(name,&args,options),expected,"{name}, fuel={fuel}");
  }
 }
}

#[cfg(test)]
mod session_tests{
 use super::*;
 use ucellc_parser::Parameter;

 fn plan(source:&str,bindings:&[(&str,&str)])->nested::session::Plan{
  let ast=ucellc_parser::parse(source).unwrap();
  let bindings=bindings.iter().map(|(name,ty)|Parameter{
   name:(*name).into(),ty:ucellc_parser::parse_type(ty).unwrap()
  }).collect::<Vec<_>>();
  nested::session::lower(&ast,"entry",&bindings).unwrap()
 }

 #[test]
 fn retained_bindings_and_reply_do_not_share_an_aggregate_layout(){
  let names=(0..64).map(|index|format!("value{index}")).collect::<Vec<_>>();
  let body=names.iter().enumerate().map(|(index,name)|format!("{name}:i64={index};"))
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
  let mut plan=plan("fn entry(value:String)->String{other:String=clone(value);value}",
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
 fn a_retained_old_vector_version_survives_append_in_a_session(){
  let mut plan=plan("fn entry(items:Vec<u64>)->Vec<u64>{vec_push(items,42);items}",&[("items","Vec<u64>")]);
  plan.returns[0].values[0]=plan.functions[0].parameters[0];
  let program=SessionProgram::new(plan).unwrap();
  let original=Value::Vector{elements:vec![Value::U64(1)],capacity:1};
  let result=program.run(std::slice::from_ref(&original),Options::default());
  assert_eq!(result.outcome.error,None);
  assert_eq!(result.bindings,vec![original]);
  assert!(matches!(result.outcome.reply,Some(Value::Vector{elements,..}) if elements==[Value::U64(1),Value::U64(42)]));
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
  let program=SessionProgram::new(plan("fn entry()->i64{value:i64=7;print_i64(value);assert(false);value}",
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
  let mut plan=plan("fn entry()->i64{value:i64=7;value}",&[("value","i64")]);
  plan.returns.clear();
  assert!(matches!(SessionProgram::new(plan),Err(Error::InvalidPlan(_))));
 }
}
