//! Adapter for the OPTIONAL native C ABI stackless continuation extension.
//! The guest's frame is serialized canonical Value bytes, owned by the Host.
//! Native guest code is trusted and CAN still crash the process or block a
//! scheduler thread. A validated CodeImage guard protects library residency.
use std::collections::BTreeMap;
use std::sync::{Arc,Mutex,MutexGuard};
use ucell_abi::{
 ActorHandle,ByteSpan,MutableByteSpan,NativeAsyncEvent,NativeAsyncOutcome,
 GuestStatus,ASYNC_EVENT_START,ASYNC_EVENT_CONTINUE,ASYNC_EVENT_REPLY,
 ASYNC_EVENT_TIMEOUT,ASYNC_STEP_YIELD,ASYNC_STEP_WAITING,
 ASYNC_STEP_COMPLETE,ASYNC_STEP_FAILED,
};
use ucell_async_vm::AwaitRequest;
use ucell_code_lifetime::CodeImage;
use ucell_coro::{Budget,Continuation,Event,Step};
use ucell_loader::NativeCode;
use ucell_schema::{decode,Value,MAX_BYTES};

#[derive(Clone)]
pub struct NativeOutbox(Arc<Mutex<Option<AwaitRequest>>>);
impl NativeOutbox{
 pub fn take(&self)->Option<AwaitRequest>{
  lock(&self.0).take()
 }
}
fn lock<T>(m:&Mutex<T>)->MutexGuard<'_,T>{
 m.lock().unwrap_or_else(|p|p.into_inner())
}
fn span(bytes:&[u8])->ByteSpan{
 ByteSpan{ptr:if bytes.is_empty(){std::ptr::null()}else{bytes.as_ptr()},len:bytes.len()}
}
fn output(buffer:&mut Vec<u8>)->MutableByteSpan{
 MutableByteSpan{
  ptr:buffer.as_mut_ptr(),capacity:buffer.len(),written:0,
 }
}
fn checked_output(bytes:&[u8],written:usize)->Result<Vec<u8>,String>{
 if written>bytes.len(){return Err("guest output length exceeds buffer".into());}
 Ok(bytes[..written].to_vec())
}
fn next_capacity(current:usize,written:usize)->Result<usize,String>{
 if written<=current{return Ok(current);}
 let next=written.max(current.saturating_mul(2));
 if next>MAX_BYTES{return Err("native async output exceeds supported size".into());}
 Ok(next)
}
fn decode_effect(bytes:&[u8],request_id:u64)->Result<AwaitRequest,String>{
 let message=decode(bytes).map_err(|e|format!("invalid native effect bytes: {e:?}"))?;
 let Value::Record(map)=message else{
  return Err("native effect must be a canonical Record".into());
 };
 if map.len()!=2{return Err("native effect must have exactly two fields".into());}
 let Some(Value::Text(callee))=map.get(&1) else{
  return Err("effect callee must be Text".into());
 };
 let Some(Value::Array(arguments))=map.get(&2) else{
  return Err("effect arguments must be Array".into());
 };
 if request_id==0||callee.is_empty()||callee.len()>256||arguments.len()>64{
  return Err("native effect identifier, callee or arity invalid".into());
 }
 Ok(AwaitRequest{request_id,callee:callee.clone(),arguments:arguments.clone()})
}
/// Canonical encoding expected by this extension for one described effect.
/// A guest may not execute its external effects while generating this record.
pub fn effect_payload(callee:&str,arguments:Vec<Value>)->Result<Vec<u8>,String>{
 if callee.is_empty()||callee.len()>256||arguments.len()>64{
  return Err("invalid effect callee or argument count".into());
 }
 ucell_schema::encode(&Value::Record(BTreeMap::from([
  (1,Value::Text(callee.to_string())),
  (2,Value::Array(arguments))
 ]))).map_err(|e|format!("encode effect: {e:?}"))
}
pub struct NativeMachine{
 image:Arc<CodeImage>,
 actor:ActorHandle,
 frame:Vec<u8>,
 outbox:NativeOutbox,
}
impl NativeMachine{
 /// Start a new native frame with a trusted, validated canonical snapshot.
 /// An empty frame means a fresh invocation. Existing frames must decode as
 /// ucell-schema Value and are pinned to the original exact CodeImage.
 pub fn new(image:Arc<CodeImage>,actor:ActorHandle,type_id:u128,frame:Vec<u8>)
 ->Result<(Self,NativeOutbox),String>{
  let native=image.resource::<NativeCode>()
   .ok_or("CodeImage does not contain a native library")?;
  let matches=unsafe{native.with_async_v1(|table|{
   table.state_schema==image.state_schema&&
    table.state_type_lo==type_id as u64&&
    table.state_type_hi==(type_id>>64) as u64
  })}.map_err(|e|format!("native async ABI mismatch: {e:?}"))?;
  if !matches{return Err("native async type/schema identity mismatch".into());}
  if frame.len()>MAX_BYTES{return Err("native frame exceeds size limit".into());}
  if !frame.is_empty(){decode(&frame).map_err(|e|format!("invalid frame: {e:?}"))?;}
  let outbox=NativeOutbox(Arc::new(Mutex::new(None)));
  Ok((Self{image,actor,frame,outbox:outbox.clone()},outbox))
 }
 fn native_resume(&mut self,event:Event)->Result<Step,String>{
  let (kind,request_id,body)=match event{
   Event::Start=>(ASYNC_EVENT_START,0,Vec::new()),
   Event::Continue=>(ASYNC_EVENT_CONTINUE,0,Vec::new()),
   Event::Reply{request_id,body}=>(ASYNC_EVENT_REPLY,request_id,body),
   Event::Timeout{request_id}=>(ASYNC_EVENT_TIMEOUT,request_id,Vec::new()),
   Event::Cancel=>{
    // Frames are owned canonical bytes with no guest pointers or external
    // destructor callbacks. Host may drop them without calling guest code.
    self.on_cancel();
    return Ok(Step::Failed("native frame cancelled".into()));
   }
  };
  if body.len()>MAX_BYTES{return Err("native reply exceeds size limit".into());}
  if kind==ASYNC_EVENT_REPLY {
   decode(&body).map_err(|e|format!("invalid reply bytes: {e:?}"))?;
  }
  let native=self.image.resource::<NativeCode>()
   .ok_or("missing pinned native image")?;
  let event=NativeAsyncEvent{
   kind,reserved:0,request_id,payload:span(&body)
  };
  let mut frame_cap=4096usize;
  let mut effect_cap=4096usize;
  let mut reply_cap=4096usize;
  for _ in 0..5{
   let mut next=vec![0u8;frame_cap];
   let mut effect=vec![0u8;effect_cap];
   let mut result=vec![0u8;reply_cap];
   let mut next_out=output(&mut next);
   let mut effect_out=output(&mut effect);
   let mut result_out=output(&mut result);
   let mut outcome=NativeAsyncOutcome::default();
   // SAFETY: NativeCode was opened from a trusted signed image with a pinned
   // CodeImage; the ABI forbids retaining any pointer after this call.
   let status=unsafe{native.with_async_v1(|api|{
    let resume=api.resume.expect("loader validated native async entry");
    unsafe{resume(
     api.context,self.actor,span(&self.frame),event,
     &mut next_out,&mut effect_out,&mut result_out,&mut outcome
    )}
   })}.map_err(|e|format!("native async dispatch: {e:?}"))?;
   if status==GuestStatus::BufferTooSmall as i32{
    let next_frame_cap=next_capacity(frame_cap,next_out.written)?;
    let next_effect_cap=next_capacity(effect_cap,effect_out.written)?;
    let next_reply_cap=next_capacity(reply_cap,result_out.written)?;
    if next_frame_cap==frame_cap&&next_effect_cap==effect_cap&&
     next_reply_cap==reply_cap{
     return Err("guest requested growth without reporting required size".into());
    }
    frame_cap=next_frame_cap;
    effect_cap=next_effect_cap;
    reply_cap=next_reply_cap;
    continue;
   }
   if status!=GuestStatus::Ok as i32{
    return Err(format!("native async guest status: {status}"));
   }
   if outcome.reserved!=0{return Err("invalid reserved native outcome".into());}
   let frame_bytes=checked_output(&next,next_out.written)?;
   let effect_bytes=checked_output(&effect,effect_out.written)?;
   let reply_bytes=checked_output(&result,result_out.written)?;
   match outcome.kind{
    ASYNC_STEP_YIELD=>{
     if !effect_bytes.is_empty()||!reply_bytes.is_empty()||outcome.request_id!=0{
      return Err("yield may not commit an effect or reply".into());
     }
     if frame_bytes.is_empty(){return Err("yield requires a serialized frame".into());}
     decode(&frame_bytes).map_err(|e|format!("invalid native frame: {e:?}"))?;
     self.frame=frame_bytes;
     return Ok(Step::Yield);
    }
    ASYNC_STEP_WAITING=>{
     if !reply_bytes.is_empty()||frame_bytes.is_empty(){
      return Err("waiting needs frame and effect, not reply".into());
     }
     decode(&frame_bytes).map_err(|e|format!("invalid native frame: {e:?}"))?;
     let request=decode_effect(&effect_bytes,outcome.request_id)?;
     self.frame=frame_bytes;
     *lock(&self.outbox.0)=Some(request);
     return Ok(Step::Waiting{request_id:outcome.request_id});
    }
    ASYNC_STEP_COMPLETE=>{
     if !effect_bytes.is_empty()||!frame_bytes.is_empty()||outcome.request_id!=0{
      return Err("completed frame may not produce effect or next frame".into());
     }
     decode(&reply_bytes).map_err(|e|format!("invalid completion value: {e:?}"))?;
     self.frame.clear();
     return Ok(Step::Complete(reply_bytes));
    }
    ASYNC_STEP_FAILED=>{
     self.frame.clear();
     return Ok(Step::Failed("native guest reported failure".into()));
    }
    _=>return Err("unknown native async step".into()),
   }
  }
  Err("native async output resize retry limit exceeded".into())
 }
}
impl Continuation for NativeMachine{
 fn resume(&mut self,event:Event,budget:&mut Budget)->Step{
  // Never transition a Waiting frame into Ready while silently discarding
  // its correlated reply. A zero budget is a protocol error, not Yield.
  if !budget.poll(){return Step::Failed("native async resume budget is zero".into());}
  self.native_resume(event).unwrap_or_else(Step::Failed)
 }
 fn checkpoint(&self)->Option<Vec<u8>>{
  if self.frame.is_empty(){None}else{Some(self.frame.clone())}
 }
 fn on_cancel(&mut self){
  self.frame.clear();
  *lock(&self.outbox.0)=None;
 }
}
#[cfg(test)]
mod tests{
 use super::*;
 #[test]
 fn requires_a_canonical_effect_request(){
  let bytes=effect_payload("read",vec![Value::I64(5)]).unwrap();
  let request=decode_effect(&bytes,10).unwrap();
  assert_eq!(request.callee,"read");
  assert_eq!(request.arguments,vec![Value::I64(5)]);
  assert!(decode_effect(&bytes,0).is_err());
 }
}
