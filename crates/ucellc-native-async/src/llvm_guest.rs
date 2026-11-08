//! Generates a self-contained Rust C-ABI bridge around LLVM-compiled
//! scalar async state-machine code. The LLVM IR performs the actual
//! instructions; the Rust Host shim owns canonical frame byte buffers,
//! correlation checks and typed effect/result marshaling.
use std::fmt::Write;
use std::path::Path;
use ucellc_async_mir::FunctionMir;
use ucellc_async_llvm::emit;
use ucellc_continuation::FrameType;
use sha2::{Digest,Sha256};
use crate::{Error,Generated};

fn ty(t:FrameType)->Result<&'static str,Error>{
 match t{
  FrameType::I64=>Ok("0"),
  FrameType::U64=>Ok("1"),
  FrameType::Bool=>Ok("2"),
  FrameType::String=>Err(Error("LLVM guest does not support String frames".into())),
 }
}
pub struct LlvmGuest{
 pub generated:Generated,
 pub llvm_ir:String,
 pub build_script:String,
}
pub fn generate(
 ir:&FunctionMir,type_id:u128,version:u32,qualified:&str,root:&Path
)->Result<LlvmGuest,Error>{
 if version==0||type_id==0{return Err(Error("invalid LLVM async guest identity".into()));}
 let module=emit(ir).map_err(|e|Error(e.0))?;
 let mut source=String::new();
 let plan_identity=ucellc_async_mir::fingerprint(ir).map_err(|e|Error(e.0))?;
 // A serialized native async frame is not portable between Actor types,
 // schema generations or differently qualified entry points even if the
 // scalar MIR happens to be identical. The signed CodeImage pin is still
 // independently mandatory for native code lifetime protection.
 let mut digest=Sha256::new();
 digest.update(b"UCELL-LLVM-GUEST-FRAME-v2\0");
 digest.update(plan_identity);
 digest.update(type_id.to_le_bytes());
 digest.update(version.to_le_bytes());
 let name=qualified.as_bytes();
 let name_length=u32::try_from(name.len())
  .map_err(|_|Error("LLVM native guest qualified name too long".into()))?;
 digest.update(name_length.to_le_bytes());
 digest.update(name);
 let identity:[u8;32]=digest.finalize().into();
 writeln!(source,"const TYPE_ID:u128={type_id}u128;").unwrap();
 writeln!(source,"const SCHEMA_VERSION:u32={version};").unwrap();
 writeln!(source,"const FRAME_ID:[u8;32]={identity:?};").unwrap();
 writeln!(source,"const SLOT_COUNT:usize={};",module.slots.len()).unwrap();
 writeln!(source,"const PARAM_COUNT:usize={};",ir.parameter_count).unwrap();
 // The complete, ordered slot map comes from the verified MIR. A native
 // guest must never infer type from dynamic Value payloads.
 source.push_str("const SLOTS:&[(u32,u32,u32)]=&[\n");
 for (id,_,kind,introduced) in &ir.slots{
  writeln!(source,"({id},{},{introduced}),",ty(*kind)?).unwrap();
 }
 source.push_str("];\n");
 source.push_str("const EFFECTS:&[EffectMeta]=&[\n");
 for effect in &module.effects{
  writeln!(source,
   "EffectMeta{{ordinal:{},state:{},next_state:{},callee:{:?},argument_types:&[{}],result_slot:{}}},",
   effect.ordinal,effect.state,effect.next_state,effect.callee,
   effect.arguments.iter().map(|t|ty(*t)).collect::<Result<Vec<_>,_>>()?.join(","),
   effect.result_slot.map(|n|format!("Some({n})")).unwrap_or_else(||"None".into())
  ).unwrap();
 }
 source.push_str("];\n");
 writeln!(source,"const RESULT_TYPE:Option<u32>={};",
  module.result.map(|r|format!("Some({})",ty(r).unwrap()))
   .unwrap_or_else(||"None".into())).unwrap();
 writeln!(source,"extern \"C\" {{\n #[link_name={:?}]\n fn run_scalar_machine(state:u32,slots:*mut u64,result:*mut u64,effects:*mut u64,next:*mut u32,ordinal:*mut u32,argc:*mut u32)->i32;\n}}",module.symbol).unwrap();
 source.push_str(BRIDGE_TEMPLATE);
 let package=format!("ucell_llvm_async_{}",qualified.to_ascii_lowercase().replace('.',"_"));
 if package.bytes().any(|x|!x.is_ascii_alphanumeric()&&x!=b'_'){
  return Err(Error("invalid LLVM generated package name".into()));
 }
 let dependency=|name:&str|root.join("crates").join(name).to_string_lossy().to_string();
 let manifest=format!(
  "[package]\nname={package:?}\nversion=\"0.0.1\"\nedition=\"2021\"\nbuild=\"build.rs\"\n\n[workspace]\n\n[lib]\ncrate-type=[\"cdylib\"]\n\n[dependencies]\nucell-abi={{path={:?}}}\nucell-schema={{path={:?}}}\n",
  dependency("ucell-abi"),dependency("ucell-schema")
 );
 let build_script=r###"
use std::{env,path::PathBuf,process::Command};
fn main(){
 println!("cargo:rerun-if-changed=machine.ll");
 println!("cargo:rerun-if-env-changed=UCELL_CLANG");
 let root=PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("manifest"));
 let out=PathBuf::from(env::var_os("OUT_DIR").expect("output"));
 let target=env::var("TARGET").expect("cargo compilation target");
 let is_windows=target.contains("-windows-");
 let extension=if is_windows{"obj"}else{"o"};
 let object=out.join(format!("machine.{extension}"));
 let compiler=env::var("UCELL_CLANG").unwrap_or_else(|_|"clang".into());
 let mut clang=Command::new(&compiler);
 clang.arg(format!("--target={target}")).arg("-O2");
 if !is_windows{clang.arg("-fPIC");}
 let status=clang.arg("-c").arg("-x").arg("ir")
  .arg(root.join("machine.ll")).arg("-o").arg(&object)
  .status().unwrap_or_else(|e|panic!("cannot launch LLVM clang {compiler}: {e}"));
 if !status.success(){panic!("clang failed to compile async machine.ll for {target}");}
 // Pass the object explicitly to the dynamic-library linker so that
 // the Rust ABI shim and LLVM body are guaranteed to belong to the same
 // CodeImage. Avoid generic link-arg which leaks into other crate targets.
 println!("cargo:rustc-link-arg-cdylib={}",object.display());
}
"###.to_string();
 Ok(LlvmGuest{
  generated:Generated{source,cargo_toml:manifest,
   description:format!("qualified={qualified}\ntype_id={type_id}\nschema_version={version}\nprofile=LLVM native async scalar state machine with canonical Rust C ABI bridge\ninitial_frame=Record {{1:U64(instance),2:Array(parameters)}}\n"),
   actor_type_id:type_id},
  llvm_ir:module.llvm_ir,build_script,
 })
}
// This bridge is generated per async FunctionMir and type ID. It does not
// contain the .cer AST, parser, PlanMachine or Rust scalar execution logic.
const BRIDGE_TEMPLATE:&str=r###"
use std::{collections::BTreeMap,ffi::c_void,panic::{catch_unwind,AssertUnwindSafe}};
use ucell_abi::{
 ActorHandle,ByteSpan,MutableByteSpan,NativeAsyncEvent,NativeAsyncOutcome,
 GuestStatus,GuestV1,GuestAsyncV1,
 UCELL_ABI_MAGIC,UCELL_ABI_MAJOR,UCELL_ABI_MINOR,
 UCELL_ASYNC_MAGIC,UCELL_ASYNC_MAJOR,UCELL_ASYNC_MINOR,
 ASYNC_EVENT_START,ASYNC_EVENT_REPLY,ASYNC_EVENT_TIMEOUT,
 ASYNC_EVENT_CANCEL,
 ASYNC_STEP_WAITING,ASYNC_STEP_COMPLETE,ASYNC_STEP_FAILED,
};
use ucell_schema::{Value,encode,decode,MAX_BYTES};
struct EffectMeta{
 ordinal:u32,state:u32,next_state:u32,callee:&'static str,
 argument_types:&'static [u32],result_slot:Option<u32>,
}
struct Outcome{frame:Vec<u8>,effect:Vec<u8>,reply:Vec<u8>,kind:u32,id:u64}
impl Outcome{
 fn failure()->Self{Self{frame:vec![],effect:vec![],reply:vec![],
  kind:ASYNC_STEP_FAILED,id:0}}
}
fn bytes(span:ByteSpan)->Result<Vec<u8>,String>{
 if span.len==0{return Ok(Vec::new());}
 if span.ptr.is_null()||span.len>MAX_BYTES{return Err("invalid guest buffer".into());}
 Ok(unsafe{std::slice::from_raw_parts(span.ptr,span.len).to_vec()})
}
fn word(value:&Value,kind:u32)->Result<u64,String>{
 match (kind,value){
  (0,Value::I64(n))=>Ok(*n as u64),
  (1,Value::U64(n))=>Ok(*n),
  (2,Value::Bool(n))=>Ok(u64::from(*n)),
  _=>Err("typed LLVM async argument/slot mismatch".into()),
 }
}
fn value(word:u64,kind:u32)->Result<Value,String>{
 match kind{
  0=>Ok(Value::I64(word as i64)),
  1=>Ok(Value::U64(word)),
  2 if word<=1=>Ok(Value::Bool(word==1)),
  2=>Err("noncanonical boolean output from LLVM guest".into()),
  _=>Err("invalid LLVM async kind".into()),
 }
}
fn slot_index(id:u32)->Result<usize,String>{
 SLOTS.iter().position(|entry|entry.0==id)
  .ok_or_else(||"unknown LLVM frame slot".into())
}
fn saved_slots(state:u32,fields:&BTreeMap<u32,Value>)->Result<Vec<u64>,String>{
 let mut words=vec![0u64;SLOT_COUNT];
 for (id,value) in fields{
  let i=slot_index(*id)?;
  let (_,kind,introduced)=SLOTS[i];
  if introduced>=state{return Err("saved frame contains a future/unborn slot".into());}
  words[i]=word(value,kind)?;
 }
 for i in 0..PARAM_COUNT{
  if !fields.contains_key(&SLOTS[i].0){return Err("missing LLVM frame argument".into());}
 }
 for (i,(id,_,introduced)) in SLOTS.iter().enumerate(){
  if *introduced<state && !fields.contains_key(id){
   return Err(format!("missing initialized slot index {i}"));
  }
 }
 Ok(words)
}
fn run(event:NativeAsyncEvent,frame:ByteSpan)->Result<Outcome,String>{
 if event.reserved!=0{return Err("invalid native event flags".into());}
 if event.kind==ASYNC_EVENT_CANCEL{return Ok(Outcome::failure());}
 let (instance,state,mut slots)=if event.kind==ASYNC_EVENT_START{
  if event.request_id!=0{return Err("start cannot carry correlation ID".into());}
  let value=decode(&bytes(frame)?).map_err(|e|format!("{e:?}"))?;
  let Value::Record(fields)=value else{return Err("start frame must be Record".into());};
  if fields.len()!=2{return Err("unexpected start frame field".into());}
  let Some(Value::U64(id))=fields.get(&1) else{return Err("invalid instance".into());};
  let instance=u32::try_from(*id).map_err(|_|"instance too large")?;
  if instance==0{return Err("zero instance".into());}
  let Some(Value::Array(arguments))=fields.get(&2) else{return Err("missing parameters".into());};
  if arguments.len()!=PARAM_COUNT{return Err("wrong number of parameters".into());}
  let mut slots=vec![0u64;SLOT_COUNT];
  for (index,argument) in arguments.iter().enumerate(){
   slots[index]=word(argument,SLOTS[index].1)?;
  }
  (instance,0u32,slots)
 }else if event.kind==ASYNC_EVENT_REPLY||event.kind==ASYNC_EVENT_TIMEOUT{
  let value=decode(&bytes(frame)?).map_err(|e|format!("{e:?}"))?;
  let Value::Record(fields)=value else{return Err("stored LLVM frame must be Record".into());};
  if fields.len()!=5||
   fields.get(&5)!=Some(&Value::Bytes(FRAME_ID.to_vec())){
   return Err("LLVM continuation version/frame mismatch".into());
  }
  let Some(Value::U64(instance))=fields.get(&1) else{return Err("missing instance".into());};
  let Some(Value::U64(state))=fields.get(&2) else{return Err("missing state".into());};
  let Some(Value::Record(locals))=fields.get(&3) else{return Err("missing slots".into());};
  let Some(Value::U64(pending))=fields.get(&4) else{return Err("missing pending ID".into());};
  let instance=u32::try_from(*instance).map_err(|_|"bad instance")?;
  let state=u32::try_from(*state).map_err(|_|"bad state")?;
  let effect=EFFECTS.iter().find(|e|e.next_state==state)
   .ok_or_else(||"unknown suspended LLVM state".to_string())?;
  let expected=((instance as u64)<<32)|(effect.ordinal as u64);
  if instance==0||*pending!=expected||event.request_id!=expected{
   return Err("LLVM async reply correlation mismatch".into());
  }
  let mut words=saved_slots(state,locals)?;
  if event.kind==ASYNC_EVENT_TIMEOUT{return Ok(Outcome::failure());}
  let reply=decode(&bytes(event.payload)?).map_err(|e|format!("{e:?}"))?;
  if let Some(destination)=effect.result_slot{
   let index=slot_index(destination)?;
   if SLOTS[index].2!=state{return Err("resume slot introduced in wrong state".into());}
   words[index]=word(&reply,SLOTS[index].1)?;
  }
  (instance,state,words)
 }else{return Err("unsupported LLVM async event".into());};
 let mut answer=0u64;
 let mut effects=[0u64;64];
 let mut next=0u32;
 let mut ordinal=0u32;
 let mut count=0u32;
 // SAFETY: the generated LLVM core uses the ABI declared in machine.ll;
 // all arrays are allocated and prevalidated, with a maximum effect arity
 // of 64 and exact expected slot count. The object is linked into this
 // signed CodeImage by Cargo's build.rs and does not own frame pointers.
 let step=unsafe{run_scalar_machine(state,slots.as_mut_ptr(),&mut answer,
  effects.as_mut_ptr(),&mut next,&mut ordinal,&mut count)};
 match step{
  1=>{
   let meta=EFFECTS.iter().find(|e|
    e.state==state&&e.ordinal==ordinal&&e.next_state==next
   ).ok_or_else(||"invalid LLVM effect transition".to_string())?;
   if count as usize!=meta.argument_types.len()||count>64{
    return Err("invalid LLVM effect argument count".into());
   }
   let mut arguments=Vec::new();
   for (i,kind) in meta.argument_types.iter().enumerate(){
    arguments.push(value(effects[i],*kind)?);
   }
   let mut saved=BTreeMap::new();
   for (i,(slot,kind,introduced)) in SLOTS.iter().enumerate(){
    if *introduced<next{
     saved.insert(*slot,value(slots[i],*kind)?);
    }
   }
   let id=((instance as u64)<<32)|(ordinal as u64);
   let frame=Value::Record(BTreeMap::from([
    (1,Value::U64(instance as u64)),(2,Value::U64(next as u64)),
    (3,Value::Record(saved)),(4,Value::U64(id)),
    (5,Value::Bytes(FRAME_ID.to_vec())),
   ]));
   let effect=Value::Record(BTreeMap::from([
    (1,Value::Text(meta.callee.into())),(2,Value::Array(arguments)),
   ]));
   Ok(Outcome{frame:encode(&frame).map_err(|e|format!("{e:?}"))?,
    effect:encode(&effect).map_err(|e|format!("{e:?}"))?,
    reply:Vec::new(),kind:ASYNC_STEP_WAITING,id})
  }
  2=>{
   let reply=match RESULT_TYPE{
    Some(kind)=>value(answer,kind)?,
    None=>Value::Null,
   };
   Ok(Outcome{frame:Vec::new(),effect:Vec::new(),
    reply:encode(&reply).map_err(|e|format!("{e:?}"))?,
    kind:ASYNC_STEP_COMPLETE,id:0})
  }
  -1|-2=>Ok(Outcome::failure()),
  _=>Err("invalid LLVM core step response".into()),
 }
}
// All C ABI output allocations are owned by the Host. Reject structural
// overlap before writing descriptors or payload bytes; copying into an
// overlapping output descriptor may otherwise mutate capacity metadata.
fn region(address:usize,len:usize)->Option<(usize,usize)>{
 address.checked_add(len).map(|end|(address,end))
}
fn overlaps(a:(usize,usize),b:(usize,usize))->bool{
 a.0<b.1&&b.0<a.1
}
fn publish(
 out:Outcome,frame:*mut MutableByteSpan,effect:*mut MutableByteSpan,
 reply:*mut MutableByteSpan,result:*mut NativeAsyncOutcome
)->i32{
 if frame.is_null()||effect.is_null()||reply.is_null()||result.is_null(){
  return GuestStatus::Invalid as i32;
 }
 let outputs=[(frame,&out.frame),(effect,&out.effect),(reply,&out.reply)];
 let descriptor_size=std::mem::size_of::<MutableByteSpan>();
 let result_size=std::mem::size_of::<NativeAsyncOutcome>();
 let descriptors=[
  region(frame as usize,descriptor_size),
  region(effect as usize,descriptor_size),
  region(reply as usize,descriptor_size),
  region(result as usize,result_size),
 ];
 if descriptors.iter().any(Option::is_none){return GuestStatus::Invalid as i32;}
 let regions=descriptors.map(Option::unwrap);
 for i in 0..regions.len(){
  for j in i+1..regions.len(){
   if overlaps(regions[i],regions[j]){return GuestStatus::Invalid as i32;}
  }
 }
 // Phase 1: publish required sizes without consuming the output table.
 // Every buffer is validated BEFORE the first byte is copied: even
 // malformed buffers must not produce partial guest-visible output.
 for &(ptr,bytes) in &outputs{
  unsafe{(*ptr).written=bytes.len();}
 }
 if outputs.iter().any(|&(ptr,bytes)|unsafe{(*ptr).capacity<bytes.len()}){
  return GuestStatus::BufferTooSmall as i32;
 }
 if outputs.iter().any(|&(ptr,bytes)|!bytes.is_empty()&&unsafe{(*ptr).ptr.is_null()}){
  return GuestStatus::Invalid as i32;
 }
 // from_fn borrows indexed Copy descriptors; unlike Array::map, it
 // does NOT consume outputs, which is still needed by the copy pass.
 let payload_regions:[Option<(usize,usize)>;3]=std::array::from_fn(|i|{
  let (ptr,bytes)=outputs[i];
  let address=unsafe{(*ptr).ptr} as usize;
  region(address,bytes.len())
 });
 if payload_regions.iter().any(Option::is_none){
  return GuestStatus::Invalid as i32;
 }
 let payload_regions=payload_regions.map(Option::unwrap);
 for (i,region) in payload_regions.iter().enumerate(){
  if region.0==region.1{continue;}
  if regions.iter().any(|&descriptor|overlaps(*region,descriptor)){
   return GuestStatus::Invalid as i32;
  }
  for j in i+1..payload_regions.len(){
   let other=payload_regions[j];
   if other.0!=other.1&&overlaps(*region,other){
    return GuestStatus::Invalid as i32;
   }
  }
 }
 for &(ptr,bytes) in &outputs{
  if bytes.is_empty(){continue;}
  unsafe{std::ptr::copy_nonoverlapping(bytes.as_ptr(),(*ptr).ptr,bytes.len());}
 }
 unsafe{*result=NativeAsyncOutcome{kind:out.kind,reserved:0,request_id:out.id};}
 GuestStatus::Ok as i32
}
unsafe extern "C" fn guest_resume(
 _ctx:*mut c_void,_actor:ActorHandle,frame:ByteSpan,event:NativeAsyncEvent,
 next:*mut MutableByteSpan,effect:*mut MutableByteSpan,
 result:*mut MutableByteSpan,outcome:*mut NativeAsyncOutcome,
)->i32{
 catch_unwind(AssertUnwindSafe(||{
  match run(event,frame){
   Ok(out)=>publish(out,next,effect,result,outcome),
   Err(_)=>GuestStatus::Invalid as i32,
  }
 })).unwrap_or(GuestStatus::Failed as i32)
}
unsafe extern "C" fn reject_sync(
 _ctx:*mut c_void,_actor:ActorHandle,_state:ByteSpan,_message:ByteSpan,
 _next:*mut MutableByteSpan,_reply:*mut MutableByteSpan
)->i32{GuestStatus::Invalid as i32}
struct SyncTable(GuestV1);
unsafe impl Sync for SyncTable{}
static SYNC:SyncTable=SyncTable(GuestV1{
 magic:UCELL_ABI_MAGIC,abi_major:UCELL_ABI_MAJOR,abi_minor:UCELL_ABI_MINOR,
 state_schema:SCHEMA_VERSION,reserved:0,
 state_type_lo:TYPE_ID as u64,state_type_hi:(TYPE_ID>>64) as u64,
 context:std::ptr::null_mut(),handle:Some(reject_sync),migrate:None,
});
struct AsyncTable(GuestAsyncV1);
unsafe impl Sync for AsyncTable{}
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
 use ucellc_async_mir::lower;
 use ucellc_parser::{parse,Item};
 #[test]
 fn generated_llvm_guest_has_real_native_step_and_c_abi_bridge(){
  let source="async fn Work(n:i64)->i64 { let x:i64=n+1; let y:i64=await twice(x); return y; }";
  let ast=parse(source).unwrap();
  let Item::Function(function)=&ast.items[0] else{panic!();};
  let plan=lower(function).unwrap();
  let output=generate(&plan,123,1,"Work",Path::new("/workspace")).unwrap();
  assert!(output.llvm_ir.contains("define i32 @ucell_async_Work_step("));
  assert!(output.llvm_ir.contains("@llvm.sadd.with.overflow.i64"));
  assert!(output.generated.source.contains("ucell_guest_async_v1"));
  assert!(output.generated.source.contains("FRAME_ID"));
  assert!(output.generated.source.contains("run_scalar_machine"));
  assert!(!output.generated.source.contains("PlanMachine"));
  assert!(!output.generated.source.contains("CER_SOURCE"));
  assert!(output.build_script.contains("machine.ll"));
  assert!(output.build_script.contains("rustc-link-arg-cdylib"));
  assert!(output.build_script.contains("--target="));
  assert!(output.generated.cargo_toml.contains("cdylib"));
 }
 #[test]
 fn native_async_frame_identity_is_bound_to_type_schema_and_function(){
  let ast=parse("async fn Work(n:i64)->i64 { let x:i64=await fetch(n); return x; }").unwrap();
  let Item::Function(f)=&ast.items[0] else{panic!();};
  let mir=lower(f).unwrap();
  let a=generate(&mir,101,1,"Mod.Work",Path::new("/work")).unwrap();
  let b=generate(&mir,102,1,"Mod.Work",Path::new("/work")).unwrap();
  let c=generate(&mir,101,2,"Mod.Work",Path::new("/work")).unwrap();
  let d=generate(&mir,101,1,"Other.Work",Path::new("/work")).unwrap();
  fn id(g:&LlvmGuest)->&str{
   g.generated.source.lines().find(|s|s.starts_with("const FRAME_ID:"))
    .expect("generated frame ID")
  }
  assert_ne!(id(&a),id(&b));
  assert_ne!(id(&a),id(&c));
  assert_ne!(id(&a),id(&d));
  assert!(a.generated.source.contains("LLVM continuation version/frame mismatch"));
 }
 #[test]
 fn generated_bridge_validates_all_outputs_before_copy(){
  let ast=parse("async fn Work()->i64 { let n:i64=await slow(); return n; }").unwrap();
  let Item::Function(f)=&ast.items[0] else{panic!();};
  let generated=generate(&lower(f).unwrap(),123,1,"Work",Path::new("/work")).unwrap();
  let source=&generated.generated.source;
  assert!(source.contains("for &(ptr,bytes) in &outputs"));
  assert!(source.contains("capacity<bytes.len()"));
  assert!(source.contains("(*ptr).ptr.is_null()"));
  assert!(source.contains("fn overlaps("));
  assert!(source.contains("payload_regions"));
  assert!(source.contains("std::array::from_fn"));
  assert!(!source.contains("payload_regions=outputs.map"));
  assert!(source.contains("descriptor_size"));
  assert!(source.contains("GuestStatus::Invalid as i32"));
  assert!(!source.contains("for (ptr,bytes) in outputs{"));
 }
 #[test]
 fn rejects_non_scalar_async_guest_before_compilation(){
  let ast=parse("async fn Work(n:String)->String { return n; }").unwrap();
  let Item::Function(function)=&ast.items[0] else{panic!();};
  let plan=lower(function).unwrap();
  assert!(generate(&plan,123,1,"Work",Path::new("/workspace")).is_err());
 }
}
