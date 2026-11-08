//! Trusted Rust cdylib guest for the S0 versioned .so/.dll loader.
//! Build once with default features (V1) and once with state-v2 enabled.
use std::ffi::c_void;
use std::panic::{catch_unwind,AssertUnwindSafe};
use ucell_abi::{ActorHandle,ByteSpan,MutableByteSpan,GuestStatus,GuestV1,
 UCELL_ABI_MAGIC,UCELL_ABI_MAJOR,UCELL_ABI_MINOR};
use ucell_schema::{decode,encode,Value,MAX_BYTES};
#[cfg(feature="state-v2")]
const SCHEMA:u32=2;
#[cfg(not(feature="state-v2"))]
const SCHEMA:u32=1;
fn parse(span:ByteSpan)->Result<Value,i32>{
 if span.len>MAX_BYTES||span.ptr.is_null(){return Err(GuestStatus::Invalid as i32);}
 let bytes=unsafe{std::slice::from_raw_parts(span.ptr,span.len)};
 decode(bytes).map_err(|_|GuestStatus::Invalid as i32)
}
fn serialize(
 state:&Value,reply:Option<&Value>,
 state_out:*mut MutableByteSpan,reply_out:*mut MutableByteSpan
)->i32{
 let Ok(data)=encode(state) else{return GuestStatus::Invalid as i32;};
 let response=match reply{
  Some(reply)=>match encode(reply){Ok(bytes)=>bytes,Err(_)=>return GuestStatus::Invalid as i32},
  None=>Vec::new(),
 };
 if state_out.is_null()||(!response.is_empty()&&reply_out.is_null()){
  return GuestStatus::Invalid as i32;
 }
 // SAFETY: native ABI requires distinct, valid output descriptor pointers
 // for the duration of the call; the host owns both buffers.
 let out=unsafe{&mut *state_out};
 out.written=data.len();
 let reply_buffer=if reply_out.is_null(){None}else{Some(unsafe{&mut *reply_out})};
 if let Some(buf)=reply_buffer.as_ref(){
  // Report required lengths even when capacity is insufficient.
  if buf.capacity<response.len(){
   unsafe{(*reply_out).written=response.len()};
   return GuestStatus::BufferTooSmall as i32;
  }
 }
 if out.capacity<data.len(){return GuestStatus::BufferTooSmall as i32;}
 if out.ptr.is_null(){return GuestStatus::Invalid as i32;}
 if let Some(buf)=reply_buffer{
  buf.written=response.len();
  if !response.is_empty(){
   if buf.ptr.is_null(){return GuestStatus::Invalid as i32;}
   unsafe{std::ptr::copy_nonoverlapping(response.as_ptr(),buf.ptr,response.len())};
  }
 }
 unsafe{std::ptr::copy_nonoverlapping(data.as_ptr(),out.ptr,data.len())};
 GuestStatus::Ok as i32
}
unsafe extern "C" fn handle(
 _context:*mut c_void,_actor:ActorHandle,state:ByteSpan,message:ByteSpan,
 next:*mut MutableByteSpan,reply:*mut MutableByteSpan,
)->i32{
 catch_unwind(AssertUnwindSafe(||{
  let mut state=match parse(state){Ok(Value::Record(fields))=>fields,
   _=>return GuestStatus::Invalid as i32};
  let message=match parse(message){Ok(msg)=>msg,
   _=>return GuestStatus::Invalid as i32};
  let response=match message{
   Value::I64(amount) if amount>=0=>{
    let Some(Value::I64(gold))=state.get_mut(&1) else{return GuestStatus::Invalid as i32;};
    let Some(next)=gold.checked_add(amount) else{return GuestStatus::Failed as i32;};
    *gold=next;Value::I64(next)
   }
   Value::Text(ref value) if value=="gold"=>{
    state.get(&1).cloned().unwrap_or(Value::Null)
   }
   _=>return GuestStatus::Invalid as i32,
  };
  serialize(&Value::Record(state),Some(&response),next,reply)
 })).unwrap_or(GuestStatus::Failed as i32)
}
unsafe extern "C" fn migrate(
 _context:*mut c_void,old_state:ByteSpan,next:*mut MutableByteSpan
)->i32{
 catch_unwind(AssertUnwindSafe(||{
  // `fields` is mutated only under `state-v2`; the default build cannot
  // see that, so keep the binding mutable and silence unused_mut here.
  #[allow(unused_mut)]
  let Ok(Value::Record(mut fields))=parse(old_state) else{
   return GuestStatus::Invalid as i32;
  };
  #[cfg(feature="state-v2")]
  {
   fields.entry(2).or_insert(Value::U64(100));
   serialize(&Value::Record(fields),None,next,std::ptr::null_mut())
  }
  #[cfg(not(feature="state-v2"))]
  {
   let _=(fields,next);
   GuestStatus::Failed as i32
  }
 })).unwrap_or(GuestStatus::Failed as i32)
}
struct ThreadSafeGuest(GuestV1);
// The table is immutable, all function pointers are stateless, context is
// null, and no guest-owned mutable static storage is shared.
unsafe impl Sync for ThreadSafeGuest {}
static TABLE:ThreadSafeGuest=ThreadSafeGuest(GuestV1{
 magic:UCELL_ABI_MAGIC,abi_major:UCELL_ABI_MAJOR,abi_minor:UCELL_ABI_MINOR,
 state_schema:SCHEMA,reserved:0,state_type_lo:10001,state_type_hi:0,
 context:std::ptr::null_mut(),
 handle:Some(handle),migrate:Some(migrate),
});
#[no_mangle]
pub extern "C" fn ucell_guest_v1()->*const GuestV1{&TABLE.0}
