//! Resumable execution of verified recursive Typed MIR.
//! Stackless, in-memory SSA interpreter, NOT a saved native LLVM stack.
//! Each yield retains block, operation cursor, Phi predecessor and registers.
//! CodeImage Arc stays pinned across scheduler work stealing and yields.
//! External calls are rejected; admitted helpers use explicit SSA call frames.
//! No Actor state is committed
//! until the owner receives the complete, validated return value.
// Function signatures here mirror Typed MIR continuation-state shapes and
// GuestV1/GuestAsyncV1 parameter order. Grouping them into ad-hoc structs
// would decouple the interpreter from the ABI it has to reproduce, so the
// argument-count lint is allowed for this crate only.
#![allow(clippy::too_many_arguments)]
pub mod actor;
pub mod perf;
pub mod vm_actor_bridge;
pub mod vm_actor_cooperative;
pub mod vm_actor_upgrade_batch;
pub mod native;
pub mod native_segments;
pub mod checkpoint;
pub mod actor_checkpoint;
pub mod actor_inbox;
pub mod actor_snapshot;
pub mod actor_dedup;
pub mod wait_registry;
pub mod async_wake;
pub mod vm_async_service;
pub mod async_effect_executor;
pub mod retained_reply_queue;
/// Ordinary synchronous Typed MIR execution; independent of Actor admission.
pub mod eval;
/// Serial async Shell submissions with independently retained typed bindings.
pub mod async_session;
pub mod shared_session;
pub mod shared_resources;
pub mod owned_async;
pub mod call_stack;
pub mod async_actor;
pub mod wait_timer;
pub mod scheduled_actor;
pub mod std_io;
pub mod process;
pub mod local_actor;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool,Ordering};
use std::sync::{Arc,Mutex,MutexGuard};
use ucell_code_lifetime::CodeImage;
use ucell_scheduler::{Runnable,SchedulerHandle};
use ucellc_mir::nested::{self,Binary,Exit,Function,Op,Reg,Signature,TextQuery,Unary};
use ucellc_mir::sum_layout::{SumVariant,Value,ValueShape};

