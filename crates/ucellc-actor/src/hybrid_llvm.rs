//! One-CodeImage hybrid Actor profile (one LLVM async Handler and
//! one or more LLVM synchronous Handlers), with both public C ABI
//! entry points living in the SAME signed native library.
//! Experimental: explicit Host dispatch is still required for async.
use std::path::Path;
use ucellc_parser::{Item,Program};
use ucellc_native_async::actor_llvm;
use super::{CodegenError,GeneratedActor,llvm_guest};

pub struct HybridActor{
 pub generated:GeneratedActor,
 pub actor_llvm:String,
 pub async_llvm:String,
 pub build_script:String,
 pub async_contract:Vec<u8>,
 pub async_handler:String,
}
pub fn generate(
 program:&Program,actor_name:&str,version:u32,root:&Path
)->Result<HybridActor,CodegenError>{
 let actor=program.items.iter().find_map(|item|match item{
  Item::Actor(a) if a.name==actor_name=>Some(a),_=>None
 }).ok_or_else(||CodegenError(format!("unknown Actor: {actor_name}")))?;
 let sync=actor.handlers.iter().filter(|h|!h.is_async).count();
 let async_names=actor.handlers.iter().filter(|h|h.is_async)
  .map(|h|h.name.clone()).collect::<Vec<_>>();
 if sync==0||async_names.len()!=1{
  return Err(CodegenError(
   "hybrid LLVM Actor requires >=1 sync and exactly 1 async Handler".into()
  ));
 }
 let async_name=async_names[0].clone();
 // The synchronous core only sees synchronous handlers. The async
 // core is built separately from the FULL original program to
 // validate Actor-wide Handler ID uniqueness and snapshot fields.
 let mut sync_program=program.clone();
 for item in &mut sync_program.items{
  if let Item::Actor(actor)=item{
   if actor.name==actor_name{
    actor.handlers.retain(|handler|!handler.is_async);
   }
  }
 }
 let mut sync=llvm_guest::generate(
  &sync_program,actor_name,version,root
 )?;
 let async_project=actor_llvm::generate(
  program,actor_name,&async_name,version,root
 ).map_err(|error|CodegenError(error.0))?;
 if sync.generated.schema!=async_project.contract.schema||
    sync.generated.schema.type_id!=async_project.guest.generated.actor_type_id{
  return Err(CodegenError(
   "hybrid Actor native sync/async schema or type identity mismatch".into()
  ));
 }
 let mut async_source=async_project.guest.generated.source;
 // The async Guest generator normally exports a reject_sync GuestV1
 // entry for use as an independent async-only library. In a hybrid
 // image, the synchronous Actor is the SOLE public GuestV1 export.
 // Mask this private reject_sync entry before embedding the module.
 const SYNC_EXPORT:&str="#[no_mangle]\npub extern \"C\" fn ucell_guest_v1";
 if !async_source.contains(SYNC_EXPORT){
  return Err(CodegenError(
   "async Guest bridge changed its GuestV1 export signature".into()
  ));
 }
 async_source=async_source.replacen(
  SYNC_EXPORT,"pub extern \"C\" fn private_reject_sync_guest_v1",1
 );
 // Keep async bridge imports/type aliases/state declarations inside
 // a Rust module to prevent collisions with the sync GuestV1 shim.
 // #[no_mangle] on ucell_guest_async_v1 still exports globally.
 if !async_source.contains(
  "#[no_mangle]\npub extern \"C\" fn ucell_guest_async_v1"
 ){
  return Err(CodegenError(
   "async Guest bridge lacks GuestAsyncV1 export".into()
  ));
 }
 sync.generated.source.push_str(
  "\nmod __ucell_native_async_handler {\n"
 );
 sync.generated.source.push_str(&async_source);
 sync.generated.source.push_str("\n}\n");
 sync.generated.schema_description.push_str(&format!(
  "profile=LLVM hybrid Actor GuestV1 and GuestAsyncV1\nasync_handler={}\n",
  async_name
 ));
 let build_script=r###"
use std::{env,path::PathBuf,process::Command};
fn main(){
 println!("cargo:rerun-if-changed=actor.ll");
 println!("cargo:rerun-if-changed=machine.ll");
 println!("cargo:rerun-if-env-changed=UCELL_CLANG");
 let root=PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("manifest"));
 let out=PathBuf::from(env::var_os("OUT_DIR").expect("output"));
 let target=env::var("TARGET").expect("cargo target");
 let windows=target.contains("-windows-");
 let compiler=env::var("UCELL_CLANG").unwrap_or_else(|_|"clang".into());
 // Both native objects are mandatory and tied to one CDylib. No
 // guest callback survives by loading another mutable DLL.
 for (source,name) in [("actor.ll","actor"),("machine.ll","machine")]{
  let object=out.join(format!("{name}.{}",if windows{"obj"}else{"o"}));
  let mut clang=Command::new(&compiler);
  clang.arg(format!("--target={target}")).arg("-O2");
  if !windows{clang.arg("-fPIC");}
  let status=clang.arg("-c").arg("-x").arg("ir")
   .arg(root.join(source)).arg("-o").arg(&object)
   .status().unwrap_or_else(|e|panic!("cannot run clang for {source}: {e}"));
  if !status.success(){panic!("failed to compile native {source}");}
  println!("cargo:rustc-link-arg-cdylib={}",object.display());
 }
}
"###.to_string();
 Ok(HybridActor{
  generated:sync.generated,
  actor_llvm:sync.llvm_ir,
  async_llvm:async_project.guest.llvm_ir,
  build_script,
  async_contract:async_project.contract_bytes,
  async_handler:async_name,
 })
}

