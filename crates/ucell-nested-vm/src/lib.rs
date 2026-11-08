//! Resumable execution of verified recursive Typed MIR.
//! Stackless, in-memory SSA interpreter, NOT a saved native LLVM stack.
//! Each yield retains block, operation cursor, Phi predecessor and registers.
//! CodeImage Arc stays pinned across scheduler work stealing and yields.
//! All external calls are rejected at admission; no Actor state is committed
//! until the owner receives the complete, validated return value.
// Function signatures here mirror Typed MIR continuation-state shapes and
// GuestV1/GuestAsyncV1 parameter order. Grouping them into ad-hoc structs
// would decouple the interpreter from the ABI it has to reproduce, so the
// argument-count lint is allowed for this crate only.
#![allow(clippy::too_many_arguments)]
pub mod actor;
pub mod vm_actor_bridge;
pub mod vm_actor_cooperative;
pub mod vm_actor_upgrade_batch;
pub mod native;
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
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool,Ordering};
use std::sync::{Arc,Mutex,MutexGuard};
use ucell_code_lifetime::CodeImage;
use ucell_scheduler::{Runnable,SchedulerHandle};
use ucellc_mir::nested::{self,Binary,Exit,Function,Op,Reg,Signature,Unary};
use ucellc_mir::sum_layout::{SumVariant,Value,ValueShape};

const MAX_QUANTUM:usize=16_384;
const MAX_FRAME_REGISTERS:usize=2_048;
const MAX_FRAME_LOGICAL_BYTES:usize=128*1024;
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
}
impl Machine{
 pub fn new(
  code:Arc<CodeImage>,function:Arc<Function>,
  signatures:&HashMap<String,Signature>,parameters:&[Value]
 )->Result<Self,Fault>{
  nested::verify(&function,signatures)
   .map_err(|e|Fault::InvalidPlan(e.0))?;
  if !function.recoverable{
   return Err(Fault::InvalidPlan("resumable Actor requires recoverable MIR".into()));
  }
  if parameters.len()!=function.parameters.len(){
   return Err(Fault::InvalidValue("Actor parameter count mismatch".into()));
  }
  frame_budget(&function.kinds)?;
  for block in &function.blocks{
   if block.operations.iter().any(|op|matches!(op,Op::Call{..}|Op::CallUnit{..})){
    return Err(Fault::InvalidPlan(
     "effectful/native helper calls require resumable call frames".into()
    ));
   }
  }
  let mut registers=vec![None;function.kinds.len()];
  for ((&r,value),shape) in function.parameters.iter().zip(parameters)
   .zip(&function.signature.parameters){
   shape.encode(value).map_err(|e|Fault::InvalidValue(e.0))?;
   registers[r.0]=Some(value.clone());
  }
  Ok(Self{code,function,registers,
   cursor:Cursor{block:0,next_op:0,entered:false,predecessor:None},
   terminal:false})
 }
 pub fn cursor(&self)->Cursor{self.cursor}
 pub fn code_version(&self)->u64{self.code.version}
 pub fn code_image(&self)->Arc<CodeImage>{Arc::clone(&self.code)}
 pub fn is_finished(&self)->bool{self.terminal}
 fn kind(&self,r:Reg)->Result<&ValueShape,Fault>{
  self.function.kinds.get(r.0)
   .ok_or_else(||Fault::InvalidPlan("unknown typed register".into()))
 }
 fn read(&self,r:Reg)->Result<Value,Fault>{
  self.registers.get(r.0).and_then(|v|v.as_ref()).cloned()
   .ok_or_else(||Fault::InvalidPlan(format!("SSA register {} unavailable",r.0)))
 }
 fn write(&mut self,r:Reg,value:Value)->Result<(),Fault>{
  self.kind(r)?.encode(&value).map_err(|e|Fault::InvalidValue(e.0))?;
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
   _=>return Err(Fault::InvalidValue("non-sum tag operand".into())),
  };
  Ok((actual==which,payload))
 }
 fn operation(&mut self,op:&Op)->Result<(),Fault>{
  match op{
   Op::Const{dest,value}=>self.write(*dest,value.clone()),
   Op::Make{dest,variant,payload}=>{
    let inner=match payload{Some(r)=>Some(Box::new(self.read(*r)?)),None=>None};
    let value=match (variant,inner){
     (SumVariant::None,None)=>Value::None,
     (SumVariant::Some,Some(v))=>Value::Some(v),
     (SumVariant::Ok,Some(v))=>Value::Ok(v),
     (SumVariant::Err,Some(v))=>Value::Err(v),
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
    let out=binary(*op,self.read(*left)?,self.read(*right)?)?;
    self.write(*dest,out)
   }
   Op::Phi{..}=>Err(Fault::InvalidPlan("Phi executed outside block entry".into())),
   Op::Call{..}|Op::CallUnit{..}=>Err(Fault::InvalidPlan(
    "unhandled call in resumable MIR".into()
   )),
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
     shape.encode(value).map_err(|e|Fault::InvalidValue(e.0))?;
    }
    for (shape,value) in self.function.captures.iter().zip(&state){
     shape.encode(value).map_err(|e|Fault::InvalidValue(e.0))?;
    }
    Ok(Some(Completed{reply,state}))
   }
   Exit::Return(_)|Exit::ReturnUnit=>Err(Fault::InvalidPlan(
    "unrecoverable return in Actor frame".into()
   )),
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
    self.terminal=true;return Poll::Failed(Fault::Cancelled);
   }
   if fuel==0{return Poll::Yielded;}
   fuel-=1;
   let result=(||->Result<Option<Completed>,Fault>{
    if !self.cursor.entered{self.enter()?;return Ok(None);}
    let block=self.function.blocks.get(self.cursor.block)
     .ok_or_else(||Fault::InvalidPlan("unknown block".into()))?;
    if let Some(op)=block.operations.get(self.cursor.next_op).cloned(){
     self.operation(&op)?;
     self.cursor.next_op+=1;
     Ok(None)
    }else{
     let exit=block.exit.clone().ok_or_else(||
      Fault::InvalidPlan("unterminated block".into())
     )?;
     self.exit(&exit)
    }
   })();
   match result{
    Ok(None)=>{},
    Ok(Some(out))=>{self.terminal=true;return Poll::Complete(out);}
    Err(e)=>{self.terminal=true;return Poll::Failed(e);}
   }
  }
 }
}
fn binary(op:Binary,left:Value,right:Value)->Result<Value,Fault>{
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
  (Value::I64(a),Value::I64(b))=>Ok(calculate!(a,b,Value::I64)),
  (Value::U64(a),Value::U64(b))=>Ok(calculate!(a,b,Value::U64)),
  (Value::Bool(a),Value::Bool(b)) if op==Binary::NotEqual=>
   Ok(Value::Bool(a!=b)),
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
 pub fn cancel(&self){self.cancelled.store(true,Ordering::Release);}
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
   self.parked.store(true,Ordering::Release);
   return false;
  }
  let next=machine.drive(quantum,Some(&self.cancelled));
  if next==Poll::Yielded{
   if self.park_requested.load(Ordering::Acquire){
    self.parked.store(true,Ordering::Release);
    return false;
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
