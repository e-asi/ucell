//! Guest ABI adapter. Native code is only invoked under a strong CodeImage
//! guard. The guest is trusted native code and can still crash the host.
use std::sync::Arc;
use ucell_abi::{ActorHandle,ByteSpan,MutableByteSpan,GuestStatus};
use ucell_app::{GuestError,GuestProgram};
use ucell_runtime::ActorId;
use ucell_code_lifetime::CodeImage;
use ucell_loader::NativeCode;
use ucell_schema::{decode,encode,Schema,Value,MAX_BYTES};

fn span(v:&[u8])->ByteSpan{ByteSpan{ptr:v.as_ptr(),len:v.len()}}
fn output(v:&mut Vec<u8>)->MutableByteSpan{
 MutableByteSpan{ptr:v.as_mut_ptr(),capacity:v.len(),written:0}
}
fn limit(next:usize)->Result<usize,GuestError>{
 if next==0||next>MAX_BYTES{return Err(GuestError::Rejected);}
 Ok(next)
}
fn execute(
 image:&CodeImage,actor:Option<ActorId>,state:&Value,message:Option<&Value>,migrate:bool
)->Result<(Value,Option<Value>),GuestError>{
 let native=image.resource::<NativeCode>().ok_or(GuestError::Version)?;
 let state_bytes=encode(state)?;
 let message_bytes=message.map(encode).transpose()?.unwrap_or_default();
 let mut state_capacity=4096.min(MAX_BYTES);
 let mut reply_capacity=4096.min(MAX_BYTES);
 for _ in 0..4{
  let mut state_buf=vec![0u8;state_capacity];
  let mut reply_buf=vec![0u8;reply_capacity];
  let mut state_out=output(&mut state_buf);
  let mut reply_out=output(&mut reply_buf);
  let status=unsafe{native.with_v1(|api|{
   if migrate{
    match api.migrate{
     Some(func)=>unsafe{func(api.context,span(&state_bytes),&mut state_out)},
     None=>GuestStatus::Failed as i32,
    }
   }else{
    match api.handle{
     Some(func)=>{
      let actor=actor.ok_or(GuestError::Version);
      match actor {
       Ok(actor)=>unsafe{func(api.context,ActorHandle{slot:actor.slot,generation:actor.generation},
        span(&state_bytes),span(&message_bytes),&mut state_out,&mut reply_out)},
       Err(_)=>GuestStatus::Invalid as i32,
      }
     },
     None=>GuestStatus::Failed as i32,
    }
   }
  })}.map_err(|_|GuestError::Version)?;
  if status==GuestStatus::BufferTooSmall as i32{
   state_capacity=limit(state_out.written.max(state_capacity.saturating_mul(2)))?;
   if !migrate{
    reply_capacity=limit(reply_out.written.max(reply_capacity.saturating_mul(2)))?;
   }
   continue;
  }
  if status!=GuestStatus::Ok as i32{return Err(GuestError::Rejected);}
  if state_out.written>state_buf.len()||(!migrate&&reply_out.written>reply_buf.len()){
   return Err(GuestError::Rejected);
  }
  let new_state=decode(&state_buf[..state_out.written])?;
  let response=if migrate{None}else{Some(decode(&reply_buf[..reply_out.written])?)};
  return Ok((new_state,response));
 }
 Err(GuestError::Rejected)
}
pub fn make_native_program(
 image:Arc<CodeImage>,schema:Schema
)->Result<Arc<GuestProgram>,GuestError>{
 let pin=Arc::clone(&image);
 Ok(Arc::new(GuestProgram::new(image,schema,move|actor,state,message|{
  let (next,response)=execute(&pin,Some(actor),state,Some(message),false)?;
  *state=next;
  response.ok_or(GuestError::Rejected)
 })?))
}
pub fn migrate_native(target:&Arc<CodeImage>,old:&Value)->Result<Value,GuestError>{
 execute(target,None,old,None,true).map(|v|v.0)
}
