//! Direct Rust scalar state-machine emission from typed async MIR.
//! Unlike the AOT-packaged interpreter this Guest contains no parser,
//! original source, PlanMachine or AST dispatch. Each resume state is
//! compiled into a statically generated native match arm.
use std::fmt::Write;
use std::path::Path;
use ucellc_async_mir::{Action,Exit,Expression,FunctionMir,TypedExpr};
use ucellc_continuation::FrameType;
use sha2::{Digest,Sha256};
use crate::{Error,Generated};

type Result<T>=std::result::Result<T,Error>;
fn type_name(t:FrameType)->&'static str{
 match t{FrameType::I64=>"I64",FrameType::U64=>"U64",
  FrameType::Bool=>"Bool",FrameType::String=>"Text"}
}
fn rust_ty(t:FrameType)->&'static str{
 match t{FrameType::I64=>"i64",FrameType::U64=>"u64",
  FrameType::Bool=>"bool",FrameType::String=>"String"}
}
fn slot_get(t:FrameType,id:u32)->String{
 format!("{}(&slots,{id})?",if t==FrameType::String{"slot_text".to_string()}else{format!("slot_{}",rust_ty(t))})
}
/// Determine static types for nested expression operands using the slot
/// table. The compiler MIR validates types; codegen never guesses a type
/// from the first runtime Value.
fn typed_expr(ir:&TypedExpr,slots:&[(u32,String,FrameType,u32)])->Result<String>{
 fn infer(e:&Expression,slots:&[(u32,String,FrameType,u32)])->Result<FrameType>{
  match e{
   Expression::I64(_)=>Ok(FrameType::I64),
   Expression::U64(_)=>Ok(FrameType::U64),
   Expression::Bool(_)=>Ok(FrameType::Bool),
   Expression::Text(_)=>Ok(FrameType::String),
   Expression::Slot(id)=>slots.iter().find(|s|s.0==*id).map(|s|s.2)
    .ok_or_else(||Error(format!("unknown native frame slot {id}"))),
   Expression::Unary{operator,operand}=>{
    if operator=="!"{Ok(FrameType::Bool)}else{infer(operand,slots)}
   }
   Expression::Binary{operator,left,..}=>{
    if matches!(operator.as_str(),"=="|"!="|"<"|"<="|">"|">="|"&&"|"||"){
     Ok(FrameType::Bool)
    }else{infer(left,slots)}
   }
  }
 }
 fn lower(e:&Expression,slots:&[(u32,String,FrameType,u32)])->Result<String>{
  match e{
   Expression::I64(n)=>Ok(format!("{n}i64")),
   Expression::U64(n)=>Ok(format!("{n}u64")),
   Expression::Bool(v)=>Ok(v.to_string()),
   Expression::Text(v)=>Ok(format!("{v:?}.to_owned()")),
   Expression::Slot(id)=>{
    let ty=infer(e,slots)?;
    Ok(slot_get(ty,*id))
   }
   Expression::Unary{operator,operand}=>{
    let input=lower(operand,slots)?;
    match operator.as_str(){
     "!"=>Ok(format!("!({input})")),
     "-"=>Ok(format!("({input}).checked_neg().ok_or_else(||\"i64 negation overflow\".to_string())?")),
     _=>Err(Error("unsupported compiled async unary".into()))
    }
   }
   Expression::Binary{operator,left,right}=>{
    let l=lower(left,slots)?;
    let r=lower(right,slots)?;
    match operator.as_str(){
     "+"|"-"|"*"|"/"|"%"=>{
      let operation=match operator.as_str(){
       "+"=>"checked_add","-"=>"checked_sub","*"=>"checked_mul",
       "/"=>"checked_div",_=>"checked_rem",
      };
      Ok(format!("({l}).{operation}({r}).ok_or_else(||\"checked arithmetic failed\".to_string())?"))
     }
     "=="|"!="|"<"|"<="|">"|">="|"&&"|"||"=>
      Ok(format!("({l}) {operator} ({r})")),
     _=>Err(Error("unknown async operator".into())),
    }
   }
  }
 }
 let actual=infer(&ir.expression,slots)?;
 if actual!=ir.ty{return Err(Error("typed MIR result expression type mismatch".into()));}
 lower(&ir.expression,slots)
}
fn value_expr(ir:&TypedExpr,slots:&[(u32,String,FrameType,u32)])->Result<String>{
 let scalar=typed_expr(ir,slots)?;
 Ok(format!("Value::{}({scalar})",type_name(ir.ty)))
}
fn is_slot(value:&str)->bool{
 !value.is_empty()&&value.bytes().all(|b|b.is_ascii_alphanumeric()||b==b'_')
}
fn emit_action(
 code:&mut String,action:&Action,slots:&[(u32,String,FrameType,u32)],
 depth:usize
)->Result<()>{
 if depth>32{return Err(Error("native conditional nesting exceeds 32".into()));}
 match action{
  Action::Assign{slot,value}=>{
   let val=value_expr(value,slots)?;
   writeln!(code,"slots.insert({slot},{val});").unwrap();
  }
  Action::Return(Some(value))=>{
   let val=value_expr(value,slots)?;
   writeln!(code,"return Ok(Outcome::complete(encode(&{val}).map_err(|e|format!(\"{{e:?}}\"))?));").unwrap();
  }
  Action::Return(None)=>{
   code.push_str("return Ok(Outcome::complete(encode(&Value::Null).map_err(|e|format!(\"{e:?}\"))?));\n");
  }
  Action::Conditional{condition,when_true,when_false}=>{
   let cond=typed_expr(condition,slots)?;
   writeln!(code,"if {cond} {{").unwrap();
   for item in when_true{emit_action(code,item,slots,depth+1)?;}
   code.push_str("} else {\n");
   for item in when_false{emit_action(code,item,slots,depth+1)?;}
   code.push_str("}\n");
  }
 }
 Ok(())
}
pub fn generate(
 mir:&FunctionMir,type_id:u128,version:u32,qualified:&str,root:&Path
)->Result<Generated>{
 ucellc_async_mir::verify(mir).map_err(|e|Error(e.0))?;
 if version==0||type_id==0{return Err(Error("invalid native async identity".into()));}
 if mir.states.len()>256||mir.slots.len()>256{
  return Err(Error("direct native backend supports <=256 states/slots".into()));
 }
 let mut code=String::new();
 let plan=ucellc_async_mir::fingerprint(mir).map_err(|e|Error(e.0))?;
 // Domain-separate this native frame layout from both LLVM and the
 // interpreter, but bind the SAME source-plan, Actor/schema and symbol.
 let mut digest=Sha256::new();
 digest.update(b"UCELL-DIRECT-GUEST-FRAME-v2\0");
 digest.update(plan);
 digest.update(type_id.to_le_bytes());
 digest.update(version.to_le_bytes());
 let symbol=qualified.as_bytes();
 let len=u32::try_from(symbol.len())
  .map_err(|_|Error("qualified async function name too long".into()))?;
 digest.update(len.to_le_bytes());
 digest.update(symbol);
 let identity:[u8;32]=digest.finalize().into();
 writeln!(code,"const FRAME_ID:[u8;32]={identity:?};").unwrap();
 writeln!(code,"const TYPE_ID:u128={type_id}u128;").unwrap();
 writeln!(code,"const SCHEMA_VERSION:u32={version};").unwrap();
 code.push_str(DIRECT_PREAMBLE);
 // Every restored frame slot is checked before code execution to avoid
 // reinterpreting arbitrary Value types or importing a future local.
 code.push_str("fn check_slots(state:u32,slots:&BTreeMap<u32,Value>)->Result<(),String>{\n");
 code.push_str("for (id,value) in slots { let valid=match *id {\n");
 for (id,_,ty,introduced) in &mir.slots{
  writeln!(code,"{id}=>state>={introduced}&&matches!(value,Value::{}(_)),",type_name(*ty)).unwrap();
 }
 code.push_str("_=>false}; if !valid{return Err(\"invalid typed frame slot\".into());} }\n");
 for (id,_,_,_) in mir.slots.iter().take(mir.parameter_count){
  writeln!(code,"if !slots.contains_key(&{id}){{return Err(\"missing frame argument\".into());}}").unwrap();
 }
 code.push_str("Ok(())}\n");
 code.push_str("fn resume_frame(frame:ByteSpan,event:NativeAsyncEvent)->Result<Outcome,String>{\n");
 code.push_str("if event.reserved!=0{return Err(\"invalid async event flags\".into());}\n");
 code.push_str("let (instance,state,mut slots)=if event.kind==ASYNC_EVENT_START {\n");
 code.push_str("if event.request_id!=0{return Err(\"Start may not include request ID\".into());}\n");
 code.push_str("let initial=decode(&input(frame)?) .map_err(|e|format!(\"invalid start frame: {e:?}\"))?;\n");
 code.push_str("let Value::Record(record)=initial else{return Err(\"start frame must be Record\".into());};\n");
 code.push_str("if record.len()!=2{return Err(\"invalid start frame fields\".into());}\n");
 code.push_str("let Some(Value::U64(instance))=record.get(&1) else{return Err(\"missing invocation ID\".into());};\n");
 code.push_str("let instance=u32::try_from(*instance).map_err(|_|\"invalid invocation ID\")?;\n");
 code.push_str("if instance==0{return Err(\"zero invocation ID\".into());}\n");
 code.push_str("let Some(Value::Array(args))=record.get(&2) else{return Err(\"missing arguments\".into());};\n");
 writeln!(code,"if args.len()!={}{{return Err(\"wrong async parameter count\".into());}}",mir.parameter_count).unwrap();
 code.push_str("let mut slots=BTreeMap::new();\n");
 for (i,(id,_,ty,_)) in mir.slots.iter().take(mir.parameter_count).enumerate(){
  writeln!(code,"let arg=args[{i}].clone(); if !matches!(arg,Value::{}(_)){{return Err(\"wrong async parameter type\".into());}} slots.insert({id},arg);",type_name(*ty)).unwrap();
 }
 code.push_str("(instance,0u32,slots)\n} else if event.kind==ASYNC_EVENT_REPLY || event.kind==ASYNC_EVENT_TIMEOUT {\n");
 code.push_str("let saved=decode(&input(frame)?).map_err(|e|format!(\"invalid stored frame: {e:?}\"))?;\n");
 code.push_str("let Value::Record(record)=saved else{return Err(\"stored frame must be Record\".into());};\n");
 code.push_str("if record.len()!=5{return Err(\"wrong stored frame layout\".into());}\n");
 code.push_str("if record.get(&5)!=Some(&Value::Bytes(FRAME_ID.to_vec())){return Err(\"native frame plan fingerprint mismatch\".into());}\n");
 code.push_str("let Some(Value::U64(instance))=record.get(&1) else{return Err(\"no stored instance\".into());};\n");
 code.push_str("let Some(Value::U64(state))=record.get(&2) else{return Err(\"no stored state\".into());};\n");
 code.push_str("let Some(Value::Record(slots))=record.get(&3) else{return Err(\"no stored locals\".into());};\n");
 code.push_str("let Some(Value::U64(pending))=record.get(&4) else{return Err(\"no pending request\".into());};\n");
 code.push_str("let instance=u32::try_from(*instance).map_err(|_|\"invalid stored instance\")?;\n");
 code.push_str("let state=u32::try_from(*state).map_err(|_|\"invalid stored state\")?;\n");
 code.push_str("if instance==0||state==0||event.request_id==0{return Err(\"invalid pending request identity\".into());}\n");
 code.push_str("let expected=match state {\n");
 for (i,state) in mir.states.iter().enumerate(){
  if i==0{continue;}
  if let Exit::Await{request_ordinal,..}=&mir.states[i-1].exit{
   writeln!(code,"{}=>((instance as u64)<<32)|{}u64,",state.id,request_ordinal).unwrap();
  }
 }
 code.push_str("_=>return Err(\"state is not an await resume target\".into()),};\n");
 code.push_str("if *pending!=expected||event.request_id!=expected{return Err(\"await correlation mismatch\".into());}\n");
 code.push_str("check_slots(state,slots)?;\n");
 code.push_str("if event.kind==ASYNC_EVENT_TIMEOUT{return Ok(Outcome::failed());}\n");
 code.push_str("let reply=decode(&input(event.payload)?).map_err(|e|format!(\"invalid async reply: {e:?}\"))?;\n");
 code.push_str("let mut slots=slots.clone();\nmatch state {\n");
 for state in mir.states.iter().skip(1){
  if let Some(id)=state.resume_slot{
   let ty=mir.slots.iter().find(|x|x.0==id).ok_or_else(||Error("unknown resume slot".into()))?.2;
   writeln!(code,"{}=>{{if !matches!(reply,Value::{}(_)){{return Err(\"await reply type mismatch\".into());}} slots.insert({id},reply);}},",state.id,type_name(ty)).unwrap();
  }else{
   writeln!(code,"{}=>{{}},",state.id).unwrap();
  }
 }
 code.push_str("_=>return Err(\"unknown resumed state\".into()),}\n(instance,state,slots)\n");
 code.push_str("}else if event.kind==ASYNC_EVENT_CANCEL{ return Ok(Outcome::failed()); }\n");
 code.push_str("else{return Err(\"unsupported native async event\".into());};\n");
 code.push_str("check_slots(state,&slots)?;\nmatch state {\n");
 for state in &mir.states{
  writeln!(code,"{}=>{{",state.id).unwrap();
  for action in &state.actions{
   emit_action(&mut code,action,&mir.slots,0)?;
  }
  match &state.exit{
   Exit::Await{callee,arguments,request_ordinal,next_state,..}=>{
    let args=arguments.iter().map(|arg|value_expr(arg,&mir.slots)).collect::<Result<Vec<_>>>()?;
    writeln!(code,"let request_id=((instance as u64)<<32)|{request_ordinal}u64;").unwrap();
    // Build the effect BEFORE the saved frame moves `slots`: await
    // arguments may still borrow frame slots through slot_* helpers.
    writeln!(code,"let effect=Value::Record(BTreeMap::from([(1,Value::Text({callee:?}.into())),(2,Value::Array(vec![{}]))]));",args.join(",")).unwrap();
    writeln!(code,"let next=Value::Record(BTreeMap::from([(1,Value::U64(instance as u64)),(2,Value::U64({next_state}u64)),(3,Value::Record(slots)),(4,Value::U64(request_id)),(5,Value::Bytes(FRAME_ID.to_vec()))]));").unwrap();
    code.push_str("return Ok(Outcome::waiting(encode(&next).map_err(|e|format!(\"{e:?}\"))?,encode(&effect).map_err(|e|format!(\"{e:?}\"))?,request_id));\n");
   }
   Exit::Complete=>{
    if !state.actions.iter().any(|a|matches!(a,Action::Return(_))){
     code.push_str("return Ok(Outcome::complete(encode(&Value::Null).map_err(|e|format!(\"{e:?}\"))?));\n");
    }
   }
  }
  code.push_str("},\n");
 }
 code.push_str("_=>Err(\"invalid native continuation state\".into()),\n}\n}\n");
 code.push_str(DIRECT_SUFFIX);
 let package=format!("ucell_direct_async_{}",qualified.to_ascii_lowercase().replace('.',"_"));
 if !is_slot(&package){return Err(Error("invalid generated native package".into()));}
 let dependency=|name:&str|root.join("src").join(name).to_string_lossy().to_string();
 let cargo_toml=format!(
  "[package]\nname={package:?}\nversion=\"0.0.1\"\nedition=\"2021\"\n\n[workspace]\n\n[lib]\ncrate-type=[\"cdylib\"]\n\n[dependencies]\nucell-abi={{path={:?}}}\nucell-schema={{path={:?}}}\n",
  dependency("ucell-abi"),dependency("ucell-schema")
 );
 Ok(Generated{source:code,cargo_toml,
  description:format!("qualified={qualified}\ntype_id={type_id}\nschema_version={version}\nprofile=compiled scalar Rust state machine; no AST interpreter\ninitial_frame=Record {{1:U64(instance),2:Array(args)}}\n"),
  actor_type_id:type_id})
}
const DIRECT_PREAMBLE:&str=r###"
use std::collections::BTreeMap;
use std::ffi::c_void;
use std::panic::{catch_unwind,AssertUnwindSafe};
use ucell_abi::{
 ActorHandle,ByteSpan,MutableByteSpan,NativeAsyncEvent,NativeAsyncOutcome,
 GuestV1,GuestAsyncV1,GuestStatus,UCELL_ABI_MAGIC,UCELL_ABI_MAJOR,
 UCELL_ABI_MINOR,UCELL_ASYNC_MAGIC,UCELL_ASYNC_MAJOR,UCELL_ASYNC_MINOR,
 ASYNC_EVENT_START,ASYNC_EVENT_REPLY,ASYNC_EVENT_TIMEOUT,
 ASYNC_EVENT_CANCEL,ASYNC_STEP_WAITING,ASYNC_STEP_COMPLETE,ASYNC_STEP_FAILED,
};
use ucell_schema::{Value,decode,encode,MAX_BYTES};
fn input(span:ByteSpan)->Result<Vec<u8>,String>{
 if span.len==0{return Ok(Vec::new());}
 if span.ptr.is_null()||span.len>MAX_BYTES{return Err("invalid guest input buffer".into());}
 Ok(unsafe{std::slice::from_raw_parts(span.ptr,span.len).to_vec()})
}
fn slot_i64(slots:&BTreeMap<u32,Value>,id:u32)->Result<i64,String>{
 match slots.get(&id){Some(Value::I64(v))=>Ok(*v),_=>Err("wrong i64 slot".into())}
}
fn slot_u64(slots:&BTreeMap<u32,Value>,id:u32)->Result<u64,String>{
 match slots.get(&id){Some(Value::U64(v))=>Ok(*v),_=>Err("wrong u64 slot".into())}
}
fn slot_bool(slots:&BTreeMap<u32,Value>,id:u32)->Result<bool,String>{
 match slots.get(&id){Some(Value::Bool(v))=>Ok(*v),_=>Err("wrong bool slot".into())}
}
fn slot_text(slots:&BTreeMap<u32,Value>,id:u32)->Result<String,String>{
 match slots.get(&id){Some(Value::Text(v))=>Ok(v.clone()),_=>Err("wrong text slot".into())}
}
struct Outcome{frame:Vec<u8>,effect:Vec<u8>,result:Vec<u8>,step:u32,request_id:u64}
impl Outcome{
 fn failed()->Self{Self{frame:vec![],effect:vec![],result:vec![],
  step:ASYNC_STEP_FAILED,request_id:0}}
 fn complete(result:Vec<u8>)->Self{Self{frame:vec![],effect:vec![],result,
  step:ASYNC_STEP_COMPLETE,request_id:0}}
 fn waiting(frame:Vec<u8>,effect:Vec<u8>,id:u64)->Self{Self{
  frame,effect,result:vec![],step:ASYNC_STEP_WAITING,request_id:id}}
}
"###;
const DIRECT_SUFFIX:&str=r###"
fn write(out:Outcome,frame:*mut MutableByteSpan,effect:*mut MutableByteSpan,
 result:*mut MutableByteSpan,step:*mut NativeAsyncOutcome)->i32{
 if frame.is_null()||effect.is_null()||result.is_null()||step.is_null(){
  return GuestStatus::Invalid as i32;
 }
 let output=[(frame,&out.frame),(effect,&out.effect),(result,&out.result)];
 for (ptr,bytes) in output{unsafe{(*ptr).written=bytes.len();}}
 if output.iter().any(|(ptr,bytes)|unsafe{(**ptr).capacity<bytes.len()}){
  return GuestStatus::BufferTooSmall as i32;
 }
 for (ptr,bytes) in output{
  if bytes.is_empty(){continue;}
  let dst=unsafe{(*ptr).ptr};
  if dst.is_null(){return GuestStatus::Invalid as i32;}
  unsafe{std::ptr::copy_nonoverlapping(bytes.as_ptr(),dst,bytes.len());}
 }
 unsafe{*step=NativeAsyncOutcome{kind:out.step,reserved:0,request_id:out.request_id};}
 GuestStatus::Ok as i32
}
unsafe extern "C" fn native_resume(
 _context:*mut c_void,_actor:ActorHandle,frame:ByteSpan,event:NativeAsyncEvent,
 frame_out:*mut MutableByteSpan,effect_out:*mut MutableByteSpan,
 result_out:*mut MutableByteSpan,outcome:*mut NativeAsyncOutcome
)->i32{
 catch_unwind(AssertUnwindSafe(||{
  match resume_frame(frame,event){
   Ok(result)=>write(result,frame_out,effect_out,result_out,outcome),
   Err(_)=>GuestStatus::Invalid as i32,
  }
 })).unwrap_or(GuestStatus::Failed as i32)
}
unsafe extern "C" fn reject_sync(
 _context:*mut c_void,_actor:ActorHandle,_state:ByteSpan,_message:ByteSpan,
 _next:*mut MutableByteSpan,_reply:*mut MutableByteSpan
)->i32{GuestStatus::Invalid as i32}
struct SafeSync(GuestV1);
unsafe impl Sync for SafeSync{}
static SYNC:SafeSync=SafeSync(GuestV1{
 magic:UCELL_ABI_MAGIC,abi_major:UCELL_ABI_MAJOR,abi_minor:UCELL_ABI_MINOR,
 state_schema:SCHEMA_VERSION,reserved:0,state_type_lo:TYPE_ID as u64,
 state_type_hi:(TYPE_ID>>64) as u64,context:std::ptr::null_mut(),
 handle:Some(reject_sync),migrate:None,
});
struct SafeAsync(GuestAsyncV1);
unsafe impl Sync for SafeAsync{}
static ASYNC:SafeAsync=SafeAsync(GuestAsyncV1{
 magic:UCELL_ASYNC_MAGIC,abi_major:UCELL_ASYNC_MAJOR,abi_minor:UCELL_ASYNC_MINOR,
 state_schema:SCHEMA_VERSION,reserved:0,state_type_lo:TYPE_ID as u64,
 state_type_hi:(TYPE_ID>>64) as u64,context:std::ptr::null_mut(),
 resume:Some(native_resume),
});
#[no_mangle]
pub extern "C" fn ucell_guest_v1()->*const GuestV1{&SYNC.0}
#[no_mangle]
pub extern "C" fn ucell_guest_async_v1()->*const GuestAsyncV1{&ASYNC.0}
"###;
#[cfg(test)]
mod tests{
 use super::*;
 use ucellc_async_mir::lower;
 use ucellc_parser::{parse,Item};
 #[test]
 fn direct_guest_frame_fingerprint_binds_type_schema_and_function(){
  let ast=parse("async fn Work(n:i64)->i64 { a:i64=await fetch(n); return a; }").unwrap();
  let Item::Function(f)=&ast.items[0] else{panic!();};
  let mir=lower(f).unwrap();
  fn id(g:&Generated)->String{
   g.source.lines().find(|x|x.starts_with("const FRAME_ID:"))
    .unwrap().to_owned()
  }
  let a=generate(&mir,100,1,"Some.Work",Path::new("/workspace")).unwrap();
  let b=generate(&mir,101,1,"Some.Work",Path::new("/workspace")).unwrap();
  let c=generate(&mir,100,2,"Some.Work",Path::new("/workspace")).unwrap();
  let d=generate(&mir,100,1,"Other.Work",Path::new("/workspace")).unwrap();
  assert_ne!(id(&a),id(&b));
  assert_ne!(id(&a),id(&c));
  assert_ne!(id(&a),id(&d));
 }
 #[test]
 fn native_direct_guest_emits_finite_if_else_across_await(){
  let ast=parse("async fn Work(n:i64)->i64 { x:i64=n; if n>0  -> begin  x+=1;  end;   _ -> begin  x-=1;  end end  a:i64=await fetch(x); return a; }").unwrap();
  let Item::Function(f)=&ast.items[0] else{panic!();};
  let result=generate(&lower(f).unwrap(),42,1,"Work",Path::new("/workspace")).unwrap();
  assert!(result.source.contains("if ("));
  assert!(result.source.contains("} else {"));
  assert!(result.source.contains("checked_add"));
  assert!(result.source.contains("slots.insert"));
 }
 #[test]
 fn emits_direct_native_machine_without_source_interpreter(){
  let ast=parse("async fn Work(n:u64)->u64 { a:u64=n+1; x:u64=await twice(a); return x; }").unwrap();
  let Item::Function(f)=&ast.items[0] else{panic!();};
  let ir=lower(f).unwrap();
  let out=generate(&ir,33,1,"Work",Path::new("/workspace")).unwrap();
  assert!(out.source.contains("match state"));
  assert!(out.source.contains("checked_add"));
  assert!(out.source.contains("ucell_guest_async_v1"));
  assert!(!out.source.contains("PlanMachine"));
  assert!(!out.source.contains("CER_SOURCE"));
 }
}
