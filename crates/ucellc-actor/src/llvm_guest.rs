//! Native LLVM scalar Actor bodies with canonical Rust GuestV1 bridge.
//! .cer Actor syntax -> scalar CFG MIR -> native LLVM object -> same
//! versioned GuestV1 ABI and Schema-owned state/message wire format.
//! No Rust interpreter executes Handler arithmetic on this path.
use std::path::Path;
use ucellc_parser::{Item,Program};
use ucellc_mir::lower_actor_handler;
use ucellc_llvm::emit_actor_core;
use super::{GeneratedActor,CodegenError,generate_llvm_base};

pub struct LlvmActor{
    pub generated:GeneratedActor,
    pub llvm_ir:String,
    pub build_script:String,
}
pub fn generate(
    program:&Program,actor_name:&str,version:u32,root:&Path
)->Result<LlvmActor,CodegenError>{
    let mut generated=generate_llvm_base(program,actor_name,version,root)?;
    let actor=program.items.iter().find_map(|item|match item{
        Item::Actor(a) if a.name==actor_name=>Some(a),_=>None,
    }).ok_or_else(||CodegenError("native Actor is missing".into()))?;
    if actor.handlers.is_empty(){
        return Err(CodegenError("native Actor has no handlers to compile".into()));
    }
    let mut llvm_ir=String::new();
    for handler in &actor.handlers{
        let mir=lower_actor_handler(actor,handler)
            .map_err(|e|CodegenError(format!(
                "Actor {}.{}: {}",actor.name,handler.name,e.message
            )))?;
        let native=emit_actor_core(&mir,actor.state.len())
            .map_err(|e|CodegenError(e.0))?;
        if llvm_ir.is_empty(){
            llvm_ir.push_str(&native);
        }else{
            // The module declarations appear only once. Each Handler
            // adds exactly one distinct, native, strongly typed body.
            let start=native.find("define i32 @").ok_or_else(||CodegenError(
                "LLVM Actor body has no defined native symbol".into()
            ))?;
            llvm_ir.push_str("\n");
            llvm_ir.push_str(&native[start..]);
        }
    }
    const EDITION:&str="edition = \"2021\"";
    if !generated.cargo_toml.contains(EDITION){
        return Err(CodegenError("Actor generated Cargo manifest has no edition".into()));
    }
    generated.cargo_toml=generated.cargo_toml.replacen(
        EDITION,"edition = \"2021\"\nbuild = \"build.rs\"",1
    );
    generated.schema_description.push_str(
        "profile=LLVM native scalar Actor handlers, canonical GuestV1 Rust bridge\n"
    );
    let build_script=r###"
use std::{env,path::PathBuf,process::Command};
fn main(){
 println!("cargo:rerun-if-changed=actor.ll");
 println!("cargo:rerun-if-env-changed=UCELL_CLANG");
 let root=PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("manifest"));
 let out=PathBuf::from(env::var_os("OUT_DIR").expect("output"));
 let target=env::var("TARGET").expect("cargo target");
 let windows=target.contains("-windows-");
 let object=out.join(if windows{"actor.obj"}else{"actor.o"});
 let compiler=env::var("UCELL_CLANG").unwrap_or_else(|_|"clang".into());
 let mut clang=Command::new(&compiler);
 clang.arg(format!("--target={target}")).arg("-O2");
 if !windows{clang.arg("-fPIC");}
 let result=clang.arg("-c").arg("-x").arg("ir")
  .arg(root.join("actor.ll")).arg("-o").arg(&object)
  .status().unwrap_or_else(|error|panic!("cannot run LLVM clang {compiler}: {error}"));
 if !result.success(){panic!("clang failed to compile Actor native IR for {target}");}
 // Link this native object to the SAME cdylib CodeImage as its ABI shim.
 println!("cargo:rustc-link-arg-cdylib={}",object.display());
}
"###.to_owned();
    Ok(LlvmActor{generated,llvm_ir,build_script})
}

