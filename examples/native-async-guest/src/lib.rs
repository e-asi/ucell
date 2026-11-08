//! Handwritten trusted native GuestAsyncV1 reference implementation.
//! Development-only. The compiler does NOT yet emit this extension.
use std::collections::BTreeMap;
use std::ffi::c_void;
use std::panic::{catch_unwind,AssertUnwindSafe};
use ucell_abi::{
 ActorHandle,ByteSpan,MutableByteSpan,GuestStatus,GuestV1,GuestAsyncV1,
 NativeAsyncEvent,NativeAsyncOutcome,
 UCELL_ABI_MAGIC,UCELL_ABI_MAJOR,UCELL_ABI_MINOR,
 UCELL_ASYNC_MAGIC,UCELL_ASYNC_MAJOR,UCELL_ASYNC_MINOR,
 ASYNC_EVENT_START,ASYNC_EVENT_REPLY,ASYNC_EVENT_TIMEOUT,
 ASYNC_STEP_WAITING,ASYNC_STEP_COMPLETE,ASYNC_STEP_FAILED,
};
use ucell_schema::{decode,encode,Value};
const TYPE_ID:u128=4444;
const STATE_VERSION:u32=1;
fn read(span:ByteSpan)->Result<Vec<u8>,()>{
 if span.len==0{return Ok(Vec::new());}
 if span.ptr.is_null()||span.len>ucell_schema::MAX_BYTES{return Err(());}
 Ok(unsafe{std::slice::from_raw_parts(span.ptr,span.len).to_vec()})
}
fn effect(callee:&str,args:Vec<Value>)->Vec<u8>{
 encode(&Value::Record(BTreeMap::from([
  (1,Value::Text(callee.to_string())),
  (2,Value::Array(args)),
 ]))).expect("small canonical development effect")
}
// Mirrors the GuestAsyncV1 out-parameter shape: three writable spans plus
// outcome, kind and request id. Splitting it would diverge from the ABI.
#[allow(clippy::too_many_arguments)]
fn produce(
 next:Vec<u8>,effect:Vec<u8>,result:Vec<u8>,
 next_ptr:*mut MutableByteSpan,effect_ptr:*mut MutableByteSpan,
 result_ptr:*mut MutableByteSpan,outcome_ptr:*mut NativeAsyncOutcome,
 kind:u32,request_id:u64,
)->i32{
 if next_ptr.is_null()||effect_ptr.is_null()||result_ptr.is_null()||
  outcome_ptr.is_null(){return GuestStatus::Invalid as i32;}
 let targets=[(next_ptr,&next),(effect_ptr,&effect),(result_ptr,&result)];
 for (ptr,bytes) in targets{
  unsafe{(*ptr).written=bytes.len();}
 }
 if targets.iter().any(|(ptr,bytes)|unsafe{(**ptr).capacity<bytes.len()}){
  return GuestStatus::BufferTooSmall as i32;
 }
 for (ptr,bytes) in targets{
  if bytes.is_empty(){continue;}
  let dest=unsafe{(*ptr).ptr};
  if dest.is_null(){return GuestStatus::Invalid as i32;}
  unsafe{std::ptr::copy_nonoverlapping(bytes.as_ptr(),dest,bytes.len());}
 }
 unsafe{*outcome_ptr=NativeAsyncOutcome{kind,reserved:0,request_id};}
 GuestStatus::Ok as i32
}
fn execute(
 frame:ByteSpan,event:NativeAsyncEvent,
 next:*mut MutableByteSpan,effect_out:*mut MutableByteSpan,
 result_out:*mut MutableByteSpan,outcome:*mut NativeAsyncOutcome,
)->i32{
 if event.reserved!=0{return GuestStatus::Invalid as i32;}
 let Ok(frame)=read(frame) else{return GuestStatus::Invalid as i32;};
 let produced=match event.kind{
  ASYNC_EVENT_START if frame.is_empty()&&event.request_id==0=>{
   let next=encode(&Value::U64(1)).expect("frame");
   (next,effect("double",vec![Value::I64(21)]),Vec::new(),
    ASYNC_STEP_WAITING,71)
  }
  ASYNC_EVENT_REPLY if event.request_id==71&&
   decode(&frame)==Ok(Value::U64(1))=>{
   let Ok(payload)=read(event.payload) else{return GuestStatus::Invalid as i32;};
   let Ok(Value::I64(value))=decode(&payload) else{
    return GuestStatus::Invalid as i32;
   };
   let next=encode(&Value::U64(2)).expect("frame");
   (next,effect("plus",vec![Value::I64(value),Value::I64(1)]),
    Vec::new(),ASYNC_STEP_WAITING,72)
  }
  ASYNC_EVENT_REPLY if event.request_id==72&&
   decode(&frame)==Ok(Value::U64(2))=>{
   let Ok(payload)=read(event.payload) else{return GuestStatus::Invalid as i32;};
   let Ok(Value::I64(value))=decode(&payload) else{
    return GuestStatus::Invalid as i32;
   };
   (Vec::new(),Vec::new(),
    encode(&Value::I64(value)).expect("result"),
    ASYNC_STEP_COMPLETE,0)
  }
  ASYNC_EVENT_TIMEOUT=>{
   (Vec::new(),Vec::new(),Vec::new(),ASYNC_STEP_FAILED,0)
  }
  _=>return GuestStatus::Invalid as i32,
 };
 produce(produced.0,produced.1,produced.2,
  next,effect_out,result_out,outcome,produced.3,produced.4)
}
unsafe extern "C" fn guest_resume(
 _context:*mut c_void,_actor:ActorHandle,frame:ByteSpan,event:NativeAsyncEvent,
 next:*mut MutableByteSpan,effect:*mut MutableByteSpan,
 result:*mut MutableByteSpan,outcome:*mut NativeAsyncOutcome
)->i32{
 catch_unwind(AssertUnwindSafe(||execute(
  frame,event,next,effect,result,outcome
 ))).unwrap_or(GuestStatus::Failed as i32)
}
unsafe extern "C" fn synchronous_stub(
 _ctx:*mut c_void,_actor:ActorHandle,_state:ByteSpan,_message:ByteSpan,
 _next:*mut MutableByteSpan,_reply:*mut MutableByteSpan
)->i32{GuestStatus::Invalid as i32}
struct SafeSync(GuestV1);
unsafe impl Sync for SafeSync {}
static SYNC:SafeSync=SafeSync(GuestV1{
 magic:UCELL_ABI_MAGIC,abi_major:UCELL_ABI_MAJOR,abi_minor:UCELL_ABI_MINOR,
 state_schema:STATE_VERSION,reserved:0,
 state_type_lo:TYPE_ID as u64,state_type_hi:(TYPE_ID>>64) as u64,
 context:std::ptr::null_mut(),handle:Some(synchronous_stub),migrate:None,
});
struct SafeAsync(GuestAsyncV1);
unsafe impl Sync for SafeAsync {}
static ASYNC:SafeAsync=SafeAsync(GuestAsyncV1{
 magic:UCELL_ASYNC_MAGIC,abi_major:UCELL_ASYNC_MAJOR,abi_minor:UCELL_ASYNC_MINOR,
 state_schema:STATE_VERSION,reserved:0,
 state_type_lo:TYPE_ID as u64,state_type_hi:(TYPE_ID>>64) as u64,
 context:std::ptr::null_mut(),resume:Some(guest_resume),
});
#[no_mangle]
pub extern "C" fn ucell_guest_v1()->*const GuestV1{&SYNC.0}
#[no_mangle]
pub extern "C" fn ucell_guest_async_v1()->*const GuestAsyncV1{&ASYNC.0}
