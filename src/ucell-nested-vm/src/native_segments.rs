//! Resumable LLVM checkpoints inside Owned async segments. Host continuation
//! PCs, Phi transfers and helper frames survive yields; computation is native.
//! The host owns scheduling, effects and transactions. No arithmetic fallback.
use std::{collections::{BTreeMap,HashMap},ffi::c_void,path::{Path,PathBuf},sync::{Arc,atomic::{AtomicU64,Ordering}},process::Command};
use libloading::Library;
use ucellc_async_mir::owned::OwnedProgram;
use ucellc_mir::nested::Function;
use ucellc_llvm::nested_llvm::checkpoints::{self,Checkpoint};
use ucell_value_runtime::native::Buffer;
use crate::owned_async::{Options,Error};
#[derive(Clone,Debug)]pub struct Config{pub directory:PathBuf,pub segment_fuel:u64}
// Kept for embedding compatibility: segment_fuel now bounds a scheduling
// quantum, not total segment work. Request fuel never resets on a yield.
impl Config{pub fn new(directory:PathBuf)->Self{Self{directory,segment_fuel:16384}}}
type Entry=unsafe extern "C" fn(*const *const u8,*const *mut u8,*mut u64)->u32;
type Charge=unsafe extern "C" fn(*mut c_void,u64)->u32;
type Emit=unsafe extern "C" fn(*mut c_void,*const u8,u64)->u32;
type Begin=unsafe extern "C" fn(Charge,Emit,*mut c_void,u64,u64,u64)->u32;
type End=unsafe extern "C" fn(u32,*mut u64)->u32;
struct Module{_library:Library,begin:Begin,end:End,calls:AtomicU64,yields:AtomicU64,controls:AtomicU64,config:Config,
 // Fields drop in declaration order: audit retirement runs AFTER FreeLibrary.
 #[cfg(feature="native-memory-audit")]_audit:ucell_value_runtime::audit::ImageLifetime,
}
#[cfg(feature="native-memory-audit")]
pub fn allocation_audit_json()->String{ucell_value_runtime::audit::snapshot_json()}
struct Compiled{entry:Entry,plan:Checkpoint}
type Body=HashMap<(usize,usize),Compiled>;
pub struct Engine{module:Arc<Module>,entries:HashMap<(String,usize),Body>,helpers:HashMap<String,Body>}
pub struct Registry{engines:HashMap<usize,Arc<Engine>>,module:Option<Arc<Module>>,ir_bytes:usize,entries:usize}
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
 pub(crate) fn execute(&self,name:&str,segment:usize,machine:&mut crate::Machine,options:&Options,remaining:&mut u64,stats:&mut crate::eval::Stats,memory:usize,depth:usize,captured:&mut Vec<u8>,output_used:&mut usize)->Result<(),Error>{
  let body=if machine.call_depth()==1{self.entries.get(&(name.to_owned(),segment))}else{self.helpers.get(&machine.function.name)}
   .ok_or_else(||Error::Plan("native function missing; fallback is disabled".into()))?;
  let compiled=body.get(&(machine.cursor.block,machine.cursor.next_op)).ok_or_else(||Error::Plan("native checkpoint missing; fallback is disabled".into()))?;
  let parameters=compiled.plan.inputs.iter().map(|reg|machine.registers.get(reg.0).and_then(Option::as_ref).cloned().ok_or_else(||Error::Plan("native input register missing".into()))).collect::<Result<Vec<_>,_>>()?;
  let limit=options.max_memory_bytes.min(crate::MAX_MANAGED_FRAME_BYTES);
  let extra=parameters.iter().map(ucell_value_runtime::native::logical_bytes).sum::<usize>().checked_mul(3).ok_or(Error::MemoryExceeded)?;
  let initial=memory.checked_add(extra).filter(|used|*used<=limit).ok_or(Error::MemoryExceeded)?;
  if depth>=options.max_depth{return Err(Error::DepthExceeded);}
  let mut inputs=parameters.iter().zip(&compiled.plan.parameters).map(|(value,shape)|Buffer::encode(shape.clone(),value).map_err(Error::ReplyType)).collect::<Result<Vec<_>,_>>()?;
  let pointers=inputs.iter().map(Buffer::as_ptr).collect::<Vec<_>>();
  let mut outputs=compiled.plan.results.iter().cloned().map(Buffer::empty).collect::<Result<Vec<_>,_>>().map_err(Error::ReplyType)?;
  let out=outputs.iter_mut().map(Buffer::as_mut_ptr).collect::<Vec<_>>();
  let mut context=Call{options,remaining,stats,error:None,output:captured,output_used};
  let begin=unsafe{(self.module.begin)(charge,emit,(&mut context as *mut Call<'_>).cast(),limit as u64,initial as u64,(options.max_depth-depth) as u64)};
  if begin!=0{return Err(Error::MemoryExceeded);}
  let mut fuel=0;let status=unsafe{(compiled.entry)(pointers.as_ptr(),out.as_ptr(),&mut fuel)};let mut peak=0;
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
impl Registry{
 pub fn prepare(programs:Vec<Arc<OwnedProgram>>,config:&Config,check_only:bool)->Result<Self,String>{
  if !cfg!(all(windows,target_pointer_width="64")){return Err("native Owned checkpoints currently require 64-bit Windows; other platforms remain pending".into());}
  if config.segment_fuel==0||config.segment_fuel>1_000_000{return Err("native scheduling fuel must be 1..1000000".into());}
  struct Definition{program:usize,root:Option<(String,usize)>,helper:String}
  let mut functions=Vec::new();let mut definitions=Vec::new();let mut unique=std::collections::HashSet::new();let mut entries=0;
  for program in programs.into_iter().filter(|p|unique.insert(key(p))){
   let mut helpers=BTreeMap::<String,Function>::new();
   for(name,plan)in program.functions(){
    for helper in plan.helpers(){if let Some(old)=helpers.insert(helper.name.clone(),helper.clone()){if old!=*helper{return Err("conflicting native helper definitions".into());}}}
    for(index,segment)in plan.segments().iter().enumerate(){
     definitions.push(Definition{program:key(&program),root:Some((name.clone(),index)),helper:String::new()});functions.push(segment.function.clone());entries+=1;
    }
   }
   for(name,helper)in helpers{definitions.push(Definition{program:key(&program),root:None,helper:name});functions.push(helper);}
  }
  let compiled=checkpoints::emit(&functions).map_err(|e|e.0)?;let ir=compiled.ir;let ir_bytes=ir.len();
  if check_only{return Ok(Self{engines:HashMap::new(),module:None,ir_bytes,entries});}
  let module=Arc::new(compile(&ir,compiled.checkpoints.len(),config)?);let mut engines=HashMap::<usize,Arc<Engine>>::new();
  for definition in &definitions{
   let engine=engines.entry(definition.program).or_insert_with(||Arc::new(Engine{module:Arc::clone(&module),entries:HashMap::new(),helpers:HashMap::new()}));
   let engine=Arc::get_mut(engine).unwrap();if let Some(root)=&definition.root{engine.entries.insert(root.clone(),HashMap::new());}else{engine.helpers.insert(definition.helper.clone(),HashMap::new());}
  }
  for(slot,plan)in compiled.checkpoints.into_iter().enumerate(){
   let definition=&definitions[plan.function];let symbol=format!("ucell_native_checkpoint_{slot}\0");
   let entry=unsafe{*module._library.get::<Entry>(symbol.as_bytes()).map_err(|e|e.to_string())?};
   let engine=Arc::get_mut(engines.get_mut(&definition.program).unwrap()).unwrap();
   let body=if let Some(root)=&definition.root{engine.entries.get_mut(root).unwrap()}else{engine.helpers.get_mut(&definition.helper).unwrap()};
   if body.insert((plan.block,plan.operation),Compiled{entry,plan}).is_some(){return Err("duplicate native checkpoint PC".into());}
  }
  // The loaded module and checkpoint metadata own everything needed to run.
  // Keep only the size for reports; compile() already archived the IR on disk.
  Ok(Self{engines,module:Some(module),ir_bytes,entries})
 }
 pub(crate) fn engine(&self,program:&Arc<OwnedProgram>)->Result<Arc<Engine>,String>{self.engines.get(&key(program)).cloned().ok_or_else(||"compiled native program missing".into())}
 pub fn write_usage(&self)->Result<(),String>{if let Some(module)=&self.module{std::fs::write(module.config.directory.join("usage.json"),format!("{{\"backend\":\"llvm-owned-checkpoints-v2\",\"segments\":{},\"executions\":{},\"schedulingFuelLimit\":{},\"checkpointMaxOperations\":{},\"yields\":{},\"controlSteps\":{},\"resumeState\":\"host-pc-logical-registers\",\"fallback\":false}}\n",self.entries,module.calls.load(Ordering::Relaxed),module.config.segment_fuel,checkpoints::MAX_OPERATIONS,module.yields.load(Ordering::Relaxed),module.controls.load(Ordering::Relaxed))).map_err(|e|e.to_string())?;}Ok(())}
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
    let status = cargo
        .arg("--manifest-path")
        .arg(manifest)
        .arg("--target-dir")
        .arg(&target)
        .status()
        .map_err(|error| format!("native value runtime build: {error}"))?;
    if !status.success() {
        return Err(format!("native value runtime build exited with {status}"));
    }
    require_file(target.join(profile).join(filename))
}

fn compile(ir:&str,entries:usize,config:&Config)->Result<Module,String>{
 use sha2::{Digest,Sha256};
 let directory=config.directory.canonicalize().or_else(|_|{std::fs::create_dir_all(&config.directory)?;config.directory.canonicalize()}).map_err(|e|e.to_string())?;
 static NEXT:AtomicU64=AtomicU64::new(1);let serial=NEXT.fetch_update(Ordering::Relaxed,Ordering::Relaxed,|n|n.checked_add(1)).map_err(|_|"native image identity exhausted")?;
 let digest=format!("{:x}",Sha256::digest(ir.as_bytes()));let stem=format!("segments-{}-{}-{serial}",&digest[..16],std::process::id());let ll=directory.join(format!("{stem}.ll"));std::fs::write(&ll,ir).map_err(|e|e.to_string())?;
 let library=value_runtime_library()?;
 let output=directory.join(format!("{stem}{}",if cfg!(windows){".dll"}else{".so"}));
 let mut clang=Command::new(std::env::var_os("UCELL_CLANG").unwrap_or_else(||"clang".into()));
 clang.args(["-shared","-O1","-x","ir"]).arg(&ll).args(["-x","none"]).arg(&library);
 if cfg!(windows){
  let def=directory.join(format!("{stem}.def"));let mut exports="EXPORTS\nucell_native_begin_v2\nucell_native_end_v1\n".to_owned();
  #[cfg(feature="native-memory-audit")]exports.push_str("ucell_native_audit_v1\n");
  for i in 0..entries{exports.push_str(&format!("ucell_native_checkpoint_{i}\n"));}std::fs::write(&def,exports).map_err(|e|e.to_string())?;
  clang.arg("-fms-runtime-lib=dll").arg(format!("-Wl,/DEF:{}",def.display()));for name in ["kernel32","userenv","ws2_32","bcrypt","ntdll","advapi32"]{clang.arg(format!("-l{name}"));}
  #[cfg(feature="native-memory-audit")]if std::env::var_os("UCELL_NATIVE_AUDIT_PDB").is_some(){clang.arg("-Wl,/DEBUG:FULL");}
 }else{clang.args(["-ldl","-lpthread","-lm"]);}
 let status=clang.arg("-o").arg(&output).status().map_err(|e|e.to_string())?;if !status.success(){return Err(format!("native segment clang exited with {status}"));}
 let library=unsafe{Library::new(output).map_err(|e|e.to_string())?};
 #[cfg(feature="native-memory-audit")]
 let audit={
  type Install=unsafe extern "C" fn(ucell_value_runtime::audit::Observer,u64);
  let install=unsafe{*library.get::<Install>(b"ucell_native_audit_v1\0").map_err(|e|format!("native audit export missing: {e}; use a native-memory-audit value runtime"))?};
  let lifetime=ucell_value_runtime::audit::ImageLifetime::new(serial);
  unsafe{install(ucell_value_runtime::audit::host_observer(),serial);}
  lifetime
 };
 let begin=unsafe{*library.get::<Begin>(b"ucell_native_begin_v2\0").map_err(|e|e.to_string())?};let end=unsafe{*library.get::<End>(b"ucell_native_end_v1\0").map_err(|e|e.to_string())?};
 Ok(Module{_library:library,begin,end,calls:AtomicU64::new(0),yields:AtomicU64::new(0),controls:AtomicU64::new(0),config:Config{directory,..config.clone()},#[cfg(feature="native-memory-audit")]_audit:audit})
}
#[cfg(all(test,windows,target_pointer_width="64"))]
#[path="native_resume_tests.rs"]mod resume_tests;