const MAX_QUANTUM:usize=16_384;
const MAX_FRAME_REGISTERS:usize=2_048;
const MAX_FRAME_LOGICAL_BYTES:usize=128*1024;
/// Logical live register values only; operation scratch and allocator/RSS
/// are separate. Large individual operations still obey their own quotas.
pub(crate) const MAX_MANAGED_FRAME_BYTES:usize=64*1024*1024;
/// Enforce a per-suspension register/layout budget BEFORE allocating
/// the frame. High Actor concurrency must not turn a valid 16K-register
/// compiler function into hundreds of megabytes of parked register
/// files per task.
fn frame_budget(kinds:&[ValueShape])->Result<usize,Fault>{
 if kinds.len()>MAX_FRAME_REGISTERS{
  return Err(Fault::InvalidPlan("resumable frame has too many registers".into()));
 }
 let mut bytes=0usize;
 for kind in kinds{
  let size=kind.layout().map_err(|e|Fault::InvalidPlan(e.0))?.size;
  bytes=bytes.checked_add(size).ok_or_else(||
   Fault::InvalidPlan("resumable frame size overflow".into())
  )?;
  if bytes>MAX_FRAME_LOGICAL_BYTES{
   return Err(Fault::InvalidPlan("resumable frame byte budget exceeded".into()));
  }
 }
 Ok(bytes)
}
fn lock<T>(m:&Mutex<T>)->MutexGuard<'_,T>{
 m.lock().unwrap_or_else(|p|p.into_inner())
}
#[derive(Clone,Debug,PartialEq,Eq)]
pub enum Fault{
 InvalidPlan(String),InvalidValue(String),Arithmetic,WrongVariant,
 ExplicitTrap,Cancelled,DeadlineExceeded,AlreadyFinished,
 FuelExceeded,DepthExceeded,MemoryExceeded,
 OutputExceeded,
}
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct Completed{
 pub reply:Option<Value>,
 /// Exact Actor state capture order from the verified Function MIR.
 pub state:Vec<Value>,
}
#[derive(Clone,Debug,PartialEq,Eq)]
pub enum Poll{Yielded,Complete(Completed),Failed(Fault)}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct Cursor{
 pub block:usize,pub next_op:usize,
 pub entered:bool,pub predecessor:Option<usize>,
}
pub struct Machine{
 pub(crate) code:Arc<CodeImage>,
 pub(crate) function:Arc<Function>,
 pub(crate) registers:Vec<Option<Value>>,
 pub(crate) cursor:Cursor,
 pub(crate) terminal:bool,
 memory:Option<RegisterBudget>,
 calls:Option<call_stack::State>,
}
struct RegisterBudget{costs:Vec<usize>,live:usize}
impl Machine{
 pub fn new(
  code:Arc<CodeImage>,function:Arc<Function>,
  signatures:&HashMap<String,Signature>,parameters:&[Value]
 )->Result<Self,Fault>{
  Self::frame(code,function,signatures,parameters,true,false)
 }
 fn frame(
  code:Arc<CodeImage>,function:Arc<Function>,
  signatures:&HashMap<String,Signature>,parameters:&[Value],actor:bool,allow_calls:bool
 )->Result<Self,Fault>{
  // Call programs were verified as a closed immutable set at admission.
  // Rechecking a whole function on every recursive call would consume an
  // unmetered amount of work inside one scheduler instruction.
  if !allow_calls{nested::verify(&function,signatures)
   .map_err(|e|Fault::InvalidPlan(e.0))?;}
  if function.recoverable!=actor||!actor&&!function.captures.is_empty(){
   return Err(Fault::InvalidPlan("MIR function does not match its Actor/ordinary frame profile".into()));
  }
  if parameters.len()!=function.parameters.len(){
   return Err(Fault::InvalidValue("Actor parameter count mismatch".into()));
  }
  if !allow_calls{frame_budget(&function.kinds)?;}
  for block in &function.blocks{
   if !allow_calls&&block.operations.iter().any(|op|matches!(op,Op::Call{..}|Op::CallUnit{..})){
    return Err(Fault::InvalidPlan(
     "effectful/native helper calls require resumable call frames".into()
    ));
   }
  }
  let mut registers=vec![None;function.kinds.len()];
  let mut memory=RegisterBudget{costs:vec![0;function.kinds.len()],live:0};
  for ((&r,value),shape) in function.parameters.iter().zip(parameters)
   .zip(&function.signature.parameters){
   shape.validate_value(value).map_err(|e|Fault::InvalidValue(e.0))?;
   let cost=eval::logical_value_bytes(value)?;
   memory.live=memory.live.checked_add(cost).filter(|total|*total<=MAX_MANAGED_FRAME_BYTES)
    .ok_or_else(||Fault::InvalidValue("managed frame exceeds 64 MiB logical value budget".into()))?;
   memory.costs[r.0]=cost;
   registers[r.0]=Some(value.clone());
  }
  Ok(Self{code,function,registers,
   cursor:Cursor{block:0,next_op:0,entered:false,predecessor:None},
   terminal:false,memory:Some(memory),calls:None})
 }
 pub fn cursor(&self)->Cursor{self.cursor}
 pub fn code_version(&self)->u64{self.code.version}
 pub fn code_image(&self)->Arc<CodeImage>{Arc::clone(&self.code)}
 pub fn is_finished(&self)->bool{self.terminal}
 /// Release retained values at a terminal boundary without releasing the
 /// CodeImage pin before the task owner has consumed its terminal result.
 pub(crate) fn clear_values(&mut self){
  self.registers.clear();
  if let Some(calls)=&mut self.calls{calls.clear();}
  if let Some(memory)=&mut self.memory{memory.costs.clear();memory.live=0;}
 }
 pub(crate) fn rebudget(&mut self)->Result<(),Fault>{
  if self.memory.is_none(){return Ok(());}
  let mut costs=Vec::with_capacity(self.registers.len());let mut live=0usize;
  for value in &self.registers{
   let cost=value.as_ref().map(eval::logical_value_bytes).transpose()?.unwrap_or(0);
   live=live.checked_add(cost).filter(|total|*total<=MAX_MANAGED_FRAME_BYTES)
    .ok_or_else(||Fault::InvalidValue("managed frame exceeds 64 MiB logical value budget".into()))?;
   costs.push(cost);
  }
  self.memory=Some(RegisterBudget{costs,live});Ok(())
 }
 fn kind(&self,r:Reg)->Result<&ValueShape,Fault>{
  self.function.kinds.get(r.0)
   .ok_or_else(||Fault::InvalidPlan("unknown typed register".into()))
 }
 fn read_ref(&self,r:Reg)->Result<&Value,Fault>{
  self.registers.get(r.0).and_then(|v|v.as_ref())
   .ok_or_else(||Fault::InvalidPlan(format!("SSA register {} unavailable",r.0)))
 }
 fn read(&self,r:Reg)->Result<Value,Fault>{self.read_ref(r).cloned()}
 /// An ordinary return retires this register frame. Transfer its value rather
 /// than copying an aggregate that would immediately be dropped with it.
 fn take_return(&mut self,r:Reg)->Result<Value,Fault>{
  let value=self.registers.get_mut(r.0).and_then(Option::take)
   .ok_or_else(||Fault::InvalidPlan(format!("SSA register {} unavailable",r.0)))?;
  if let Some(memory)=&mut self.memory{
   let cost=memory.costs.get_mut(r.0).ok_or_else(||Fault::InvalidPlan("missing register budget".into()))?;
   memory.live=memory.live.checked_sub(*cost).ok_or(Fault::MemoryExceeded)?;*cost=0;
  }
  Ok(value)
 }
 fn write(&mut self,r:Reg,value:Value)->Result<(),Fault>{
  self.kind(r)?.validate_value(&value).map_err(|e|Fault::InvalidValue(e.0))?;
  if let Some(memory)=&mut self.memory{
   let cost=eval::logical_value_bytes(&value)?;
   let previous=memory.costs.get_mut(r.0).ok_or_else(||Fault::InvalidPlan("missing register budget".into()))?;
   let live=memory.live.checked_sub(*previous).and_then(|live|live.checked_add(cost))
    .filter(|total|total.checked_add(self.calls.as_ref().map_or(0,|calls|calls.bytes())).is_some_and(|sum|sum<=MAX_MANAGED_FRAME_BYTES))
    .ok_or_else(||Fault::InvalidValue("managed frame exceeds 64 MiB logical value budget".into()))?;
   memory.live=live;*previous=cost;
  }
  let dest=self.registers.get_mut(r.0)
   .ok_or_else(||Fault::InvalidPlan("SSA destination out of bounds".into()))?;
  *dest=Some(value);
  Ok(())
 }
 /// Simultaneously transfer all incoming Phi values before overwriting
 /// a single target. A loop backedge can read the previous Phi value.
 fn enter(&mut self)->Result<(),Fault>{
  let block=self.function.blocks.get(self.cursor.block)
   .ok_or_else(||Fault::InvalidPlan("resume block out of range".into()))?;
  let count=block.operations.iter().take_while(|op|matches!(op,Op::Phi{..})).count();
  if count==0{self.cursor.next_op=0;self.cursor.entered=true;return Ok(());}
  if count<=4{
   // Common loop/branch merges need only a few parallel transfers. Stage
   // every source before writing any destination, without a heap allocation.
   let mut staged:[Option<(Reg,Value)>;4]=[const{None};4];
   for (slot,op) in staged.iter_mut().zip(block.operations.iter().take(count)){
    let Op::Phi{dest,sources}=op else{unreachable!()};
    let predecessor=self.cursor.predecessor.ok_or_else(||Fault::InvalidPlan("Phi has no predecessor".into()))?;
    let (_,source)=sources.iter().find(|(p,_)|p.0==predecessor).ok_or_else(||Fault::InvalidPlan("missing Phi predecessor".into()))?;
    *slot=Some((*dest,self.read(*source)?));
   }
   for (dest,value) in staged.into_iter().flatten(){self.write(dest,value)?;}
   self.cursor.next_op=count;self.cursor.entered=true;return Ok(());
  }
  let mut writes=Vec::new();
  for op in &block.operations{
   let Op::Phi{dest,sources}=op else{break};
   let predecessor=self.cursor.predecessor.ok_or_else(||
    Fault::InvalidPlan("Phi has no predecessor".into())
   )?;
   let (_,source)=sources.iter().find(|(p,_)|p.0==predecessor)
    .ok_or_else(||Fault::InvalidPlan("missing Phi predecessor".into()))?;
   writes.push((*dest,self.read(*source)?));
  }
  let count=writes.len();
  for (dest,value) in writes{self.write(dest,value)?;}
  self.cursor.next_op=count;
  self.cursor.entered=true;
  Ok(())
 }
 fn variant(&self,source:Reg,which:SumVariant)->Result<(bool,Option<Value>),Fault>{
  self.kind(source)?.tag_of(which)
   .map_err(|e|Fault::InvalidPlan(e.0))?;
  let (actual,payload)=match self.read(source)?{
   Value::None=>(SumVariant::None,None),
   Value::Some(v)=>(SumVariant::Some,Some(*v)),
   Value::Ok(v)=>(SumVariant::Ok,Some(*v)),
   Value::Err(v)=>(SumVariant::Err,Some(*v)),
   Value::Variant{tag,payload}=>(SumVariant::Named(tag),payload.map(|p|*p)),
   _=>return Err(Fault::InvalidValue("non-sum tag operand".into())),
  };
  Ok((actual==which,payload))
 }
 fn operation(&mut self,op:&Op)->Result<(),Fault>{
  match op{
   Op::Const{dest,value}=>self.write(*dest,value.clone()),
   Op::Array{dest,elements}=>{
    let values=elements.iter().map(|r|self.read(*r)).collect::<Result<Vec<_>,_>>()?;
    self.write(*dest,Value::Array(values))
   }
   Op::Len{dest,source}=>{
    let len=match self.read_ref(*source)?{
     Value::Array(v)|Value::Slice(v)=>v.len(),Value::Vector{elements,..}=>elements.len(),Value::Text(v)=>v.len(),
     Value::Map(entries)=>entries.len(),Value::Bytes(bytes)=>bytes.len(),
     _=>return Err(Fault::InvalidPlan("length requires a sequence".into())),
    };
    self.write(*dest,Value::U64(len as u64))
   }
   Op::Capacity{dest,source}=>{
    let (_,capacity)=self.vector(*source)?;
    self.write(*dest,Value::U64(capacity as u64))
   }
   Op::VecNew{dest,capacity}=>{
    let capacity=self.sequence_index(*capacity)?;
    self.write(*dest,Value::Vector{elements:vec![],capacity})
   }
   Op::VecFrom{dest,source}=>{
    let elements=match self.read(*source)?{
     Value::Array(values)|Value::Slice(values)=>values,
     _=>return Err(Fault::InvalidPlan("vec_from requires an array or slice".into())),
    };
    let capacity=elements.len();self.write(*dest,Value::Vector{elements,capacity})
   }
   Op::Clone{dest,source}|Op::VecClone{dest,source}=>self.write(*dest,self.read(*source)?),
   Op::MapNew{dest}=>self.write(*dest,Value::Map(Vec::new())),
   Op::MapPut{dest,source,key,value}=>{
    let Value::Map(mut entries)=self.read(*source)? else{
     return Err(Fault::InvalidPlan("map update requires Map".into()));
    };
    let key=self.read(*key)?;let value=self.read(*value)?;
    if let Some((_,old))=entries.iter_mut().find(|(candidate,_)|candidate==&key){*old=value;}
    else{entries.push((key,value));}
    self.write(*dest,Value::Map(entries))
   }
   Op::MapGet{dest,source,key}=>{
    let Value::Map(entries)=self.read_ref(*source)? else{
     return Err(Fault::InvalidPlan("map lookup requires Map".into()));
    };
    let key=self.read_ref(*key)?;
    let value=entries.iter().find(|(candidate,_)|candidate==key)
     .map(|(_,value)|Value::Some(Box::new(value.clone()))).unwrap_or(Value::None);
    self.write(*dest,value)
   }
   Op::MapRemove{dest,updated,source,key}=>{
    let Value::Map(mut entries)=self.read(*source)? else{
     return Err(Fault::InvalidPlan("map removal requires Map".into()));
    };
    let key=self.read(*key)?;
    let removed=entries.iter().position(|(candidate,_)|candidate==&key)
     .map(|index|Value::Some(Box::new(entries.remove(index).1))).unwrap_or(Value::None);
    self.write(*dest,removed)?;self.write(*updated,Value::Map(entries))
   }
   Op::BinaryNew{dest}=>self.write(*dest,Value::Bytes(Vec::new())),
   Op::BinaryConcat{dest,left,right}=>{
    let (Value::Bytes(mut left),Value::Bytes(right))=(self.read(*left)?,self.read(*right)?) else{
     return Err(Fault::InvalidPlan("binary concatenation requires Binary operands".into()));
    };
    if left.len().checked_add(right.len()).is_none_or(|length|length>ucellc_mir::sum_layout::MAX_HEAP_BYTES){
     return Err(Fault::InvalidValue("Binary concatenation exceeds its allocation quota".into()));
    }
    left.extend_from_slice(&right);self.write(*dest,Value::Bytes(left))
   }
   Op::BinaryPush{dest,source,value}=>{
    let Value::Bytes(mut bytes)=self.read(*source)? else{
     return Err(Fault::InvalidPlan("binary append requires Binary".into()));
    };
    let byte=u8::try_from(self.sequence_index(*value)?)
     .map_err(|_|Fault::InvalidValue("binary byte must be in 0..255".into()))?;
    if bytes.len()>=ucellc_mir::sum_layout::MAX_HEAP_BYTES{
     return Err(Fault::InvalidValue("Binary exceeds its allocation quota".into()));
    }
    bytes.push(byte);self.write(*dest,Value::Bytes(bytes))
   }
   Op::VecPush{dest,source,value}=>{
    let (mut elements,capacity)=self.vector(*source)?;
    let capacity=self.grown_capacity(*source,capacity,elements.len()+1)?;
    elements.push(self.read(*value)?);
    self.write(*dest,Value::Vector{elements,capacity})
   }
   Op::VecInsert{dest,source,index,value}=>{
    let (mut elements,capacity)=self.vector(*source)?;
    let index=self.sequence_index(*index)?;
    if index>elements.len(){return Err(Fault::InvalidValue("Vec insertion index out of bounds".into()));}
    let capacity=self.grown_capacity(*source,capacity,elements.len()+1)?;
    elements.insert(index,self.read(*value)?);
    self.write(*dest,Value::Vector{elements,capacity})
   }
   Op::VecReserve{dest,source,additional}=>{
    let (elements,capacity)=self.vector(*source)?;
    let needed=elements.len().checked_add(self.sequence_index(*additional)?)
     .ok_or_else(||Fault::InvalidValue("Vec reservation overflow".into()))?;
    let capacity=self.grown_capacity(*source,capacity,needed)?;
    self.write(*dest,Value::Vector{elements,capacity})
   }
   Op::VecClear{dest,source}=>{
    let (_,capacity)=self.vector(*source)?;
    self.write(*dest,Value::Vector{elements:vec![],capacity})
   }
   Op::VecExtend{dest,source,other}=>{
    let (mut elements,capacity)=self.vector(*source)?;
    let added=match self.read(*other)?{
     Value::Array(values)|Value::Slice(values)=>values,
     Value::Vector{elements,..}=>elements,
     _=>return Err(Fault::InvalidPlan("Vec extension requires a sequence".into())),
    };
    let needed=elements.len().checked_add(added.len())
     .ok_or_else(||Fault::InvalidValue("Vec extension overflow".into()))?;
    let capacity=self.grown_capacity(*source,capacity,needed)?;
    elements.extend(added);
    self.write(*dest,Value::Vector{elements,capacity})
   }
   Op::VecTruncate{dest,source,length}=>{
    let (mut elements,capacity)=self.vector(*source)?;
    elements.truncate(self.sequence_index(*length)?);
    self.write(*dest,Value::Vector{elements,capacity})
   }
   Op::VecReverse{dest,source}=>{
    let (mut elements,capacity)=self.vector(*source)?;elements.reverse();
    self.write(*dest,Value::Vector{elements,capacity})
   }
   Op::VecSwap{dest,source,left,right}=>{
    let (mut elements,capacity)=self.vector(*source)?;
    let left=self.sequence_index(*left)?;let right=self.sequence_index(*right)?;
    if left>=elements.len()||right>=elements.len(){
     return Err(Fault::InvalidValue("Vec swap index out of bounds".into()));
    }
    elements.swap(left,right);
    self.write(*dest,Value::Vector{elements,capacity})
   }
   Op::VecPop{dest,updated,source}=>{
    let (mut elements,capacity)=self.vector(*source)?;
    let value=elements.pop().map(|v|Value::Some(Box::new(v))).unwrap_or(Value::None);
    self.write(*updated,Value::Vector{elements,capacity})?;
    self.write(*dest,value)
   }
   Op::VecRemove{dest,updated,source,index}=>{
    let (mut elements,capacity)=self.vector(*source)?;
    let index=self.sequence_index(*index)?;
    if index>=elements.len(){return Err(Fault::InvalidValue("Vec removal index out of bounds".into()));}
    let value=elements.remove(index);
    self.write(*updated,Value::Vector{elements,capacity})?;
    self.write(*dest,value)
   }
   Op::Index{dest,source,index}=>{
    let index=self.sequence_index(*index)?;
    match self.read_ref(*source)?{
     Value::Bytes(bytes)=>return self.write(*dest,Value::U64(u64::from(*bytes.get(index)
      .ok_or_else(||Fault::InvalidValue("binary index out of bounds".into()))?))),
     Value::Map(entries)=>{
      let (key,value)=entries.get(index).cloned()
       .ok_or_else(||Fault::InvalidValue("map generator index out of bounds".into()))?;
      return self.write(*dest,Value::Record(vec![key,value]));
     },
     _=>{},
    }
    let values=match self.read_ref(*source)?{
     Value::Array(v)|Value::Slice(v)=>v,Value::Vector{elements,..}=>elements,
     _=>return Err(Fault::InvalidPlan("index requires an array or slice".into())),
    };
    let value=values.get(index).cloned().ok_or_else(||Fault::InvalidValue("sequence index out of bounds".into()))?;
    self.write(*dest,value)
   }
   Op::WithIndex{dest,source,index,value}=>{
    let index=self.sequence_index(*index)?;
    let (mut values,capacity)=match self.read(*source)?{
     Value::Array(v)|Value::Slice(v)=>(v,None),
     Value::Vector{elements,capacity}=>(elements,Some(capacity)),
     _=>return Err(Fault::InvalidPlan("index update requires an array or slice".into())),
    };
    let target=values.get_mut(index).ok_or_else(||Fault::InvalidValue("sequence index out of bounds".into()))?;
    *target=self.read(*value)?;
    let value=match capacity{
     Some(capacity)=>Value::Vector{elements:values,capacity},
     None if matches!(self.kind(*source)?,ValueShape::Array(_, _))=>Value::Array(values),
     None=>Value::Slice(values),
    };
    self.write(*dest,value)
   }
   Op::Slice{dest,source,start,end}=>{
    let start=self.sequence_index(*start)?;let end=self.sequence_index(*end)?;
    let value=match self.read(*source)?{
     Value::Array(v)|Value::Slice(v)=>Value::Slice(v.get(start..end)
      .ok_or_else(||Fault::InvalidValue("slice range out of bounds".into()))?.to_vec()),
     Value::Text(v)=>Value::Text(v.get(start..end)
      .ok_or_else(||Fault::InvalidValue("String range exceeds bounds or UTF-8 boundaries".into()))?.to_owned()),
     Value::Bytes(v)=>Value::Bytes(v.get(start..end)
      .ok_or_else(||Fault::InvalidValue("Binary range out of bounds".into()))?.to_vec()),
     Value::Vector{elements,..}=>{
      let elements=elements.get(start..end).ok_or_else(||Fault::InvalidValue("Vec range out of bounds".into()))?.to_vec();
      let capacity=elements.len();Value::Vector{elements,capacity}
     },
     _=>return Err(Fault::InvalidPlan("slice requires a sequence".into())),
    };
    self.write(*dest,value)
   }
   Op::TextConcat{dest,left,right}=>{
    let (Value::Text(left),Value::Text(right))=(self.read(*left)?,self.read(*right)?) else{
     return Err(Fault::InvalidPlan("String concatenation requires String operands".into()));
    };
    let limit=if *self.kind(*dest)?==ValueShape::Text{ucellc_mir::sum_layout::MAX_TEXT_BYTES}else{ucellc_mir::sum_layout::MAX_HEAP_BYTES};
    if left.len()+right.len()>limit{
     return Err(Fault::InvalidValue("String concatenation exceeds its allocation quota".into()));
    }
    self.write(*dest,Value::Text(left+&right))
   }
   Op::TextClone{dest,source}=>self.write(*dest,self.read(*source)?),
   Op::TextSplice{dest,source,start,end,replacement}=>{
    let text=self.text(*source)?;let replacement=self.text(*replacement)?;
    let start=self.sequence_index(*start)?;let end=self.sequence_index(*end)?;
    if text.get(start..end).is_none(){
     return Err(Fault::InvalidValue("String edit exceeds bounds or UTF-8 boundaries".into()));
    }
    let length=text.len().checked_sub(end-start).and_then(|n|n.checked_add(replacement.len()))
     .filter(|n|*n<=ucellc_mir::sum_layout::MAX_HEAP_BYTES)
     .ok_or_else(||Fault::InvalidValue("String edit exceeds its allocation quota".into()))?;
    let mut result=String::with_capacity(length);
    result.push_str(&text[..start]);result.push_str(&replacement);result.push_str(&text[end..]);
    self.write(*dest,Value::Text(result))
   }
   Op::TextTruncate{dest,source,length}=>{
    let text=self.text(*source)?;
    let length=self.sequence_index(*length)?.min(text.len());
    let prefix=text.get(..length)
     .ok_or_else(||Fault::InvalidValue("String truncation splits a UTF-8 character".into()))?;
    self.write(*dest,Value::Text(prefix.to_owned()))
   }
   Op::TextQuery{dest,source,needle,query}=>{
    let text=self.text(*source)?;let needle=self.text(*needle)?;
    let result=match query{
     TextQuery::Contains=>Value::Bool(text.contains(&needle)),
     TextQuery::StartsWith=>Value::Bool(text.starts_with(&needle)),
     TextQuery::EndsWith=>Value::Bool(text.ends_with(&needle)),
     TextQuery::Find=>text.find(&needle).map(|at|Value::Some(Box::new(Value::U64(at as u64))))
      .unwrap_or(Value::None),
    };
    self.write(*dest,result)
   }
   Op::Record{dest,fields}=>{
    let values=fields.iter().map(|r|self.read(*r)).collect::<Result<Vec<_>,_>>()?;
    self.write(*dest,Value::Record(values))
   }
   Op::Field{dest,source,index}=>{
    let Value::Record(values)=self.read_ref(*source)? else{
     return Err(Fault::InvalidPlan("field read requires a struct".into()));
    };
    self.write(*dest,values.get(*index).cloned().ok_or_else(||
     Fault::InvalidPlan("struct field index out of bounds".into())
    )?)
   }
   Op::WithField{dest,source,index,value}=>{
    let Value::Record(mut values)=self.read(*source)? else{
     return Err(Fault::InvalidPlan("field update requires a struct".into()));
    };
    let target=values.get_mut(*index).ok_or_else(||
     Fault::InvalidPlan("struct field index out of bounds".into())
    )?;
    *target=self.read(*value)?;
    self.write(*dest,Value::Record(values))
   }
   Op::Make{dest,variant,payload}=>{
    let inner=match payload{Some(r)=>Some(Box::new(self.read(*r)?)),None=>None};
    let value=match (variant,inner){
     (SumVariant::None,None)=>Value::None,
     (SumVariant::Some,Some(v))=>Value::Some(v),
     (SumVariant::Ok,Some(v))=>Value::Ok(v),
     (SumVariant::Err,Some(v))=>Value::Err(v),
     (SumVariant::Named(tag),payload)=>Value::Variant{tag:*tag,payload},
     _=>return Err(Fault::InvalidPlan("constructor arity mismatch".into())),
    };
    self.write(*dest,value)
   }
   Op::Test{dest,source,variant}=>{
    let (matches,_)=self.variant(*source,*variant)?;
    self.write(*dest,Value::Bool(matches))
   }
   Op::Extract{dest,source,variant}=>{
    let (matches,payload)=self.variant(*source,*variant)?;
    if !matches{return Err(Fault::WrongVariant);}
    self.write(*dest,payload.ok_or(Fault::WrongVariant)?)
   }
   Op::Equal{dest,left,right}=>{
    self.write(*dest,Value::Bool(self.read(*left)?==self.read(*right)?))
   }
   Op::Unary{dest,op,value}=>{
    let output=match (op,self.read(*value)?){
     (Unary::Neg,Value::I64(n))=>
      Value::I64(n.checked_neg().ok_or(Fault::Arithmetic)?),
     (Unary::Not,Value::Bool(b))=>Value::Bool(!b),
     _=>return Err(Fault::InvalidPlan("wrong unary operand".into())),
    };
    self.write(*dest,output)
   }
   Op::Binary{dest,op,left,right}=>{
    let out=binary(*op,self.read_ref(*left)?,self.read_ref(*right)?)?;
    self.write(*dest,out)
   }
   Op::Phi{..}=>Err(Fault::InvalidPlan("Phi executed outside block entry".into())),
   Op::Call{..}|Op::CallUnit{..}=>Err(Fault::InvalidPlan(
    "unhandled call in resumable MIR".into()
   )),
  }
 }
 fn text(&self,source:Reg)->Result<String,Fault>{
  match self.read(source)?{
   Value::Text(text)=>Ok(text),
   _=>Err(Fault::InvalidPlan("String operation requires String operands".into())),
  }
 }
 fn vector(&self,source:Reg)->Result<(Vec<Value>,usize),Fault>{
  match self.read(source)?{
   Value::Vector{elements,capacity}=>Ok((elements,capacity)),
   _=>Err(Fault::InvalidPlan("operation requires Vec".into())),
  }
 }
 fn grown_capacity(&self,source:Reg,capacity:usize,needed:usize)->Result<usize,Fault>{
  let maximum=self.kind(source)?.sequence_capacity().map_err(|e|Fault::InvalidPlan(e.0))?;
  if needed>maximum{return Err(Fault::InvalidValue("Vec capacity exceeds its allocation quota".into()));}
  Ok(if needed<=capacity{capacity}else{capacity.saturating_mul(2).max(4).max(needed).min(maximum)})
 }
 fn sequence_index(&self,index:Reg)->Result<usize,Fault>{
  match self.read(index)?{
   Value::I64(n)=>usize::try_from(n).map_err(|_|Fault::InvalidValue("sequence index must be nonnegative".into())),
   Value::U64(n)=>usize::try_from(n).map_err(|_|Fault::InvalidValue("sequence index exceeds address space".into())),
   _=>Err(Fault::InvalidPlan("sequence index requires an integer".into())),
  }
 }
 fn jump(&mut self,to:usize)->Result<(),Fault>{
  if to>=self.function.blocks.len(){
   return Err(Fault::InvalidPlan("successor out of bounds".into()));
  }
  self.cursor.predecessor=Some(self.cursor.block);
  self.cursor.block=to;
  self.cursor.next_op=0;
  self.cursor.entered=false;
  Ok(())
 }
 fn exit(&mut self,exit:&Exit)->Result<Option<Completed>,Fault>{
  match exit{
   Exit::Jump(to)=>{self.jump(to.0)?;Ok(None)}
   Exit::Branch{condition,yes,no}=>{
    let Value::Bool(test)=self.read(*condition)? else{
     return Err(Fault::InvalidPlan("non-bool branch".into()));
    };
    self.jump(if test{yes.0}else{no.0})?;Ok(None)
   }
   Exit::ReturnCaptured{reply,values}=>{
    let reply=reply.map(|r|self.read(r)).transpose()?;
    let state=values.iter().map(|r|self.read(*r))
     .collect::<Result<Vec<_>,Fault>>()?;
    if let (Some(shape),Some(value))=(&self.function.signature.result,&reply){
     shape.validate_value(value).map_err(|e|Fault::InvalidValue(e.0))?;
    }
    for (shape,value) in self.function.captures.iter().zip(&state){
     shape.validate_value(value).map_err(|e|Fault::InvalidValue(e.0))?;
    }
    Ok(Some(Completed{reply,state}))
   }
   Exit::Return(reg) if !self.function.recoverable=>{
    let value=self.take_return(*reg)?;self.return_ordinary(Some(value))
   },
   Exit::ReturnUnit if !self.function.recoverable=>self.return_ordinary(None),
   Exit::Return(_)|Exit::ReturnUnit=>Err(Fault::InvalidPlan("ordinary return in captured Actor entry".into())),
   Exit::Trap=>Err(Fault::ExplicitTrap),
  }
 }
 /// One fuel unit per block entry (including all Phis), operation or
 /// terminator. Budget=0 yields before touching the next instruction.
 /// Yield preserves the exact SSA execution position, with NO restart.
 pub fn poll(&mut self,budget:u32)->Poll{self.drive(budget,None)}
 fn drive(&mut self,mut fuel:u32,cancel:Option<&AtomicBool>)->Poll{
  if self.terminal{return Poll::Failed(Fault::AlreadyFinished);}
  loop{
   if cancel.is_some_and(|flag|flag.load(Ordering::Acquire)){
    self.terminal=true;self.clear_values();return Poll::Failed(Fault::Cancelled);
   }
   if fuel==0{return Poll::Yielded;}
   fuel-=1;
   let result=self.step();
   match result{
    Ok(None)=>{},
    Ok(Some(out))=>{self.terminal=true;self.clear_values();return Poll::Complete(out);}
    Err(e)=>{self.terminal=true;self.clear_values();return Poll::Failed(e);}
   }
  }
 }
}
fn binary(op:Binary,left:&Value,right:&Value)->Result<Value,Fault>{
 macro_rules! calculate{
  ($a:expr,$b:expr,$wrap:path)=>{
   match op{
    Binary::Add=>$wrap(($a).checked_add($b).ok_or(Fault::Arithmetic)?),
    Binary::Subtract=>$wrap(($a).checked_sub($b).ok_or(Fault::Arithmetic)?),
    Binary::Multiply=>$wrap(($a).checked_mul($b).ok_or(Fault::Arithmetic)?),
    Binary::Divide=>$wrap(($a).checked_div($b).ok_or(Fault::Arithmetic)?),
    Binary::Remainder=>$wrap(($a).checked_rem($b).ok_or(Fault::Arithmetic)?),
    Binary::Less=>Value::Bool($a<$b),
    Binary::LessEqual=>Value::Bool($a<=$b),
    Binary::Greater=>Value::Bool($a>$b),
    Binary::GreaterEqual=>Value::Bool($a>=$b),
    Binary::NotEqual=>Value::Bool($a!=$b),
   }
  }
 }
 match (left,right){
  (Value::I64(a),Value::I64(b))=>Ok(calculate!(*a,*b,Value::I64)),
  (Value::U64(a),Value::U64(b))=>Ok(calculate!(*a,*b,Value::U64)),
  (Value::Bool(a),Value::Bool(b)) if op==Binary::NotEqual=>
   Ok(Value::Bool(a!=b)),
  (Value::Text(a),Value::Text(b)) if op==Binary::NotEqual=>Ok(Value::Bool(a!=b)),
  _=>Err(Fault::InvalidPlan("invalid binary operands".into())),
 }
}
/// Scheduler task holds the original image pin across runnable/yielded
/// states. Cancellation is observed at the next instruction boundary.
pub struct Task{
 machine:Mutex<Machine>,
 result:Mutex<Option<Poll>>,
 cancelled:AtomicBool,
 finished:AtomicBool,
 admitted:AtomicBool,
 park_requested:AtomicBool,
 parked:AtomicBool,
}
impl Task{
 pub(crate) fn with_functions(
  code:Arc<CodeImage>,function:Arc<Function>,
  functions:Arc<HashMap<String,Arc<Function>>>,parameters:&[Value]
 )->Result<Arc<Self>,Fault>{
  let machine=Machine::with_functions(code,function,functions,parameters)?;
  Ok(Arc::new(Self{machine:Mutex::new(machine),
   result:Mutex::new(None),cancelled:AtomicBool::new(false),
   finished:AtomicBool::new(false),admitted:AtomicBool::new(false),
   park_requested:AtomicBool::new(false),parked:AtomicBool::new(false)}))
 }
 pub fn new(
  code:Arc<CodeImage>,function:Arc<Function>,
  signatures:&HashMap<String,Signature>,parameters:&[Value]
 )->Result<Arc<Self>,Fault>{
  let machine=Machine::new(code,function,signatures,parameters)?;
  Ok(Arc::new(Self{machine:Mutex::new(machine),
   result:Mutex::new(None),cancelled:AtomicBool::new(false),
   finished:AtomicBool::new(false),admitted:AtomicBool::new(false),
   park_requested:AtomicBool::new(false),parked:AtomicBool::new(false)}))
 }
 /// Transfer the terminal result to one consumer at most. Caller must
 /// validate and atomically publish the returned state and reply.
 pub fn take_result(&self)->Option<Poll>{lock(&self.result).take()}
 pub fn is_finished(&self)->bool{self.finished.load(Ordering::Acquire)}
 pub fn cancel(&self){
  // These two atomics participate in a store/load handshake with parking.
  // SeqCst prevents both sides from observing the other's old false value.
  self.cancelled.store(true,Ordering::SeqCst);
  // A parked task has no future scheduler turn to observe cancellation.
  // Its machine lock is only contended by park completion/checkpoint work.
  if self.parked.load(Ordering::SeqCst){
   let mut machine=lock(&self.machine);
   if !self.finished.load(Ordering::Acquire){
    machine.terminal=true;machine.clear_values();
    *lock(&self.result)=Some(Poll::Failed(Fault::Cancelled));
    self.finished.store(true,Ordering::Release);self.parked.store(false,Ordering::Release);
   }
  }
 }
 /// Ask the Scheduler to stop requeuing after the current step budget.
 /// A parked task is still resumable and holds its CodeImage pin.
 pub fn request_park(&self)->bool{
  if self.finished.load(Ordering::Acquire){return false;}
  self.park_requested.store(true,Ordering::Release);
  true
 }
 pub fn is_parked(&self)->bool{self.parked.load(Ordering::Acquire)}
 /// Consume the ONLY schedulable instance of this task and export its
 /// typed MIR state. Task remains terminal; never run both original and
 /// restored continuations as separate Actor messages.
 pub fn take_parked_checkpoint(&self)->Result<Vec<u8>,Fault>{
  let mut machine=lock(&self.machine);
  if !self.parked.load(Ordering::Acquire)||
     self.finished.load(Ordering::Acquire){
   return Err(Fault::InvalidPlan(
    "Task must be parked and unfinished before checkpoint".into()
   ));
  }
  let checkpoint=machine.checkpoint()?;
  machine.terminal=true;
  machine.clear_values();
  self.finished.store(true,Ordering::Release);
  self.parked.store(false,Ordering::Release);
  Ok(checkpoint)
 }
 /// Restore exactly the original verified MIR and CodeImage into a new
 /// scheduler task. Caller must own the previously detached checkpoint.
 pub fn restore(
  code:Arc<CodeImage>,function:Arc<Function>,
  signatures:&HashMap<String,Signature>,bytes:&[u8]
 )->Result<Arc<Self>,Fault>{
  let machine=Machine::restore(code,function,signatures,bytes)?;
  Ok(Arc::new(Self{
   machine:Mutex::new(machine),result:Mutex::new(None),
   cancelled:AtomicBool::new(false),finished:AtomicBool::new(false),
   admitted:AtomicBool::new(false),park_requested:AtomicBool::new(false),
   parked:AtomicBool::new(false),
  }))
 }
 pub fn cursor(&self)->Cursor{lock(&self.machine).cursor()}
 pub fn code_image(&self)->Arc<CodeImage>{lock(&self.machine).code_image()}
 /// Exactly one enqueue owns the scheduling token for the lifetime
 /// of the task. A second queue entry could otherwise race the first
 /// and publish two terminal results after a Yield.
 pub fn enqueue(self:&Arc<Self>,scheduler:&SchedulerHandle)->bool{
  if self.finished.load(Ordering::Acquire)||
     self.admitted.compare_exchange(false,true,
      Ordering::AcqRel,Ordering::Acquire).is_err(){
   return false;
  }
  if scheduler.enqueue(Arc::clone(self) as Arc<dyn Runnable>){
   true
  }else{
   self.admitted.store(false,Ordering::Release);false
  }
 }
 pub fn run_slice(&self,budget:usize)->bool{
  <Self as Runnable>::run(self,budget)
 }
}
impl Runnable for Task{
 fn run(&self,budget:usize)->bool{
  if self.finished.load(Ordering::Acquire){return false;}
  let quantum=budget.min(MAX_QUANTUM).min(u32::MAX as usize) as u32;
  let mut machine=lock(&self.machine);
  if machine.is_finished(){return false;}
  if self.park_requested.load(Ordering::Acquire){
   self.parked.store(true,Ordering::SeqCst);
   if !self.cancelled.load(Ordering::SeqCst){return false;}
   self.parked.store(false,Ordering::Release);
  }
  let next=machine.drive(quantum,Some(&self.cancelled));
  if next==Poll::Yielded{
   if self.park_requested.load(Ordering::Acquire){
    self.parked.store(true,Ordering::SeqCst);
    if !self.cancelled.load(Ordering::SeqCst){return false;}
    self.parked.store(false,Ordering::Release);
    let cancelled=machine.drive(0,Some(&self.cancelled));
    *lock(&self.result)=Some(cancelled);self.finished.store(true,Ordering::Release);return false;
   }
   return true;
  }
  *lock(&self.result)=Some(next);
  self.finished.store(true,Ordering::Release);
  false
 }
}