#[cfg(test)]
mod tests{
 use super::*;
 use ucellc_parser::parse;
 use ucell_schema::AsyncActorSnapshotContract;
 #[test]
 fn sync_and_async_actor_share_exact_type_identity_and_one_cdylib(){
  let code="module sample; actor Bank { state { @id(1) funds:u64=7 } on @id(1) Deposit(n:u64)->u64 { state.funds += n; return state.funds; } async on @id(2) Quote(extra:u64)->u64 { let n:u64=await pricing(state.funds+extra); return n; } }";
  let program=parse(code).unwrap();
  let output=generate(&program,"Bank",4,Path::new("/tmp/ucell")).unwrap();
  assert!(output.generated.source.contains(
   "pub extern \"C\" fn ucell_guest_v1"));
  assert!(output.generated.source.contains(
   "pub extern \"C\" fn ucell_guest_async_v1"));
  assert_eq!(output.generated.source.matches(
   "#[no_mangle]\npub extern \"C\" fn ucell_guest_v1"
  ).count(),1);
  assert_eq!(output.generated.source.matches(
   "#[no_mangle]\npub extern \"C\" fn ucell_guest_async_v1"
  ).count(),1);
  assert!(output.actor_llvm.contains("define i32 @ucell_actor_Bank_Deposit_core"));
  assert!(output.async_llvm.contains("define i32 @ucell_async_Bank_Quote_snapshot_async_step"));
  let contract=AsyncActorSnapshotContract::decode(&output.async_contract).unwrap();
  assert_eq!(contract.actor_type_id,output.generated.schema.type_id);
  assert_eq!(contract.schema_version,4);
  assert_eq!(contract.message_id,2);
  assert!(output.build_script.contains("actor.ll"));
  assert!(output.build_script.contains("machine.ll"));
 }
 #[test]
 fn hybrid_rejects_ambiguous_or_incomplete_handler_profiles(){
  let code="actor A { state { @id(1) n:u64=1 } async on @id(1) Read()->u64 { let n:u64=await fetch(state.n); return n; } }";
  let program=parse(code).unwrap();
  assert!(generate(&program,"A",1,Path::new("/tmp")).is_err());
  let code="actor A { state { @id(1) n:u64=1 } on @id(1) Read()->u64 { return state.n; } }";
  let program=parse(code).unwrap();
  assert!(generate(&program,"A",1,Path::new("/tmp")).is_err());
 }
}
