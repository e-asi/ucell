//! Bootstrap compiled/native async Guest generator. Emits a trusted Rust
//! cdylib that embeds and validates an async .cer continuation plan and uses
//! canonical byte frames through the optional GuestAsyncV1 C ABI.
//!
//! It remains an AOT-packaged INTERPRETER backend, not direct LLVM async
//! machine-code lowering or fully sound native ownership analysis.
pub mod direct;
pub mod llvm_guest;
pub mod actor_post_await;
pub mod actor_llvm;
use std::fmt::Write;
use std::path::Path;
use sha2::{Digest,Sha256};
use ucellc_parser::{Expr,Function,Item,Program,Statement};
use ucellc_continuation::{lower,ContinuationPlan};
use ucellc_async_mir::lower_plan as lower_typed_mir;

#[derive(Debug,Clone,PartialEq,Eq)]
pub struct Error(pub String);
type Result<T>=std::result::Result<T,Error>;
fn fail<T>(s:impl Into<String>)->Result<T>{Err(Error(s.into()))}
pub struct Generated{
 pub source:String,
 pub cargo_toml:String,
 pub description:String,
 pub actor_type_id:u128,
}
fn validate_expr(expr:&Expr)->Result<()>{
 match expr{
  Expr::MapLiteral(..)|Expr::BinaryLiteral(..)|Expr::Comprehension{..}=>
   fail("Map/Binary/comprehensions require synchronous collection MIR"),
  Expr::Integer(_)|Expr::UnsignedInteger(_)|Expr::Boolean(_)|Expr::String(_)|Expr::Variable(_)=>Ok(()),
  Expr::Group(value)=>validate_expr(value),
  Expr::Array(values)=>{
   for value in values{validate_expr(value)?;}
   fail("native async does not support array/slice values")
  }
  Expr::Index{base,index}=>{
   validate_expr(base)?;validate_expr(index)?;
   fail("native async does not support array/string indexing")
  }
  Expr::Slice{base,start,end}=>{
   validate_expr(base)?;
   for bound in start.iter().chain(end){validate_expr(bound)?;}
   fail("native async does not support array/string slicing")
  }
  Expr::Record{fields,..}=>{
   for (_,value) in fields{validate_expr(value)?;}
   fail("native async does not support struct/enum values")
  }
  Expr::Unary{operator,operand} if operator=="-"||operator=="!"=>
   validate_expr(operand),
  Expr::Binary{operator,left,right}=>{
   if !matches!(operator.as_str(),
    "+"|"-"|"*"|"/"|"%"|"=="|"!="|"<"|"<="|">"|">="|
    "&&"|"||"|"="|"+="|"-="|"*="|"/="|"%="){
    return fail("unsupported async scalar binary operation");
   }
   validate_expr(left)?;validate_expr(right)
  }
  _=>fail("native async bootstrap rejects nested await, direct calls and field references"),
 }
}
fn validate_plan(plan:&ContinuationPlan)->Result<()>{
 if plan.states.len()>4096||plan.slots.len()>4096{
  return fail("native async frame exceeds 4096 states/slots");
 }
 for state in &plan.states{
  for statement in &state.statements{
   match statement{
    Statement::Let{value,..}|Statement::Expr(value)=>validate_expr(value)?,
    Statement::Return(Some(value))=>validate_expr(value)?,
    Statement::Return(None)=>{},
    Statement::For{..}=>return fail("for traversal is not supported by the native async profile"),
    _=>return fail("native async bootstrap rejects nested blocks, loops and conditions"),
   }
  }
  if let Some(wait)=&state.wait{
   if wait.arguments.len()>64||wait.callee.len()>256{
    return fail("await call name or arity exceeds native guest limits");
   }
   for argument in &wait.arguments{validate_expr(argument)?;}
  }
 }
 Ok(())
}
fn symbol(name:&str)->Result<()>{
 if name.is_empty()||!name.bytes().all(|ch|
  ch.is_ascii_alphanumeric()||ch==b'_'){
  return fail("async guest name must be ASCII identifier");
 }
 Ok(())
}
pub fn generate(
 program:&Program,original_source:&str,qualified:&str,version:u32,root:&Path
)->Result<Generated>{
 generate_named(program,original_source,"<source>",qualified,version,root)
}
pub fn generate_named(
 program:&Program,original_source:&str,file:&str,qualified:&str,version:u32,root:&Path
)->Result<Generated>{
 generate_baseline(program,original_source,file,qualified,version,root,false)
}
fn generate_baseline(
 program:&Program,original_source:&str,file:&str,qualified:&str,
 version:u32,root:&Path,compiled_only:bool
)->Result<Generated>{
 if !program.types.is_empty(){return fail("native async does not support struct/enum declarations");}
 if version==0{return fail("async guest schema version must be nonzero");}
 let (owner,name)=match qualified.split_once('.') {
  Some((actor,handler))=>(Some(actor),handler),
  None=>(None,qualified),
 };
 symbol(name)?;
 if let Some(owner)=owner{symbol(owner)?;}
 let function:Option<&Function>=match owner{
  Some(actor)=>program.items.iter().find_map(|item|match item{
   Item::Actor(a) if a.name==actor=>
    a.handlers.iter().find(|f|f.name==name),
   _=>None,
  }),
  None=>program.items.iter().find_map(|item|match item{
   Item::Function(f) if f.name==name=>Some(f),
   _=>None,
  }),
 };
 let function=function.ok_or_else(||
  Error(format!("async function or Actor handler {qualified} not found")))?;
 let plan=lower(function).map_err(|e|Error(e.0))?;
 // The legacy embedded PlanMachine interpreter cannot execute nested
 // match/if statements. Direct Rust and LLVM codegen consume verified
 // typed async MIR and may lower finite non-suspending match branches.
 // Never claim interpreter compatibility for compiled-only statements.
 if !compiled_only{validate_plan(&plan)?;}
 let _typed_mir=lower_typed_mir(&plan).map_err(|e|Error(e.0))?;
 let mut hash=Sha256::new();
 if owner.is_some(){hash.update(b"ucell.Actor.type_id.v1\0");}
 else{hash.update(b"ucell.AsyncFunction.type_id.v1\0");}
 hash.update(program.module.as_deref().unwrap_or("").as_bytes());
 hash.update(b"\0");
 hash.update(owner.unwrap_or(name).as_bytes());
 let digest:[u8;32]=hash.finalize().into();
 let type_id=u128::from_le_bytes(digest[..16].try_into().expect("sha256 digest"));
 let mut source=String::new();
 writeln!(&mut source,"const CER_SOURCE:&str = {:?};",original_source).unwrap();
 writeln!(&mut source,"const CER_FILE:&str = {:?};",file).unwrap();
 writeln!(&mut source,"const OWNER:&str = {:?};",owner.unwrap_or("")).unwrap();
 writeln!(&mut source,"const FUNCTION:&str = {:?};",name).unwrap();
 writeln!(&mut source,"const TYPE_ID:u128 = {type_id}u128;").unwrap();
 writeln!(&mut source,"const SCHEMA_VERSION:u32 = {version};").unwrap();
 source.push_str(NATIVE_TEMPLATE);
 let package=format!("ucell_async_{}",qualified.replace('.',"_").to_ascii_lowercase());
 let dependency=|name:&str|{
  root.join("src").join(name).to_string_lossy().to_string()
 };
 let cargo_toml=format!(
  "[package]\nname={package:?}\nversion=\"0.0.1\"\nedition=\"2021\"\n\n[lib]\ncrate-type=[\"cdylib\"]\n\n[workspace]\n\n[dependencies]\nucell-abi={{path={:?}}}\nucell-schema={{path={:?}}}\nucell-coro={{path={:?}}}\nucell-native-async={{path={:?}}}\nucell-async-vm={{path={:?}}}\nucellc-parser={{path={:?}}}\nucellc-continuation={{path={:?}}}\n",
  dependency("ucell-abi"),dependency("ucell-schema"),
  dependency("ucell-coro"),dependency("ucell-native-async"),
  dependency("ucell-async-vm"),dependency("ucellc-parser"),
  dependency("ucellc-continuation")
 );
 let description=format!(
  "qualified={qualified}\ntype_id={type_id}\nschema_version={version}\nprofile=experimental AOT-packaged interpreter\ninitial_frame=ucell_schema::Record {{1: U64(instance), 2: Array(args)}}\n"
 );
 Ok(Generated{source,cargo_toml,description,actor_type_id:type_id})
}
/// Emit the actual direct LLVM scalar execution core, then wrap it in the
/// separately compiled Rust GuestAsyncV1 serialization/C ABI bridge.
/// Unlike the Rust direct backend, all scalar expressions run in native
/// machine code generated from LLVM IR. This is an experimental profile.
pub fn generate_llvm_guest(
 program:&Program,qualified:&str,version:u32,root:&Path
)->Result<llvm_guest::LlvmGuest>{
 let baseline=generate_direct(program,qualified,version,root)?;
 let (owner,name)=match qualified.split_once('.'){
  Some((actor,name))=>(Some(actor),name),
  None=>(None,qualified),
 };
 let function=match owner{
  Some(actor)=>program.items.iter().find_map(|item|match item{
   Item::Actor(a) if a.name==actor=>a.handlers.iter().find(|f|f.name==name),
   _=>None,
  }),
  None=>program.items.iter().find_map(|item|match item{
   Item::Function(f) if f.name==name=>Some(f),
   _=>None,
  }),
 }.ok_or_else(||Error(format!("unknown async entry {qualified}")))?;
 let mir=ucellc_async_mir::lower(function).map_err(|e|Error(e.0))?;
 llvm_guest::generate(&mir,baseline.actor_type_id,version,qualified,root)
}
/// Compile supported scalar continuation MIR directly into a Rust native
/// state machine (no AST interpreter or parser in the resulting guest).
/// The final LLVM native backend will consume the same typed MIR.
pub fn generate_direct(
 program:&Program,qualified:&str,version:u32,root:&Path
)->Result<Generated>{
 let baseline=generate_baseline(program,"","<source>",qualified,version,root,true)?;
 let (owner,name)=match qualified.split_once('.'){
  Some((owner,name))=>(Some(owner),name),
  None=>(None,qualified),
 };
 let function=match owner{
  Some(actor)=>program.items.iter().find_map(|item|match item{
   Item::Actor(a) if a.name==actor=>a.handlers.iter().find(|f|f.name==name),
   _=>None,
  }),
  None=>program.items.iter().find_map(|item|match item{
   Item::Function(f) if f.name==name=>Some(f),
   _=>None,
  }),
 }.ok_or_else(||Error(format!("unknown async function {qualified}")))?;
 let mir=ucellc_async_mir::lower(function).map_err(|e|Error(e.0))?;
 direct::generate(&mir,baseline.actor_type_id,version,qualified,root)
}
const NATIVE_TEMPLATE:&str=r###"
// GENERATED experimental native async Guest extension.
use std::collections::BTreeMap;
use std::ffi::c_void;
use std::sync::{Arc,OnceLock};
use std::panic::{catch_unwind,AssertUnwindSafe};
use ucell_abi::{
 ActorHandle,ByteSpan,MutableByteSpan,GuestStatus,GuestV1,GuestAsyncV1,
 NativeAsyncEvent,NativeAsyncOutcome,
 UCELL_ABI_MAGIC,UCELL_ABI_MAJOR,UCELL_ABI_MINOR,
 UCELL_ASYNC_MAGIC,UCELL_ASYNC_MAJOR,UCELL_ASYNC_MINOR,
 ASYNC_EVENT_START,ASYNC_EVENT_CONTINUE,ASYNC_EVENT_REPLY,
 ASYNC_EVENT_TIMEOUT,ASYNC_EVENT_CANCEL,
 ASYNC_STEP_YIELD,ASYNC_STEP_WAITING,ASYNC_STEP_COMPLETE,ASYNC_STEP_FAILED,
};
use ucell_schema::{Value,decode,encode,MAX_BYTES};
use ucell_coro::{Continuation,Event,Budget,Step};
use ucell_async_vm::PlanMachine;
use ucellc_continuation::{ContinuationPlan,lower};
use ucellc_parser::{parse_source,Item,SourceContext};
fn compiled_plan()->Arc<ContinuationPlan>{
 static PLAN:OnceLock<Arc<ContinuationPlan>>=OnceLock::new();
 Arc::clone(PLAN.get_or_init(||{
  let context=SourceContext{file:CER_FILE,synthetic_prefix_bytes:0,snippet:false};
  let (ast,_)=parse_source(CER_SOURCE,context,&[],&Default::default()).expect("original checked .cer source");
  let function=ast.items.iter().find_map(|item|match item{
   Item::Function(f) if OWNER.is_empty()&&f.name==FUNCTION=>Some(f),
   Item::Actor(actor) if actor.name==OWNER=>
    actor.handlers.iter().find(|f|f.name==FUNCTION),
   _=>None,
  }).expect("compiled async function");
  Arc::new(lower(function).expect("compile-verified async plan"))
 }))
}
fn input(span:ByteSpan)->Result<Vec<u8>,String>{
 if span.len==0{return Ok(Vec::new());}
 if span.ptr.is_null()||span.len>MAX_BYTES{
  return Err("invalid native input span".into());
 }
 Ok(unsafe{std::slice::from_raw_parts(span.ptr,span.len).to_vec()})
}
fn write(
 frame:Vec<u8>,effect:Vec<u8>,reply:Vec<u8>,
 frame_ptr:*mut MutableByteSpan,effect_ptr:*mut MutableByteSpan,
 reply_ptr:*mut MutableByteSpan,outcome:*mut NativeAsyncOutcome,
 step:u32,request_id:u64
)->i32{
 if frame_ptr.is_null()||effect_ptr.is_null()||reply_ptr.is_null()||outcome.is_null(){
  return GuestStatus::Invalid as i32;
 }
 let outputs=[(frame_ptr,&frame),(effect_ptr,&effect),(reply_ptr,&reply)];
 for (ptr,bytes) in outputs{unsafe{(*ptr).written=bytes.len();}}
 if outputs.iter().any(|(ptr,bytes)|unsafe{(**ptr).capacity<bytes.len()}){
  return GuestStatus::BufferTooSmall as i32;
 }
 for (ptr,bytes) in outputs{
  if bytes.is_empty(){continue;}
  let dst=unsafe{(*ptr).ptr};
  if dst.is_null(){return GuestStatus::Invalid as i32;}
  unsafe{std::ptr::copy_nonoverlapping(bytes.as_ptr(),dst,bytes.len());}
 }
 unsafe{*outcome=NativeAsyncOutcome{kind:step,reserved:0,request_id};}
 GuestStatus::Ok as i32
}
fn invoke(frame:ByteSpan,event:NativeAsyncEvent)
 ->Result<(Vec<u8>,Vec<u8>,Vec<u8>,u32,u64),String>{
 if event.reserved!=0{return Err("invalid native event flags".into());}
 let source=input(frame)?;
 let plan=compiled_plan();
 let (mut machine,outbox)=if event.kind==ASYNC_EVENT_START{
  if event.request_id!=0{return Err("Start cannot carry a request ID".into());}
  let initial=decode(&source).map_err(|e|format!("invalid start frame: {e:?}"))?;
  let Value::Record(fields)=initial else{return Err("start frame must be a Record".into());};
  if fields.len()!=2{return Err("invalid start frame keys".into());}
  let Some(Value::U64(id))=fields.get(&1) else{return Err("missing instance".into());};
  let Some(Value::Array(args))=fields.get(&2) else{return Err("missing arguments".into());};
  let instance=u32::try_from(*id).map_err(|_|"instance out of range")?;
  PlanMachine::new(plan,instance,args.clone())?
 }else{
  PlanMachine::restore(plan,&source)?
 };
 let event=match event.kind{
  ASYNC_EVENT_START=>Event::Start,
  ASYNC_EVENT_CONTINUE=>Event::Continue,
  ASYNC_EVENT_REPLY=>Event::Reply{
   request_id:event.request_id,body:input(event.payload)?
  },
  ASYNC_EVENT_TIMEOUT=>Event::Timeout{request_id:event.request_id},
  ASYNC_EVENT_CANCEL=>Event::Cancel,
  _=>return Err("unsupported native async event".into()),
 };
 let step=machine.resume(event,&mut Budget::new(4096));
 match step{
  Step::Yield=>Ok((machine.snapshot()?,vec![],vec![],ASYNC_STEP_YIELD,0)),
  Step::Waiting{request_id}=>{
   let Some(request)=outbox.take() else{return Err("await effect missing".into());};
   if request_id!=request.request_id{return Err("correlation mismatch".into());}
   let payload=ucell_native_async::effect_payload(&request.callee,request.arguments)?;
   Ok((machine.snapshot()?,payload,vec![],ASYNC_STEP_WAITING,request_id))
  }
  Step::Complete(value)=>Ok((vec![],vec![],value,ASYNC_STEP_COMPLETE,0)),
  Step::Failed(_)=>Ok((vec![],vec![],vec![],ASYNC_STEP_FAILED,0)),
 }
}
unsafe extern "C" fn guest_resume(
 _context:*mut c_void,_actor:ActorHandle,frame:ByteSpan,event:NativeAsyncEvent,
 frame_out:*mut MutableByteSpan,effect_out:*mut MutableByteSpan,
 result_out:*mut MutableByteSpan,outcome:*mut NativeAsyncOutcome
)->i32{
 catch_unwind(AssertUnwindSafe(||{
  let Ok((next,effect,result,step,request_id))=invoke(frame,event) else{
   return GuestStatus::Invalid as i32;
  };
  write(next,effect,result,frame_out,effect_out,result_out,outcome,step,request_id)
 })).unwrap_or(GuestStatus::Failed as i32)
}
unsafe extern "C" fn reject_sync(
 _context:*mut c_void,_actor:ActorHandle,_state:ByteSpan,_message:ByteSpan,
 _next:*mut MutableByteSpan,_reply:*mut MutableByteSpan
)->i32{GuestStatus::Invalid as i32}
struct SyncTable(GuestV1);
unsafe impl Sync for SyncTable {}
static SYNC:SyncTable=SyncTable(GuestV1{
 magic:UCELL_ABI_MAGIC,abi_major:UCELL_ABI_MAJOR,abi_minor:UCELL_ABI_MINOR,
 state_schema:SCHEMA_VERSION,reserved:0,
 state_type_lo:TYPE_ID as u64,state_type_hi:(TYPE_ID>>64) as u64,
 context:std::ptr::null_mut(),handle:Some(reject_sync),migrate:None,
});
struct AsyncTable(GuestAsyncV1);
unsafe impl Sync for AsyncTable {}
static ASYNC:AsyncTable=AsyncTable(GuestAsyncV1{
 magic:UCELL_ASYNC_MAGIC,abi_major:UCELL_ASYNC_MAJOR,abi_minor:UCELL_ASYNC_MINOR,
 state_schema:SCHEMA_VERSION,reserved:0,
 state_type_lo:TYPE_ID as u64,state_type_hi:(TYPE_ID>>64) as u64,
 context:std::ptr::null_mut(),resume:Some(guest_resume),
});
#[no_mangle]
pub extern "C" fn ucell_guest_v1()->*const GuestV1{&SYNC.0}
#[no_mangle]
pub extern "C" fn ucell_guest_async_v1()->*const GuestAsyncV1{&ASYNC.0}
"###;
#[cfg(test)]
mod tests{
 use super::*;
 use ucellc_parser::parse;
 #[test]
 fn native_async_backends_reject_user_type_declarations(){
  let source="struct Point{x:i64} actor Work{state{count:i64=0} async Run()->i64{return 1;}}";
  let program=parse(source).unwrap();
  let root=Path::new("/tmp/ucell");
  for result in [
   generate(&program,source,"Work.Run",1,root).map(|_|()),
   generate_direct(&program,"Work.Run",1,root).map(|_|()),
   generate_llvm_guest(&program,"Work.Run",1,root).map(|_|()),
   actor_llvm::generate(&program,"Work","Run",1,root).map(|_|()),
  ]{
   let error=match result{
    Err(error)=>error,
    Ok(_)=>panic!("async aggregate profile must be rejected"),
   };
   assert!(error.0.contains("struct/enum declarations"),"{error:?}");
  }
 }
 #[test]
 fn native_async_backends_reject_array_and_slice_expressions(){
  for expression in ["[1][0]","[1][..]","\"abc\"[0..1]"]{
   let source=format!("async fn Work()->i64{{return {expression};}}");
   let program=parse(&source).unwrap();
   let root=Path::new("/tmp/ucell");
   for result in [
    generate(&program,&source,"Work",1,root).map(|_|()),
    generate_direct(&program,"Work",1,root).map(|_|()),
    generate_llvm_guest(&program,"Work",1,root).map(|_|()),
   ]{
    let error=result.expect_err("new native async sequence profile must be rejected");
    assert!(error.0.contains("array/")||error.0.contains("slicing"),"{error:?}");
   }
  }
 }
 #[test]
 fn finite_match_is_supported_by_direct_and_llvm_but_not_legacy_interpreter(){
  let source="async fn Work(flag:bool)->i64 { n:i64=1; case flag of true -> begin n+=2; end; false -> begin n+=3; end end r:i64=await fetch(n); case r of 0 -> begin n+=10; end; _ -> begin n+=r; end end return n; }";
  let program=parse(source).unwrap();
  let root=Path::new("/tmp/ucell");
  assert!(generate(&program,source,"Work",1,root).is_err());
  let direct=generate_direct(&program,"Work",1,root).unwrap();
  assert!(direct.source.contains("ucell_guest_async_v1"));
  let llvm=generate_llvm_guest(&program,"Work",1,root).unwrap();
  assert!(llvm.llvm_ir.contains("br i1"));
 }
 #[test]
 fn generates_async_guest_abi_exports(){
  let source="module m; async fn Work(n:i64)->i64 { a:i64=await twice(n); return a; }";
  let program=parse(source).unwrap();
  let out=generate(&program,source,"Work",1,Path::new("/workspace")).unwrap();
  assert!(out.source.contains("ucell_guest_async_v1"));
  assert!(out.source.contains("PlanMachine::restore"));
  assert!(out.cargo_toml.contains("ucell-native-async"));
 }
}
