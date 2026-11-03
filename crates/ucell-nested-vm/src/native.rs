//! CodeImage-pinned host frame for a compiler-generated *native*
//! recursive SSA stackless entrypoint.
//!
//! The entrypoint receives (ptr frame, ptr u32 fuel), not native
//! aggregate values or pointers into Host Actor state. The frame is a
//! private, ephemeral, same-CodeImage ABI, NEVER a durable checkpoint.
//! This is not a safe FFI sandbox: supplying a foreign or unloaded
//! native function pointer is explicitly UNSAFE for the caller.
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool,Ordering};
use std::sync::{Arc,Mutex};
use ucell_code_lifetime::CodeImage;
use ucell_scheduler::{Runnable,SchedulerHandle};
use ucellc_llvm::nested_resume_llvm::{
 FrameLayout,FRAME_MAGIC,FRAME_HEADER_SIZE,
};
use ucellc_mir::nested::{self,Function,Op,Signature};
use ucellc_mir::sum_layout::Value;
use crate::{Completed,Fault};

pub type NativeEntrypoint=unsafe extern "C" fn(*mut u8,*mut u32)->i32;
const STATUS_OFFSET:usize=16;
const PC_OFFSET:usize=8;
const PREDECESSOR_OFFSET:usize=12;
const VERSION_OFFSET:usize=24;
const IMAGE_OFFSET:usize=32;
const FINGERPRINT_OFFSET:usize=64;
const COMPLETE_PC:u32=u32::MAX;
const FAILED_PC:u32=u32::MAX-1;
const QUANTUM_LIMIT:u32=16_384;
fn invalid(s:impl Into<String>)->Fault{Fault::InvalidPlan(s.into())}
fn word(bytes:&[u8],offset:usize)->Result<u32,Fault>{
 let data=bytes.get(offset..offset+4).ok_or_else(||
  invalid("native frame u32 out of bounds")
 )?;
 Ok(u32::from_le_bytes(data.try_into().map_err(|_|invalid("u32 width"))?))
}
fn put_u32(bytes:&mut [u8],offset:usize,value:u32){
 bytes[offset..offset+4].copy_from_slice(&value.to_le_bytes());
}
pub struct NativeFrame{
 code:Arc<CodeImage>,
 layout:FrameLayout,
 bytes:Vec<u8>,
 terminal:bool,
}
impl NativeFrame{
 pub fn new(
  code:Arc<CodeImage>,function:&Function,
  signatures:&HashMap<String,Signature>,parameters:&[Value]
 )->Result<Self,Fault>{
  nested::verify(function,signatures).map_err(|e|invalid(e.0))?;
  if function.blocks.iter().any(|block|block.operations.iter()
   .any(|op|matches!(op,Op::Call{..}|Op::CallUnit{..}))){
   return Err(invalid("native resumable function cannot call unpinned helpers"));
  }
  if parameters.len()!=function.parameters.len(){
   return Err(Fault::InvalidValue("native frame parameter arity mismatch".into()));
  }
  let layout=FrameLayout::for_function(function).map_err(|e|invalid(e.0))?;
  if layout.size<FRAME_HEADER_SIZE{
   return Err(invalid("native resumable frame header too small"));
  }
  let mut bytes=vec![0u8;layout.size];
  bytes[0..8].copy_from_slice(&FRAME_MAGIC.to_le_bytes());
  put_u32(&mut bytes,PC_OFFSET,1);
  put_u32(&mut bytes,PREDECESSOR_OFFSET,u32::MAX);
  put_u32(&mut bytes,STATUS_OFFSET,0);
  bytes[VERSION_OFFSET..VERSION_OFFSET+8]
   .copy_from_slice(&code.version.to_le_bytes());
  bytes[IMAGE_OFFSET..IMAGE_OFFSET+32].copy_from_slice(&code.release_id);
  bytes[FINGERPRINT_OFFSET..FINGERPRINT_OFFSET+32]
   .copy_from_slice(&layout.fingerprint);
  for ((reg,value),shape) in function.parameters.iter().zip(parameters)
   .zip(&function.signature.parameters){
   let data=shape.encode(value).map_err(|e|Fault::InvalidValue(e.0))?;
   let slot=layout.registers.get(reg.0)
    .ok_or_else(||invalid("native frame parameter register out of range"))?;
   if slot.kind!=*shape{
    return Err(invalid("native frame parameter signature mismatch"));
   }
   bytes[slot.offset..slot.offset+data.len()].copy_from_slice(&data);
  }
  Ok(Self{code,layout,bytes,terminal:false})
 }
 pub fn code_image(&self)->Arc<CodeImage>{Arc::clone(&self.code)}
 pub fn code_version(&self)->u64{self.code.version}
 pub fn frame_size(&self)->usize{self.layout.size}
 pub fn pc(&self)->Result<u32,Fault>{word(&self.bytes,PC_OFFSET)}
 pub fn is_terminal(&self)->bool{self.terminal}
 pub fn layout(&self)->&FrameLayout{&self.layout}
 fn validate_identity(&self)->Result<(),Fault>{
  let data=&self.bytes;
  if data.len()!=self.layout.size||
     data[0..8]!=FRAME_MAGIC.to_le_bytes()||
     data[VERSION_OFFSET..VERSION_OFFSET+8]!=self.code.version.to_le_bytes()||
     data[IMAGE_OFFSET..IMAGE_OFFSET+32]!=self.code.release_id||
     data[FINGERPRINT_OFFSET..FINGERPRINT_OFFSET+32]!=self.layout.fingerprint{
   return Err(invalid("native continuation CodeImage/frame identity mismatch"));
  }
  Ok(())
 }
 fn output(&self)->Result<Completed,Fault>{
  let decode=|slot:&ucellc_llvm::nested_resume_llvm::Slot|->Result<Value,Fault>{
   let size=slot.kind.layout().map_err(|e|invalid(e.0))?.size;
   let bytes=self.bytes.get(slot.offset..slot.offset+size)
    .ok_or_else(||invalid("native output slot bounds"))?;
   slot.kind.decode(bytes).map_err(|e|Fault::InvalidValue(e.0))
  };
  let reply=self.layout.output_reply.as_ref().map(&decode).transpose()?;
  let state=self.layout.output_state.iter().map(decode)
   .collect::<Result<Vec<_>,Fault>>()?;
  Ok(Completed{reply,state})
 }
 /// The native function must belong to the ORIGINAL CodeImage kept
 /// alive by this frame, must have been generated for this exact
 /// layout/fingerprint, and must not access external effects or other
 /// threads. It cannot be verified from a raw function pointer.
 ///
 /// # Safety
 /// Only pass an entry symbol resolved while owning a pin to the same
 /// CodeImage; caller must enforce its ABI and lifetime. An arbitrary
 /// function pointer may corrupt memory or execute foreign code.
 pub unsafe fn resume_with(
  &mut self,entry:NativeEntrypoint,budget:u32
 )->Result<crate::Poll,Fault>{
  if self.terminal{return Err(Fault::AlreadyFinished);}
  self.validate_identity()?;
  let status=word(&self.bytes,STATUS_OFFSET)?;
  let pc=self.pc()?;
  if status>1||pc==0||pc>=FAILED_PC{
   return Err(invalid("native continuation frame is not resumable"));
  }
  if budget==0{return Ok(crate::Poll::Yielded);}
  let mut fuel=budget.min(QUANTUM_LIMIT);
  // The frame is owned exclusively for this synchronous resume call.
  // On Yield the pointer is no longer used by native code.
  let rc=unsafe{entry(self.bytes.as_mut_ptr(),&mut fuel)};
  self.validate_identity()?;
  let after_status=word(&self.bytes,STATUS_OFFSET)?;
  let after_pc=self.pc()?;
  match rc{
   0 if after_status==2&&after_pc==COMPLETE_PC=>{
    self.terminal=true;
    match self.output(){
     Ok(completed)=>Ok(crate::Poll::Complete(completed)),
     Err(err)=>Ok(crate::Poll::Failed(err)),
    }
   }
   1 if after_status==1&&after_pc>0&&after_pc<FAILED_PC=>
    Ok(crate::Poll::Yielded),
   2 if after_status==3&&after_pc==FAILED_PC=>{
    self.terminal=true;
    Ok(crate::Poll::Failed(Fault::ExplicitTrap))
   }
   _=>{
    self.terminal=true;
    Err(invalid("native resume returned incoherent PC/status/result"))
   }
  }
 }
}
/// Native machine task: one Scheduler consumer, pinning CodeImage
/// throughout all yields. Unsafe construction is required because a
/// raw native symbol cannot prove which CodeImage owns it.
pub struct NativeTask{
 inner:Mutex<NativeFrame>,
 entry:NativeEntrypoint,
 result:Mutex<Option<crate::Poll>>,
 cancelled:AtomicBool,
 finished:AtomicBool,
 admitted:AtomicBool,
}
impl NativeTask{
 /// # Safety
 /// The entry pointer must be resolved from the SAME pinned CodeImage
 /// and have the exact generated stackless (frame, fuel) C ABI.
 pub unsafe fn new(
  frame:NativeFrame,entry:NativeEntrypoint
 )->Arc<Self>{
  Arc::new(Self{
   inner:Mutex::new(frame),entry,
   result:Mutex::new(None),cancelled:AtomicBool::new(false),
   finished:AtomicBool::new(false),admitted:AtomicBool::new(false),
  })
 }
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
 pub fn cancel(&self){self.cancelled.store(true,Ordering::Release);}
 pub fn is_finished(&self)->bool{self.finished.load(Ordering::Acquire)}
 pub fn take_result(&self)->Option<crate::Poll>{
  self.result.lock().unwrap_or_else(|p|p.into_inner()).take()
 }
 pub fn code_image(&self)->Arc<CodeImage>{
  self.inner.lock().unwrap_or_else(|p|p.into_inner()).code_image()
 }
 pub fn pc(&self)->Result<u32,Fault>{
  self.inner.lock().unwrap_or_else(|p|p.into_inner()).pc()
 }
 pub fn run_slice(&self,budget:usize)->bool{
  <Self as Runnable>::run(self,budget)
 }
}
impl Runnable for NativeTask{
 fn run(&self,budget:usize)->bool{
  if self.finished.load(Ordering::Acquire){return false;}
  let mut frame=self.inner.lock().unwrap_or_else(|p|p.into_inner());
  if self.cancelled.load(Ordering::Acquire){
   *self.result.lock().unwrap_or_else(|p|p.into_inner())=
    Some(crate::Poll::Failed(Fault::Cancelled));
   self.finished.store(true,Ordering::Release);
   return false;
  }
  // Safety: NativeTask::new is unsafe and pins the image for lifetime.
  let result=unsafe{frame.resume_with(
   self.entry,budget.min(u32::MAX as usize) as u32
  )};
  match result{
   Ok(crate::Poll::Yielded)=>true,
   Ok(value)|Err(value) if false=>{let _=value;false}
   Ok(value)=>{
    *self.result.lock().unwrap_or_else(|p|p.into_inner())=Some(value);
    self.finished.store(true,Ordering::Release);false
   }
   Err(fault)=>{
    *self.result.lock().unwrap_or_else(|p|p.into_inner())=
     Some(crate::Poll::Failed(fault));
    self.finished.store(true,Ordering::Release);false
   }
  }
 }
}