#[cfg(test)]
mod tests{
 use super::*;
 use ucell_code_lifetime::{CodeImage,CodeRegistry};
 use ucellc_parser::parse;
 fn sample()->(Arc<Function>,HashMap<String,Signature>){
  let ast=parse(r#"
   fn advance(counter:u64,latest:Option<Result<u64,bool>>,limit:u64)
      ->Option<Result<u64,bool>>{
    while counter<limit{
     counter+=1;
     if counter==2{continue;}
     latest=Some(Ok(counter));
     if counter==6{break;}
    }
    return latest;
   }
  "#).unwrap();
  let capture=HashMap::from([(
   "advance".into(),vec!["counter".into(),"latest".into()]
  )]);
  let mut functions=nested::lower_with_captures(&ast,&capture).unwrap();
  let function=Arc::new(functions.remove(0));
  let signatures=HashMap::from([(
   function.name.clone(),function.signature.clone()
  )]);
  (function,signatures)
 }
 fn image()->Arc<CodeImage>{
  Arc::new(CodeImage::new(1,[42;32],1,()))
 }
 fn arguments()->Vec<Value>{
  vec![Value::U64(0),Value::None,Value::U64(8)]
 }
 fn expected()->Completed{
  let last=Value::Some(Box::new(Value::Ok(Box::new(Value::U64(6)))));
  Completed{reply:Some(last.clone()),state:vec![Value::U64(6),last]}
 }
 #[test]
 fn parked_frames_have_explicit_register_and_inline_byte_limits(){
  assert!(frame_budget(&vec![ValueShape::I64;2_049]).is_err());
  let deep=ValueShape::Option(Box::new(ValueShape::Result(
   Box::new(ValueShape::U64),Box::new(ValueShape::Bool)
  )));
  assert!(frame_budget(&vec![deep;2_049]).is_err());
  assert_eq!(frame_budget(&[ValueShape::U64,ValueShape::Bool]).unwrap(),9);
 }
 fn execute_sequence_source(source:&str,parameters:&[Value])->Poll{
  let ast=parse(source).unwrap();
  let captures=HashMap::from([("work".into(),Vec::new())]);
  let function=Arc::new(nested::lower_with_captures(&ast,&captures).unwrap().remove(0));
  let signatures=HashMap::from([(function.name.clone(),function.signature.clone())]);
  let mut machine=Machine::new(image(),function,&signatures,parameters).unwrap();
  for _ in 0..1000{
   let result=machine.poll(1);
   if result!=Poll::Yielded{return result;}
  }
  panic!("sequence test did not terminate")
 }
 #[test]
 fn snapshot_slice_yields_keep_values_and_reject_dynamic_bounds(){
  let source="fn work(values:[i64;3],start:i64,end:i64)->[i64]{let part=values[start..end];part[0]+=10;part}";
  let array=Value::Array(vec![Value::I64(1),Value::I64(2),Value::I64(3)]);
  assert_eq!(execute_sequence_source(source,&[array.clone(),Value::I64(1),Value::I64(3)]),
   Poll::Complete(Completed{reply:Some(Value::Slice(vec![Value::I64(12),Value::I64(3)])),state:vec![]}));
  for (start,end) in [(-1,2),(2,1),(0,4),(1,1)]{
   assert!(matches!(execute_sequence_source(source,&[array.clone(),Value::I64(start),Value::I64(end)]),
    Poll::Failed(Fault::InvalidValue(_))));
  }
 }
 #[test]
 fn text_ranges_check_utf8_boundaries_and_concat_capacity(){
  let source="fn work(text:String,start:i64,end:i64)->String{str_slice(text,start,end)}";
  let text=Value::Text("你好\0".into());
  assert_eq!(execute_sequence_source(source,&[text.clone(),Value::I64(0),Value::I64(7)]),
   Poll::Complete(Completed{reply:Some(text.clone()),state:vec![]}));
  for (start,end) in [(1,3),(-1,3),(0,8),(6,2)]{
   assert!(matches!(execute_sequence_source(source,&[text.clone(),Value::I64(start),Value::I64(end)]),
    Poll::Failed(Fault::InvalidValue(_))));
  }
  let concat="fn work(a:String,b:String)->String{str_concat(a,b)}";
  assert_eq!(execute_sequence_source(concat,&[Value::Text("x".repeat(240)),Value::Text("y".into())]),
   Poll::Complete(Completed{reply:Some(Value::Text(format!("{}y","x".repeat(240)))),state:vec![]}));
 }
 #[test]
 fn aggregate_operations_and_named_tags_survive_single_instruction_yields(){
  let ast=parse(r#"
   struct Point{x:i64,y:i64}
   enum Action{Idle,Reset,Set(Point)}
   fn update(state:Point)->i64{
    let action:Action=Action::Set(Point{y:state.y,x:state.x+1});
    match action{
     Action::Idle=>{state.x=0;},
     Action::Reset=>{state.y=0;},
     Action::Set(next)=>{state=next;}
    }
    state.y+=1;
    state.x+state.y
   }
  "#).unwrap();
  let captures=HashMap::from([("update".into(),vec!["state".into()])]);
  let function=Arc::new(nested::lower_with_captures(&ast,&captures).unwrap().remove(0));
  let signatures=HashMap::from([(function.name.clone(),function.signature.clone())]);
  let parameters=[Value::Record(vec![Value::I64(2),Value::I64(5)])];
  let mut machine=Machine::new(image(),function,&signatures,&parameters).unwrap();
  let mut terminal=Poll::Yielded;
  for _ in 0..1000{
   terminal=machine.poll(1);
   if terminal!=Poll::Yielded{break;}
  }
  assert_eq!(terminal,Poll::Complete(Completed{
   reply:Some(Value::I64(9)),
   state:vec![Value::Record(vec![Value::I64(3),Value::I64(6)])],
  }));
 }
 #[test]
 fn one_instruction_quantum_preserves_exact_loop_phi_and_nested_values(){
  let (function,sigs)=sample();
  let mut full=Machine::new(image(),Arc::clone(&function),&sigs,&arguments()).unwrap();
  let single=full.poll(20_000);
  assert_eq!(single,Poll::Complete(expected()));
  let mut paused=Machine::new(image(),function,&sigs,&arguments()).unwrap();
  assert_eq!(paused.poll(0),Poll::Yielded);
  assert_eq!(paused.cursor(),Cursor{
   block:0,next_op:0,entered:false,predecessor:None
  });
  let mut yields=0;
  let output=loop{
   let next=paused.poll(1);
   match next{
    Poll::Yielded=>{yields+=1;assert!(yields<30_000);}
    terminal=>break terminal,
   }
  };
  assert!(yields>20);
  assert_eq!(output,single);
  assert!(paused.is_finished());
  assert_eq!(paused.poll(1),Poll::Failed(Fault::AlreadyFinished));
 }
 #[test]
 fn checked_arithmetic_fault_is_terminal_without_state_publication(){
  let ast=parse(
   "fn inc(value:u64)->u64{value+=1;return value;}"
  ).unwrap();
  let captures=HashMap::from([("inc".into(),vec!["value".into()])]);
  let function=Arc::new(nested::lower_with_captures(&ast,&captures)
   .unwrap().remove(0));
  let sig=HashMap::from([(function.name.clone(),function.signature.clone())]);
  let mut machine=Machine::new(image(),function,&sig,&[Value::U64(u64::MAX)]).unwrap();
  assert_eq!(machine.poll(100),Poll::Failed(Fault::Arithmetic));
  assert_eq!(machine.poll(100),Poll::Failed(Fault::AlreadyFinished));
 }
 #[test]
 fn resumable_admission_rejects_external_calls_and_type_erasure(){
  let ast=parse(
   "fn helper(v:u64)->u64{return v;} \
    fn invoke(v:u64)->u64{return helper(v);}"
  ).unwrap();
  let captures=HashMap::from([("invoke".into(),vec!["v".into()])]);
  let functions=nested::lower_with_captures(&ast,&captures).unwrap();
  let sigs=functions.iter().map(|f|(f.name.clone(),f.signature.clone()))
   .collect::<HashMap<_,_>>();
  let invoke=Arc::new(functions.into_iter().find(|f|f.name=="invoke").unwrap());
  assert!(matches!(
   Machine::new(image(),Arc::clone(&invoke),&sigs,&[Value::U64(4)]),
   Err(Fault::InvalidPlan(_))
  ));
  let (function,sigs)=sample();
  assert!(matches!(
   Machine::new(image(),function,&sigs,&[
    Value::I64(0),Value::None,Value::U64(8)
   ]),Err(Fault::InvalidValue(_))
  ));
 }
 #[test]
 fn cancelled_task_has_no_captured_state_or_double_completion(){
  let (function,sigs)=sample();
  let task=Task::new(image(),function,&sigs,&arguments()).unwrap();
  assert!(task.run_slice(4));
  let stopped_at=task.cursor();
  assert!(stopped_at.entered);
  task.cancel();
  assert!(!task.run_slice(4));
  assert_eq!(task.take_result(),Some(Poll::Failed(Fault::Cancelled)));
  assert_eq!(task.take_result(),None);
  assert!(!task.run_slice(4));
 }
 #[test]
 fn old_code_image_cannot_retire_while_continuation_is_yielded(){
  let registry=CodeRegistry::new(CodeImage::new(1,[1;32],1,()),2).unwrap();
  registry.stage(CodeImage::new(2,[2;32],1,())).unwrap();
  let pin=registry.pin(2).unwrap();
  let (function,sigs)=sample();
  let machine=Machine::new(Arc::clone(&pin),function,&sigs,&arguments()).unwrap();
  drop(pin);
  assert!(!registry.retire_if_unpinned(2));
  assert_eq!(machine.code_version(),2);
  drop(machine);
  assert!(registry.retire_if_unpinned(2));
 }
 #[test]
 fn work_stealing_scheduler_requeues_same_cursor_until_completion(){
  use ucell_scheduler::Scheduler;
  let mut scheduler=Scheduler::new(2,3);
  let (function,sigs)=sample();
  let task=Task::new(image(),function,&sigs,&arguments()).unwrap();
  assert!(task.enqueue(&scheduler.handle()));
  assert!(!task.enqueue(&scheduler.handle()));
  let deadline=std::time::Instant::now()+std::time::Duration::from_secs(5);
  while !task.is_finished()&&std::time::Instant::now()<deadline{
   std::thread::sleep(std::time::Duration::from_millis(1));
  }
  assert!(task.is_finished(),"Actor continuation did not complete under work stealing");
  assert_eq!(task.take_result(),Some(Poll::Complete(expected())));
  assert_eq!(task.take_result(),None);
  scheduler.shutdown();
 }
}