#[cfg(test)]
mod tests{
    use super::*;
    use ucellc_parser::parse;
    #[test]
    fn native_actor_llvm_body_and_guest_v1_export_share_versioned_schema(){
        let program=parse("module game; actor Bank { state { @id(1) gold:i64=3, @id(2) active:bool=true } on @id(1) Deposit(n:i64)->i64 { if state.active { state.gold += n; } return state.gold; } }").unwrap();
        let built=generate(&program,"Bank",7,Path::new("/tmp/ucell")).unwrap();
        assert!(built.llvm_ir.contains("define i32 @ucell_actor_Bank_Deposit_core("));
        assert!(built.llvm_ir.contains("ret i32 3"));
        assert!(!built.llvm_ir.contains("call void @llvm.trap()"));
        assert!(built.generated.source.contains("ucell_guest_v1"));
        assert!(built.generated.source.contains("let native_status=unsafe{ucell_actor_Bank_Deposit_core("));
        assert!(built.generated.source.contains("if native_status!=0 {return Err(native_status);}"));
        assert!(built.generated.source.contains("field_gold=native_out_0;"));
        assert!(built.generated.source.contains("STATE_VERSION:u32 = 7"));
        assert!(built.generated.cargo_toml.contains("build = \"build.rs\""));
        assert!(built.build_script.contains("cargo:rustc-link-arg-cdylib"));
        assert!(built.generated.schema.fields.len()==2);
    }
    #[test]
    fn unsupported_actor_async_and_calls_are_explicitly_rejected(){
        let program=parse("actor A { state { @id(1) x:i64=1 } on @id(1) Foo()->i64 { return bar(1); } }").unwrap();
        assert!(generate(&program,"A",1,Path::new("/tmp")).is_err());
        let program=parse("actor A { state { @id(1) x:i64=1 } async on @id(1) Foo()->i64 { return 1; } }").unwrap();
        assert!(generate(&program,"A",1,Path::new("/tmp")).is_err());
    }
    #[test]
    fn new_llvm_core_uses_exact_existing_actor_schema_and_message_catalog(){
        let ast=parse("module bank; actor Wallet { state { @id(1) balance:u64=100, @id(2) enabled:bool=true } on @id(1) Add(amount:u64)->u64 { if state.enabled { state.balance += amount; } return state.balance; } }").unwrap();
        let rust=crate::generate(&ast,"Wallet",5,Path::new("/tmp/ucell")).unwrap();
        let llvm=generate(&ast,"Wallet",5,Path::new("/tmp/ucell")).unwrap();
        assert_eq!(llvm.generated.initial_state,rust.initial_state);
        assert_eq!(llvm.generated.message_catalog,rust.message_catalog);
        assert_eq!(llvm.generated.schema,rust.schema);
        assert!(llvm.generated.source.contains("state_type_lo:TYPE_ID as u64"));
        assert!(llvm.generated.source.contains("state_schema:STATE_VERSION"));
        assert!(llvm.generated.source.contains("handle:Some(handle_guest),migrate:Some(migrate_guest)"));
        assert!(llvm.llvm_ir.contains("ret i32 3"));
        assert!(!llvm.llvm_ir.contains("call void @llvm.trap()"));
    }
    #[test]
    fn native_guest_short_circuit_uses_real_cfg_and_boolean_reply(){
        let ast=parse("actor A { state { @id(1) enabled:bool=true } on @id(1) Check(flag:bool)->bool { return flag && state.enabled; } }").unwrap();
        let built=generate(&ast,"A",1,Path::new("/tmp")).unwrap();
        assert!(built.llvm_ir.contains("br i1"));
        assert!(built.llvm_ir.contains("define i32 @ucell_actor_A_Check_core("));
        assert!(built.llvm_ir.contains("zext i1"));
        assert!(built.generated.source.contains("Value::Bool("));
    }
    #[test]
    fn multiple_actor_handlers_emit_independent_native_machine_bodies(){
        let program=parse("actor A { state { @id(1) n:u64=1 } on @id(1) Inc(v:u64)->u64 { state.n += v; return state.n; } on @id(2) Read()->u64 { return state.n; } }").unwrap();
        let built=generate(&program,"A",1,Path::new("/tmp")).unwrap();
        assert_eq!(built.llvm_ir.matches("define i32 @ucell_actor_A_").count(),2);
        assert_eq!(built.llvm_ir.matches("declare { i64, i1 } @llvm.uadd").count(),1);
        assert!(built.generated.source.contains("ucell_actor_A_Inc_core"));
        assert!(built.generated.source.contains("ucell_actor_A_Read_core"));
    }
}
