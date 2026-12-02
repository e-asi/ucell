//! Resumable LLVM checkpoints inside Owned async segments. Host continuation
//! PCs, Phi transfers and helper frames survive yields; computation is native.
//! The host owns scheduling, effects and transactions. No arithmetic fallback.
use std::{collections::{BTreeMap,HashMap},ffi::{c_void,OsString},path::{Path,PathBuf},sync::{Arc,Mutex,OnceLock,atomic::{AtomicU64,Ordering}},process::Command,time::{Instant,SystemTime,UNIX_EPOCH}};
use libloading::Library;
use ucellc_async_mir::owned::OwnedProgram;
use ucellc_mir::nested::Function;
use ucellc_llvm::nested_llvm::checkpoints::{self,Checkpoint};
use ucell_value_runtime::native::BorrowedBuffer;
use crate::owned_async::{Options,Error};
pub(crate) const ABI_VERSION:&str="llvm-owned-checkpoints-v2";
const DEFAULT_CACHE_MAX_ENTRIES:usize=32;
#[derive(Clone,Copy,Debug,PartialEq,Eq)]pub enum Mode{Strict,Preferred}
impl Mode{
 pub fn as_str(self)->&'static str{match self{Self::Strict=>"strict",Self::Preferred=>"preferred"}}
}
#[derive(Clone,Debug)]pub struct Config{
 pub directory:PathBuf,
 pub segment_fuel:u64,
 pub mode:Mode,
 pub cache_enabled:bool,
 pub cache_max_entries:usize,
}
// Kept for embedding compatibility: segment_fuel now bounds a scheduling
// quantum, not total segment work. Request fuel never resets on a yield.
impl Config{
 pub fn new(directory:PathBuf)->Self{
  let max_entries=std::env::var("UCELL_NATIVE_CACHE_MAX").ok().and_then(|v|v.parse::<usize>().ok()).filter(|&n|n>0).unwrap_or(DEFAULT_CACHE_MAX_ENTRIES);
  let cache_enabled=std::env::var("UCELL_NATIVE_CACHE").ok().map(|v|!matches!(v.trim().to_ascii_lowercase().as_str(),"0"|"off"|"false"|"no")).unwrap_or(true);
  Self{directory,segment_fuel:16384,mode:Mode::Strict,cache_enabled,cache_max_entries:max_entries}
 }
 pub fn preferred(directory:PathBuf)->Self{Self{mode:Mode::Preferred,..Self::new(directory)}}
 pub fn with_mode(mut self,mode:Mode)->Self{self.mode=mode;self}
 pub fn with_cache(mut self,enabled:bool,max_entries:usize)->Self{self.cache_enabled=enabled;self.cache_max_entries=max_entries.max(1);self}
}
pub enum PrepareOutcome{
 Native(Registry),
 Fallback{reason:String,ir_bytes:usize,entries:usize},
}
enum CompileError{
 Capability(String),
 Integrity(String),
}
type Entry=unsafe extern "C" fn(*const *const u8,*const *mut u8,*mut u64)->u32;
type Charge=unsafe extern "C" fn(*mut c_void,u64)->u32;
type Emit=unsafe extern "C" fn(*mut c_void,*const u8,u64)->u32;
type Begin=unsafe extern "C" fn(Charge,Emit,*mut c_void,u64,u64,u64)->u32;
type End=unsafe extern "C" fn(u32,*mut u64)->u32;
struct Module{
 _library:Library,begin:Begin,end:End,calls:AtomicU64,yields:AtomicU64,controls:AtomicU64,config:Config,
 cache_hit:bool,cache_key:String,compile_ms:f64,
 // Fields drop in declaration order: audit retirement runs AFTER FreeLibrary.
 #[cfg(feature="native-memory-audit")]_audit:ucell_value_runtime::audit::ImageLifetime,
}
#[cfg(feature="native-memory-audit")]
pub fn allocation_audit_json()->String{ucell_value_runtime::audit::snapshot_json()}
struct Compiled{entry:Entry,plan:Checkpoint,param_sizes:Vec<usize>,result_sizes:Vec<usize>}
type Body=HashMap<(usize,usize),Compiled>;
type OwnedOps=std::collections::HashSet<(usize,usize)>;
pub struct Engine{module:Arc<Module>,entries:HashMap<(String,usize),Body>,helpers:HashMap<String,Body>,entry_owned:HashMap<(String,usize),OwnedOps>,helper_owned:HashMap<String,OwnedOps>}
pub struct Registry{engines:HashMap<usize,Arc<Engine>>,module:Option<Arc<Module>>,ir_bytes:usize,entries:usize,symbols:Vec<(String,String,usize,usize)>}
fn key(program:&Arc<OwnedProgram>)->usize{Arc::as_ptr(program) as usize}
struct Call<'a>{options:&'a Options,remaining:&'a mut u64,stats:&'a mut crate::eval::Stats,error:Option<Error>,output:&'a mut Vec<u8>,output_used:&'a mut usize}
unsafe extern "C" fn emit(context:*mut c_void,data:*const u8,length:u64)->u32{
 let context=&mut *context.cast::<Call<'_>>();
 let result=std::panic::catch_unwind(std::panic::AssertUnwindSafe(||{
  crate::owned_async::control(context.options)?;
  let length=usize::try_from(length).map_err(|_|Error::OutputExceeded)?;
  let used=context.output_used.checked_add(length).filter(|used|*used<=context.options.max_output_bytes).ok_or_else(||{if let Some(shared)=&context.options.shared{shared.fail(crate::Fault::OutputExceeded);}Error::OutputExceeded})?;
  if let Some(shared)=&context.options.shared{shared.charge_output(length)?;}
  context.output.try_reserve_exact(length).map_err(|_|Error::MemoryExceeded)?;
  if length>0{context.output.extend_from_slice(std::slice::from_raw_parts(data,length));}
  *context.output_used=used;Ok(())
 }));
 match result{Ok(Ok(()))=>0,Ok(Err(error))=>{context.error=Some(error);1},Err(_)=>{context.error=Some(Error::Plan("native output callback panicked".into()));1}}
}
unsafe extern "C" fn charge(context:*mut c_void,amount:u64)->u32{
 let context=&mut *context.cast::<Call<'_>>();
 let result=std::panic::catch_unwind(std::panic::AssertUnwindSafe(||{
  crate::owned_async::control(context.options)?;
  if amount>*context.remaining{if let Some(shared)=&context.options.shared{shared.fail(crate::Fault::FuelExceeded);}return Err(Error::FuelExceeded);}
  if let Some(shared)=&context.options.shared{shared.charge(amount)?;}
  *context.remaining-=amount;context.stats.fuel_used+=amount;context.stats.steps+=amount;Ok(())
 }));
 match result{Ok(Ok(()))=>0,Ok(Err(error))=>{context.error=Some(error);1},Err(_)=>{context.error=Some(Error::Plan("native quota callback panicked".into()));1}}
}
impl Engine{
 pub(crate) fn quantum(&self,budget:u32)->u64{u64::from(budget).min(self.module.config.segment_fuel)}
 pub(crate) fn yielded(&self){self.module.yields.fetch_add(1,Ordering::Relaxed);}
 pub(crate) fn control_step(&self){self.module.controls.fetch_add(1,Ordering::Relaxed);}
 pub(crate) fn is_owned_host_op(&self,name:&str,segment:usize,machine:&crate::Machine)->bool{
  let set=if machine.call_depth()==1{self.entry_owned.get(&(name.to_owned(),segment))}else{self.helper_owned.get(&machine.function.name)};
  set.is_some_and(|ops|ops.contains(&(machine.cursor.block,machine.cursor.next_op)))
 }
 pub(crate) fn execute(&self,name:&str,segment:usize,machine:&mut crate::Machine,options:&Options,remaining:&mut u64,stats:&mut crate::eval::Stats,memory:usize,depth:usize,captured:&mut Vec<u8>,output_used:&mut usize)->Result<(),Error>{
  let body=if machine.call_depth()==1{self.entries.get(&(name.to_owned(),segment))}else{self.helpers.get(&machine.function.name)}
   .ok_or_else(||Error::Plan("native function missing; fallback is disabled".into()))?;
  let compiled=body.get(&(machine.cursor.block,machine.cursor.next_op)).ok_or_else(||Error::Plan("native checkpoint missing; fallback is disabled".into()))?;
  let limit=options.max_memory_bytes.min(crate::MAX_MANAGED_FRAME_BYTES);
  let mut extra=0usize;
  for reg in &compiled.plan.inputs{
   let value=machine.registers.get(reg.0).and_then(Option::as_ref).ok_or_else(||Error::Plan("native input register missing".into()))?;
   extra=extra.checked_add(ucell_value_runtime::native::logical_bytes(value)).ok_or(Error::MemoryExceeded)?;
  }
  let extra=extra.checked_mul(3).ok_or(Error::MemoryExceeded)?;
  let initial=memory.checked_add(extra).filter(|used|*used<=limit).ok_or(Error::MemoryExceeded)?;
  if depth>=options.max_depth{return Err(Error::DepthExceeded);}
  let mut inputs=Vec::with_capacity(compiled.plan.inputs.len());
  for ((reg,shape),&size) in compiled.plan.inputs.iter().zip(&compiled.plan.parameters).zip(&compiled.param_sizes){
   let value=machine.registers[reg.0].as_ref().expect("checked input register");
   inputs.push(BorrowedBuffer::encode_with_size(shape,size,value).map_err(Error::ReplyType)?);
  }
  let mut outputs=Vec::with_capacity(compiled.plan.results.len());
  for (shape,&size) in compiled.plan.results.iter().zip(&compiled.result_sizes){
   outputs.push(BorrowedBuffer::empty_with_size(shape,size));
  }
  let mut in_inline=[std::ptr::null::<u8>();16];
  let mut out_inline=[std::ptr::null_mut::<u8>();16];
  let mut in_heap=Vec::new();
  let mut out_heap=Vec::new();
  let in_ptr=if inputs.len()<=in_inline.len(){
   for(dst,buf)in in_inline.iter_mut().zip(&inputs){*dst=buf.as_ptr();}
   in_inline.as_ptr()
  }else{
   in_heap.extend(inputs.iter().map(BorrowedBuffer::as_ptr));
   in_heap.as_ptr()
  };
  let out_ptr=if outputs.len()<=out_inline.len(){
   for(dst,buf)in out_inline.iter_mut().zip(&mut outputs){*dst=buf.as_mut_ptr();}
   out_inline.as_mut_ptr()
  }else{
   out_heap.extend(outputs.iter_mut().map(BorrowedBuffer::as_mut_ptr));
   out_heap.as_mut_ptr()
  };
  let mut context=Call{options,remaining,stats,error:None,output:captured,output_used};
  let begin=unsafe{(self.module.begin)(charge,emit,(&mut context as *mut Call<'_>).cast(),limit as u64,initial as u64,(options.max_depth-depth) as u64)};
  if begin!=0{return Err(Error::MemoryExceeded);}
  let mut fuel=0;let status=unsafe{(compiled.entry)(in_ptr,out_ptr,&mut fuel)};let mut peak=0;
  let end=unsafe{(self.module.end)(u32::from(status==0),&mut peak)};
  context.stats.peak_memory_bytes=context.stats.peak_memory_bytes.max(peak as usize);self.module.calls.fetch_add(1,Ordering::Relaxed);
  if status!=0||end!=0{
   for input in &mut inputs{unsafe{input.discard_failed();}}
   return Err(context.error.unwrap_or_else(||match end{2=>Error::MemoryExceeded,3=>Error::DepthExceeded,_=>Error::Machine(crate::Fault::InvalidValue("native checkpoint arithmetic, bounds or assertion failure".into()))}));
  }
  // Every output owns its roots on success, including outputs after one that
  // bounded decoding rejects. Adopt the whole set before decoding any value.
  for output in &mut outputs{unsafe{output.adopt_initialized();}}
  let values=outputs.iter_mut().map(|output|unsafe{output.accept().map_err(Error::ReplyType)}).collect::<Result<Vec<_>,_>>()?;
  let bytes=values.iter().try_fold(0usize,|sum,value|sum.checked_add(crate::eval::logical_value_bytes(value)?).ok_or(Error::MemoryExceeded))?;
  let accounted=memory.checked_add(bytes.checked_mul(2).ok_or(Error::MemoryExceeded)?).filter(|used|*used<=limit).ok_or(Error::MemoryExceeded)?;
  stats.peak_memory_bytes=stats.peak_memory_bytes.max(accounted);
  machine.native_install(&compiled.plan.outputs,values,compiled.plan.count)?;Ok(())
 }
}
fn json_escape(text:&str)->String{
 let mut out=String::with_capacity(text.len()+2);
 out.push('"');
 for ch in text.chars(){
  match ch{
   '"'=>out.push_str("\\\""),
   '\\'=>out.push_str("\\\\"),
   '\n'=>out.push_str("\\n"),
   '\r'=>out.push_str("\\r"),
   '\t'=>out.push_str("\\t"),
   c if (c as u32)<0x20=>out.push_str(&format!("\\u{:04x}",c as u32)),
   c=>out.push(c),
  }
 }
 out.push('"');
 out
}
fn write_fallback_usage(directory:&Path,entries:usize,reason:&str){
 let _=std::fs::create_dir_all(directory);
 let body=format!(
  "{{\"backend\":\"cranelift-jit\",\"requestedBackend\":\"{ABI_VERSION}\",\"mode\":\"preferred\",\"segments\":{entries},\"executions\":0,\"fallback\":true,\"fallbackReason\":{},\"resumeState\":\"host-pc-logical-registers\"}}\n",
  json_escape(reason)
 );
 let _=std::fs::write(directory.join("usage.json"),body);
}
impl Registry{
 pub fn prepare(programs:Vec<Arc<OwnedProgram>>,config:&Config,check_only:bool)->Result<Self,String>{
  match Self::prepare_negotiated(programs,config,check_only)?{
   PrepareOutcome::Native(registry)=>Ok(registry),
   PrepareOutcome::Fallback{reason,..}=>Err(reason),
  }
 }
 pub fn prepare_negotiated(programs:Vec<Arc<OwnedProgram>>,config:&Config,check_only:bool)->Result<PrepareOutcome,String>{
  let negotiate=|err:CompileError,ir_bytes:usize,entries:usize|->Result<PrepareOutcome,String>{
   match err{
    CompileError::Integrity(msg)=>Err(msg),
    CompileError::Capability(reason)=>{
     if config.mode==Mode::Preferred{
      if !check_only{write_fallback_usage(&config.directory,entries,&reason);}
      Ok(PrepareOutcome::Fallback{reason,ir_bytes,entries})
     }else{
      Err(reason)
     }
    }
   }
  };
  if !cfg!(all(any(windows,target_os="linux"),target_pointer_width="64")){
   return negotiate(CompileError::Capability("native Owned checkpoints currently require 64-bit Windows; other platforms remain pending".into()),0,0);
  }
  if config.segment_fuel==0||config.segment_fuel>1_000_000{return Err("native scheduling fuel must be 1..1000000".into());}
  struct Definition{program:usize,root:Option<(String,usize)>,helper:String}
  let mut functions=Vec::new();let mut definitions=Vec::new();let mut unique=std::collections::HashSet::new();let mut entries=0;
  for program in programs.into_iter().filter(|p|unique.insert(key(p))){
   let mut helpers=BTreeMap::<String,Function>::new();
   for(name,plan)in program.functions(){
    if plan.helpers().iter().any(|helper|ucellc_async_mir::owned::table_point_callee(&helper.name).is_some()){
     return negotiate(CompileError::Capability("native checkpoints require a canonical external-await table plan".into()),0,entries);
    }
    for helper in plan.helpers(){if let Some(old)=helpers.insert(helper.name.clone(),helper.clone()){if old!=*helper{return Err("conflicting native helper definitions".into());}}}
    for(index,segment)in plan.segments().iter().enumerate(){
     definitions.push(Definition{program:key(&program),root:Some((name.clone(),index)),helper:String::new()});functions.push(segment.function.clone());entries+=1;
    }
   }
   for(name,helper)in helpers{definitions.push(Definition{program:key(&program),root:None,helper:name});functions.push(helper);}
  }
  let compiled=match checkpoints::emit(&functions){
   Ok(c)=>c,
   Err(e)=>return negotiate(CompileError::Capability(e.0),0,entries),
  };
  let ir=compiled.ir;let ir_bytes=ir.len();
  if check_only{
   if config.mode==Mode::Preferred{
    if let Err(reason)=probe_toolchain_capabilities(){
     return Ok(PrepareOutcome::Fallback{reason,ir_bytes,entries});
    }
   }
   return Ok(PrepareOutcome::Native(Self{engines:HashMap::new(),module:None,ir_bytes,entries,symbols:Vec::new()}));
  }
  let module=match compile(&ir,compiled.checkpoints.len(),config){
   Ok(m)=>Arc::new(m),
   Err(err)=>return negotiate(err,ir_bytes,entries),
  };
  let mut engines=HashMap::<usize,Arc<Engine>>::new();
  for definition in &definitions{
   let engine=engines.entry(definition.program).or_insert_with(||Arc::new(Engine{module:Arc::clone(&module),entries:HashMap::new(),helpers:HashMap::new(),entry_owned:HashMap::new(),helper_owned:HashMap::new()}));
   let engine=Arc::get_mut(engine).unwrap();if let Some(root)=&definition.root{engine.entries.insert(root.clone(),HashMap::new());engine.entry_owned.insert(root.clone(),OwnedOps::new());}else{engine.helpers.insert(definition.helper.clone(),HashMap::new());engine.helper_owned.insert(definition.helper.clone(),OwnedOps::new());}
  }
  for(func_idx,block,operation)in compiled.owned_host_ops{
   let definition=&definitions[func_idx];
   let engine=Arc::get_mut(engines.get_mut(&definition.program).unwrap()).unwrap();
   let set=if let Some(root)=&definition.root{engine.entry_owned.get_mut(root).unwrap()}else{engine.helper_owned.get_mut(&definition.helper).unwrap()};
   set.insert((block,operation));
  }
  // Post-load checkpoint binding: any missing symbol in an already-loaded image
  // is an integrity error and NEVER falls back to the interpreter.
  let mut symbols=Vec::with_capacity(compiled.checkpoints.len());
  for(slot,plan)in compiled.checkpoints.into_iter().enumerate(){
   let definition=&definitions[plan.function];let symbol=format!("ucell_native_checkpoint_{slot}\0");
   let entry=unsafe{*module._library.get::<Entry>(symbol.as_bytes()).map_err(|e|format!("native image integrity error: missing checkpoint {slot}: {e}"))?};
   let label=if let Some((ref name,seg))=&definition.root{format!("{name}#seg{seg}")}else{definition.helper.clone()};
   symbols.push((format!("ucell_native_checkpoint_{slot}"),label,plan.block,plan.operation));
   let engine=Arc::get_mut(engines.get_mut(&definition.program).unwrap()).unwrap();
   let body=if let Some(root)=&definition.root{engine.entries.get_mut(root).unwrap()}else{engine.helpers.get_mut(&definition.helper).unwrap()};
   let param_sizes=plan.parameters.iter().map(|s|s.layout().map(|l|l.size).map_err(|e|e.0)).collect::<Result<Vec<_>,_>>()?;
   let result_sizes=plan.results.iter().map(|s|s.layout().map(|l|l.size).map_err(|e|e.0)).collect::<Result<Vec<_>,_>>()?;
   if body.insert((plan.block,plan.operation),Compiled{entry,plan,param_sizes,result_sizes}).is_some(){return Err("duplicate native checkpoint PC".into());}
  }
  Ok(PrepareOutcome::Native(Self{engines,module:Some(module),ir_bytes,entries,symbols}))
 }
 pub(crate) fn engine(&self,program:&Arc<OwnedProgram>)->Result<Arc<Engine>,String>{self.engines.get(&key(program)).cloned().ok_or_else(||"compiled native program missing".into())}
 pub fn cache_hit(&self)->bool{self.module.as_ref().is_some_and(|m|m.cache_hit)}
 pub fn cache_key(&self)->Option<&str>{self.module.as_ref().map(|m|m.cache_key.as_str())}
 pub fn compile_ms(&self)->f64{self.module.as_ref().map_or(0.0,|m|m.compile_ms)}
 pub fn write_usage(&self)->Result<(),String>{
  if let Some(module)=&self.module{
   std::fs::write(module.config.directory.join("usage.json"),format!("{{\"backend\":\"{ABI_VERSION}\",\"requestedBackend\":\"{ABI_VERSION}\",\"mode\":\"{}\",\"segments\":{},\"checkpoints\":{},\"executions\":{},\"schedulingFuelLimit\":{},\"checkpointMaxOperations\":{},\"yields\":{},\"controlSteps\":{},\"cacheHit\":{},\"cacheKey\":\"{}\",\"compileMs\":{:.2},\"resumeState\":\"host-pc-logical-registers\",\"fallback\":false}}\n",module.config.mode.as_str(),self.entries,self.symbols.len(),module.calls.load(Ordering::Relaxed),module.config.segment_fuel,checkpoints::MAX_OPERATIONS,module.yields.load(Ordering::Relaxed),module.controls.load(Ordering::Relaxed),module.cache_hit,&module.cache_key[..16.min(module.cache_key.len())],module.compile_ms)).map_err(|e|e.to_string())?;
   let mut sym_json=String::from("[\n");
   for (i,(sym,label,block,op)) in self.symbols.iter().enumerate(){
    if i>0{sym_json.push_str(",\n");}
    sym_json.push_str(&format!("  {{\"symbol\":{},\"target\":{},\"block\":{block},\"op\":{op}}}",json_escape(sym),json_escape(label)));
   }
   sym_json.push_str("\n]\n");
   std::fs::write(module.config.directory.join("symbols.json"),sym_json).map_err(|e|e.to_string())?;
  }
  Ok(())
 }
 pub fn ir_bytes(&self)->usize{self.ir_bytes}
}
/// Locate the native value runtime for both service checkpoints and AOT linking.
/// The distribution layout is `lib/<runtime>` relative to the current executable.
pub fn value_runtime_library() -> Result<PathBuf, String> {
    use std::env;

    let require_file = |path: PathBuf| {
        if path.is_file() {
            Ok(path)
        } else {
            Err(format!("native value runtime library not found: {}", path.display()))
        }
    };
    if let Some(path) = env::var_os("UCELL_VALUE_RUNTIME_LIBRARY") {
        return require_file(PathBuf::from(path));
    }

    let (crate_name, stem) = if cfg!(feature = "native-memory-audit") {
        ("ucell-value-audit", "ucell_value_audit")
    } else {
        ("ucell-value-runtime", "ucell_value_runtime")
    };
    let filename = if cfg!(windows) {
        format!("{stem}.lib")
    } else {
        format!("lib{stem}.a")
    };
    if let Ok(executable) = env::current_exe() {
        if let Some(directory) = executable.parent() {
            let bundled = directory.join("lib").join(&filename);
            if bundled.is_file() {
                return Ok(bundled);
            }
        }
    }

    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let manifest = root.join("src").join(crate_name).join("Cargo.toml");
    if !manifest.is_file() {
        return Err(format!(
            "native value runtime library unavailable; place {filename} in lib/ next to the executable or set UCELL_VALUE_RUNTIME_LIBRARY"
        ));
    }
    let target = env::var_os("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("target"));
    let mut cargo = Command::new(env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
    let profile = if cfg!(debug_assertions) { "debug" } else { "release" };
    cargo.args(["build", "--locked", "--offline"]);
    if profile == "release" { cargo.arg("--release"); }
    let output = cargo
        .arg("--manifest-path")
        .arg(manifest)
        .arg("--target-dir")
        .arg(&target)
        .output()
        .map_err(|error| format!("native value runtime build: {error}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let tail = stderr.lines().rev().take(32).collect::<Vec<_>>();
        let detail = tail.into_iter().rev().collect::<Vec<_>>().join("\n");
        return Err(format!("native value runtime build exited with {}:\n{detail}", output.status));
    }
    require_file(target.join(profile).join(filename))
}

fn now_ms()->u64{
 SystemTime::now().duration_since(UNIX_EPOCH).map_or(0,|d|d.as_millis() as u64)
}
fn clang_binary()->OsString{
 std::env::var_os("UCELL_CLANG").unwrap_or_else(||"clang".into())
}
fn path_stamp(path:&Path)->Option<(u64,u128)>{
 let meta=std::fs::metadata(path).ok()?;
 let mtime=meta.modified().ok().and_then(|t|t.duration_since(UNIX_EPOCH).ok()).map_or(0,|d|d.as_nanos());
 Some((meta.len(),mtime))
}
fn read_env_cache(cache_dir:&Path,key:&str)->Option<String>{
 let text=std::fs::read_to_string(cache_dir.join("env.meta")).ok()?;
 for line in text.lines(){
  if let Some((k,v))=line.split_once('='){
   if k==key{return Some(v.to_owned());}
  }
 }
 None
}
fn write_env_cache(cache_dir:&Path,key:&str,value:&str){
 let path=cache_dir.join("env.meta");
 let mut entries=BTreeMap::<String,String>::new();
 if let Ok(text)=std::fs::read_to_string(&path){
  for line in text.lines(){
   if let Some((k,v))=line.split_once('='){entries.insert(k.to_owned(),v.to_owned());}
  }
 }
 entries.insert(key.to_owned(),value.to_owned());
 let mut out=String::new();
 for (k,v) in entries{out.push_str(&k);out.push('=');out.push_str(&v);out.push('\n');}
 let _=std::fs::write(&path,out);
}
fn toolchain_version_cached(clang:&OsString,cache_dir:Option<&Path>)->Result<String,String>{
 let stamp=Path::new(clang).is_file().then(||path_stamp(Path::new(clang))).flatten();
 let env_key=stamp.map(|(l,m)|format!("clang:{}:{l}:{m}",clang.to_string_lossy()));
 if let (Some(dir),Some(k))=(cache_dir,env_key.as_deref()){
  if let Some(hit)=read_env_cache(dir,k){return Ok(hit);}
 }
 let version=toolchain_version(clang)?;
 if let (Some(dir),Some(k))=(cache_dir,env_key.as_deref()){
  write_env_cache(dir,k,&version);
 }
 Ok(version)
}
fn runtime_file_sha256_cached(path:&Path,cache_dir:Option<&Path>)->Result<String,String>{
 let env_key=path_stamp(path).map(|(l,m)|format!("rt:{}:{l}:{m}",path.display()));
 if let (Some(dir),Some(k))=(cache_dir,env_key.as_deref()){
  if let Some(hit)=read_env_cache(dir,k){return Ok(hit);}
 }
 let sha=runtime_file_sha256(path)?;
 if let (Some(dir),Some(k))=(cache_dir,env_key.as_deref()){
  write_env_cache(dir,k,&sha);
 }
 Ok(sha)
}
fn toolchain_version(clang:&OsString)->Result<String,String>{
 static CACHE:OnceLock<Mutex<HashMap<OsString,String>>>=OnceLock::new();
 let cache=CACHE.get_or_init(||Mutex::new(HashMap::new()));
 if let Ok(map)=cache.lock(){
  if let Some(version)=map.get(clang){return Ok(version.clone());}
 }
 let output=Command::new(clang).arg("--version").output().map_err(|e|format!("native toolchain unavailable ({}): {e}",clang.to_string_lossy()))?;
 if !output.status.success(){
  return Err(format!("native toolchain probe exited with {}",output.status));
 }
 let text=String::from_utf8_lossy(&output.stdout);
 let first_line=text.lines().next().unwrap_or("clang").trim().to_owned();
 if let Ok(mut map)=cache.lock(){map.insert(clang.clone(),first_line.clone());}
 Ok(first_line)
}
pub(crate) fn runtime_file_sha256(path:&Path)->Result<String,String>{
 use sha2::{Digest,Sha256};
 let meta=std::fs::metadata(path).map_err(|e|format!("native value runtime metadata: {e}"))?;
 let len=meta.len();
 let mtime=meta.modified().ok().and_then(|t|t.duration_since(UNIX_EPOCH).ok()).map_or(0,|d|d.as_nanos());
 type ShaCache = Mutex<HashMap<(PathBuf, u64, u128), String>>;
 static CACHE: OnceLock<ShaCache> = OnceLock::new();
 let cache=CACHE.get_or_init(||Mutex::new(HashMap::new()));
 let k=(path.to_path_buf(),len,mtime);
 if let Ok(map)=cache.lock(){
  if let Some(digest)=map.get(&k){return Ok(digest.clone());}
 }
 let bytes=std::fs::read(path).map_err(|e|format!("native value runtime read: {e}"))?;
 let digest=format!("{:x}",Sha256::digest(&bytes));
 if let Ok(mut map)=cache.lock(){map.insert(k,digest.clone());}
 Ok(digest)
}
fn cpu_features_fingerprint()->String{
 let mut parts=vec![
  std::env::consts::OS.to_owned(),
  std::env::consts::ARCH.to_owned(),
  format!("ptr={}",usize::BITS),
  format!("audit={}",cfg!(feature="native-memory-audit")),
 ];
 #[cfg(any(target_arch="x86",target_arch="x86_64"))]
 {
  if std::is_x86_feature_detected!("sse2"){parts.push("sse2".into());}
  if std::is_x86_feature_detected!("avx"){parts.push("avx".into());}
  if std::is_x86_feature_detected!("avx2"){parts.push("avx2".into());}
  if std::is_x86_feature_detected!("bmi2"){parts.push("bmi2".into());}
  if std::is_x86_feature_detected!("fma"){parts.push("fma".into());}
 }
 parts.join(",")
}
fn probe_toolchain_capabilities()->Result<(),String>{
 let _=value_runtime_library()?;
 let clang=clang_binary();
 let _=toolchain_version(&clang)?;
 Ok(())
}
fn compiler_flags_signature()->String{
 let mut flags=vec!["-shared","-O1"];
 if cfg!(windows){
  flags.push("-fms-runtime-lib=dll");
  // Include the import library in the cache identity when link flags change.
  flags.push("-lsynchronization");
  #[cfg(feature="native-memory-audit")]
  if std::env::var_os("UCELL_NATIVE_AUDIT_PDB").is_some(){flags.push("-Wl,/DEBUG:FULL");}
 }
 flags.join(" ")
}
fn compute_cache_key(ir:&str,entries:usize,runtime_sha:&str,toolchain:&str,flags:&str)->String{
 use sha2::{Digest,Sha256};
 let mut hasher=Sha256::new();
 hasher.update(ABI_VERSION.as_bytes());hasher.update(b"\0");
 hasher.update(checkpoints::MAX_OPERATIONS.to_le_bytes());
 hasher.update(cpu_features_fingerprint().as_bytes());hasher.update(b"\0");
 hasher.update(toolchain.as_bytes());hasher.update(b"\0");
 hasher.update(flags.as_bytes());hasher.update(b"\0");
 hasher.update(runtime_sha.as_bytes());hasher.update(b"\0");
 hasher.update((entries as u64).to_le_bytes());
 hasher.update(ir.as_bytes());
 format!("{:x}",hasher.finalize())
}
struct CacheMeta{abi:String,key:String,dll_sha256:String,entries:usize,last_used_ms:u64}
fn parse_cache_meta(text:&str)->Option<CacheMeta>{
 let (mut abi,mut key,mut dll_sha256,mut entries,mut last_used_ms)=(None,None,None,None,None);
 for line in text.lines(){
  let (k,v)=line.split_once('=')?;
  match k{
   "abi"=>abi=Some(v.to_owned()),
   "key"=>key=Some(v.to_owned()),
   "dll_sha256"=>dll_sha256=Some(v.to_owned()),
   "entries"=>entries=v.parse::<usize>().ok(),
   "last_used_ms"=>last_used_ms=v.parse::<u64>().ok(),
   _=>{}
  }
 }
 Some(CacheMeta{abi:abi?,key:key?,dll_sha256:dll_sha256?,entries:entries?,last_used_ms:last_used_ms?})
}
fn format_cache_meta(meta:&CacheMeta)->String{
 format!("abi={}\nkey={}\ndll_sha256={}\nentries={}\nlast_used_ms={}\n",meta.abi,meta.key,meta.dll_sha256,meta.entries,meta.last_used_ms)
}
fn file_sha256(path:&Path)->Result<String,String>{
 use sha2::{Digest,Sha256};
 let bytes=std::fs::read(path).map_err(|e|e.to_string())?;
 Ok(format!("{:x}",Sha256::digest(&bytes)))
}
fn cleanup_cache(cache_dir:&Path,max_entries:usize,keep_stem:&str){
 let Ok(read_dir)=std::fs::read_dir(cache_dir) else{return;};
 let ext=if cfg!(windows){"dll"}else{"so"};
 let mut valid=Vec::<(u64,String,PathBuf,PathBuf)>::new();
 for entry in read_dir.flatten(){
  let path=entry.path();
  let Some(name)=path.file_name().and_then(|n|n.to_str()) else{continue;};
  if name=="env.meta"{continue;}
  if name.starts_with("tmp-"){
   if let Ok(meta)=entry.metadata(){
    let age_ms=meta.modified().ok().and_then(|t|SystemTime::now().duration_since(t).ok()).map_or(0,|d|d.as_millis() as u64);
    if age_ms>60_000{let _=std::fs::remove_file(&path);}
   }
   continue;
  }
  let Some(stem)=name.strip_suffix(".meta") else{continue;};
  if stem==keep_stem{continue;}
  let dll_path=cache_dir.join(format!("{stem}.{ext}"));
  let parsed=std::fs::read_to_string(&path).ok().and_then(|t|parse_cache_meta(&t));
  match parsed{
   Some(meta) if meta.abi==ABI_VERSION && dll_path.is_file()=>{
    valid.push((meta.last_used_ms,stem.to_owned(),path,dll_path));
   }
   _=>{
    let _=std::fs::remove_file(&path);
    let _=std::fs::remove_file(&dll_path);
   }
  }
 }
 let keep_budget=max_entries.saturating_sub(1);
 if valid.len()>keep_budget{
  valid.sort_by_key(|(ts,_,_,_)|*ts);
  let to_remove=valid.len()-keep_budget;
  for (_,_,meta_path,dll_path) in valid.into_iter().take(to_remove){
   // On Windows a DLL loaded by another live process returns PermissionDenied;
   // leave it intact and remove only evictable entries.
   if std::fs::remove_file(&dll_path).is_ok(){
    let _=std::fs::remove_file(&meta_path);
   }
  }
 }
}
fn load_module_from_dll(path:&Path,_serial:u64,config:Config,cache_hit:bool,cache_key:String,compile_ms:f64)->Result<Module,CompileError>{
 let library=unsafe{Library::new(path).map_err(|e|CompileError::Capability(format!("native library load failed: {e}")))?};
 #[cfg(feature="native-memory-audit")]
 let audit={
  type Install=unsafe extern "C" fn(ucell_value_runtime::audit::Observer,u64);
  let install=unsafe{*library.get::<Install>(b"ucell_native_audit_v1\0").map_err(|e|CompileError::Integrity(format!("native audit export missing: {e}; use a native-memory-audit value runtime")))?};
  let lifetime=ucell_value_runtime::audit::ImageLifetime::new(_serial);
  unsafe{install(ucell_value_runtime::audit::host_observer(),_serial);}
  lifetime
 };
 let begin=unsafe{*library.get::<Begin>(b"ucell_native_begin_v2\0").map_err(|e|CompileError::Integrity(format!("native image integrity error: missing begin export: {e}")))?};
 let end=unsafe{*library.get::<End>(b"ucell_native_end_v1\0").map_err(|e|CompileError::Integrity(format!("native image integrity error: missing end export: {e}")))?};
 Ok(Module{_library:library,begin,end,calls:AtomicU64::new(0),yields:AtomicU64::new(0),controls:AtomicU64::new(0),config,cache_hit,cache_key,compile_ms,#[cfg(feature="native-memory-audit")]_audit:audit})
}
fn compile(ir:&str,entries:usize,config:&Config)->Result<Module,CompileError>{
 let started=Instant::now();
 let directory=config.directory.canonicalize().or_else(|_|{std::fs::create_dir_all(&config.directory)?;config.directory.canonicalize()}).map_err(|e|CompileError::Capability(e.to_string()))?;
 static NEXT:AtomicU64=AtomicU64::new(1);
 let serial=NEXT.try_update(Ordering::Relaxed,Ordering::Relaxed,|n|n.checked_add(1)).map_err(|_|CompileError::Capability("native image identity exhausted".into()))?;
 let library_path=value_runtime_library().map_err(CompileError::Capability)?;
 let clang=clang_binary();
 let cache_dir_opt=config.cache_enabled.then(||directory.join("cache"));
 if let Some(dir)=&cache_dir_opt{let _=std::fs::create_dir_all(dir);}
 let toolchain=toolchain_version_cached(&clang,cache_dir_opt.as_deref()).map_err(CompileError::Capability)?;
 let runtime_sha=runtime_file_sha256_cached(&library_path,cache_dir_opt.as_deref()).map_err(CompileError::Capability)?;
 let flags_sig=compiler_flags_signature();
 let full_key=compute_cache_key(ir,entries,&runtime_sha,&toolchain,&flags_sig);
 let ext=if cfg!(windows){"dll"}else{"so"};
 let module_cfg=Config{directory:directory.clone(),..config.clone()};

 if let Some(cache_dir)=cache_dir_opt{
  let cache_stem=format!("seg-{}", &full_key[..32]);
  let cached_dll=cache_dir.join(format!("{cache_stem}.{ext}"));
  let cached_meta=cache_dir.join(format!("{cache_stem}.meta"));
  if cached_dll.is_file() && cached_meta.is_file(){
   let valid_hit=std::fs::read_to_string(&cached_meta).ok()
    .and_then(|t|parse_cache_meta(&t))
    .filter(|m|m.abi==ABI_VERSION && m.key==full_key && m.entries==entries)
    .and_then(|mut m|{
     let actual_sha=file_sha256(&cached_dll).ok()?;
     if actual_sha==m.dll_sha256{
      m.last_used_ms=now_ms();
      let _=std::fs::write(&cached_meta,format_cache_meta(&m));
      Some(m)
     }else{
      None
     }
    });
   if valid_hit.is_some(){
    let elapsed_ms=started.elapsed().as_secs_f64()*1000.0;
    match load_module_from_dll(&cached_dll,serial,module_cfg.clone(),true,full_key.clone(),elapsed_ms){
     Ok(module)=>return Ok(module),
     Err(CompileError::Integrity(msg))=>return Err(CompileError::Integrity(msg)),
     Err(CompileError::Capability(_))=>{
      // Corrupt or unloadable cached DLL: evict and fall through to clean compile.
      let _=std::fs::remove_file(&cached_meta);
      let _=std::fs::remove_file(&cached_dll);
     }
    }
   }else{
    let _=std::fs::remove_file(&cached_meta);
    let _=std::fs::remove_file(&cached_dll);
   }
  }
  let tmp_stem=format!("tmp-{}-{}-{serial}",&full_key[..16],std::process::id());
  let ll=directory.join(format!("segments-{}.ll",&full_key[..16]));
  if !ll.is_file(){let _=std::fs::write(&ll,ir);}
  let tmp_ll=cache_dir.join(format!("{tmp_stem}.ll"));
  std::fs::write(&tmp_ll,ir).map_err(|e|CompileError::Capability(e.to_string()))?;
  let tmp_dll=cache_dir.join(format!("{tmp_stem}.{ext}"));
  let mut cmd=Command::new(&clang);
  cmd.args(["-shared","-O1","-x","ir"]).arg(&tmp_ll).args(["-x","none"]).arg(&library_path);
  let mut def_path=None;
  if cfg!(windows){
   let def=cache_dir.join(format!("{tmp_stem}.def"));
   let mut exports="EXPORTS\nucell_native_begin_v2\nucell_native_end_v1\n".to_owned();
   #[cfg(feature="native-memory-audit")]exports.push_str("ucell_native_audit_v1\n");
   for i in 0..entries{exports.push_str(&format!("ucell_native_checkpoint_{i}\n"));}
   std::fs::write(&def,exports).map_err(|e|CompileError::Capability(e.to_string()))?;
   cmd.arg("-fms-runtime-lib=dll").arg(format!("-Wl,/DEF:{}",def.display()));
   for name in ["kernel32","userenv","ws2_32","bcrypt","ntdll","advapi32","synchronization"]{cmd.arg(format!("-l{name}"));}
   #[cfg(feature="native-memory-audit")]if std::env::var_os("UCELL_NATIVE_AUDIT_PDB").is_some(){cmd.arg("-Wl,/DEBUG:FULL");}
   def_path=Some(def);
  }else{cmd.args(["-ldl","-lpthread","-lm"]);}
  let status=cmd.arg("-o").arg(&tmp_dll).status().map_err(|e|CompileError::Capability(e.to_string()))?;
  let _=std::fs::remove_file(&tmp_ll);
  if let Some(def)=def_path{let _=std::fs::remove_file(&def);}
  if !status.success(){
   let _=std::fs::remove_file(&tmp_dll);
   return Err(CompileError::Capability(format!("native segment clang exited with {status}")));
  }
  let dll_sha=file_sha256(&tmp_dll).map_err(CompileError::Capability)?;
  // Atomic publish into cache; if another process concurrently published the
  // exact same key, adopt the published DLL and drop our temporary copy.
  let final_dll=match std::fs::rename(&tmp_dll,&cached_dll){
   Ok(())=>cached_dll.clone(),
   Err(_)=>{
    if cached_dll.is_file(){
     let _=std::fs::remove_file(&tmp_dll);
     cached_dll.clone()
    }else{
     tmp_dll.clone()
    }
   }
  };
  let meta=CacheMeta{abi:ABI_VERSION.to_owned(),key:full_key.clone(),dll_sha256:dll_sha,entries,last_used_ms:now_ms()};
  let tmp_meta=cache_dir.join(format!("{tmp_stem}.meta"));
  if std::fs::write(&tmp_meta, format_cache_meta(&meta)).is_ok()
   && std::fs::rename(&tmp_meta, &cached_meta).is_err()
  {
   let _ = std::fs::write(&cached_meta, format_cache_meta(&meta));
   let _ = std::fs::remove_file(&tmp_meta);
  }
  cleanup_cache(&cache_dir,config.cache_max_entries,&cache_stem);
  let elapsed_ms=started.elapsed().as_secs_f64()*1000.0;
  return load_module_from_dll(&final_dll,serial,module_cfg,false,full_key,elapsed_ms);
 }

 // Uncached path (explicitly disabled via config or UCELL_NATIVE_CACHE=0).
 let stem=format!("segments-{}-{}-{serial}",&full_key[..16],std::process::id());
 let ll=directory.join(format!("{stem}.ll"));std::fs::write(&ll,ir).map_err(|e|CompileError::Capability(e.to_string()))?;
 let output=directory.join(format!("{stem}.{ext}"));
 let mut cmd=Command::new(&clang);
 cmd.args(["-shared","-O1","-x","ir"]).arg(&ll).args(["-x","none"]).arg(&library_path);
 if cfg!(windows){
  let def=directory.join(format!("{stem}.def"));let mut exports="EXPORTS\nucell_native_begin_v2\nucell_native_end_v1\n".to_owned();
  #[cfg(feature="native-memory-audit")]exports.push_str("ucell_native_audit_v1\n");
  for i in 0..entries{exports.push_str(&format!("ucell_native_checkpoint_{i}\n"));}std::fs::write(&def,exports).map_err(|e|CompileError::Capability(e.to_string()))?;
  cmd.arg("-fms-runtime-lib=dll").arg(format!("-Wl,/DEF:{}",def.display()));for name in ["kernel32","userenv","ws2_32","bcrypt","ntdll","advapi32","synchronization"]{cmd.arg(format!("-l{name}"));}
  #[cfg(feature="native-memory-audit")]if std::env::var_os("UCELL_NATIVE_AUDIT_PDB").is_some(){cmd.arg("-Wl,/DEBUG:FULL");}
 }else{cmd.args(["-ldl","-lpthread","-lm"]);}
 let status=cmd.arg("-o").arg(&output).status().map_err(|e|CompileError::Capability(e.to_string()))?;
 if !status.success(){return Err(CompileError::Capability(format!("native segment clang exited with {status}")));}
 let elapsed_ms=started.elapsed().as_secs_f64()*1000.0;
 load_module_from_dll(&output,serial,module_cfg,false,full_key,elapsed_ms)
}
#[cfg(all(test,any(windows,target_os="linux"),target_pointer_width="64"))]
#[test]
fn native_negotiation_keeps_managed_table_stubs_out_of_images(){
 let source=ucellc_parser::parse("async fn entry(t:u64,k:Binary)->Result<Option<Binary>,String>{return await std::table::get(t,k);}").unwrap();
 let plan=Arc::new(ucellc_async_mir::owned::lower_managed_program(&source,"entry").unwrap());
 let config=Config::new(PathBuf::new());
 assert!(matches!(Registry::prepare_negotiated(vec![Arc::clone(&plan)],&config,true),
  Err(message) if message.contains("canonical external-await")));
 assert!(matches!(Registry::prepare_negotiated(vec![plan],&config.with_mode(Mode::Preferred),true),
  Ok(PrepareOutcome::Fallback{reason,..}) if reason.contains("canonical external-await")));
}
#[cfg(all(test,windows,target_pointer_width="64"))]
#[path="native_resume_tests.rs"]mod resume_tests;
