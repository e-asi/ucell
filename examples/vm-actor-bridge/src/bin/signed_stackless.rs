//! Signed ARB -> compiler-validated Stackless native CodeImage -> VM Actor.
//! This is an explicit integration example. Never load unverified DLL/SO.
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use ed25519_dalek::VerifyingKey;
use ucell_cache::ImageCache;
use ucell_nested_vm::actor::ActorPlan;
use ucell_release::prepare_signed_stackless;
use ucell_runtime::Vm;
use ucellc_mir::sum_layout::Value as TypedValue;
use ucellc_parser::parse;

fn main()->Result<(),String>{
    let args=std::env::args_os().collect::<Vec<_>>();
    if args.len()!=11{
        return Err(
            "usage: signed_stackless SOURCE.cer ACTOR VERSION RELEASE.arb \
             PUBKEY_RAW_32 KEY_ID TARGET MODULE_PATH CACHE_DIR HANDLER_ID".into()
        );
    }
    let source=PathBuf::from(&args[1]);
    let actor_name=args[2].to_str().ok_or("ACTOR must be UTF-8")?;
    let version=args[3].to_str().ok_or("VERSION must be UTF-8")?
        .parse::<u32>().map_err(|e|format!("VERSION: {e}"))?;
    let package=PathBuf::from(&args[4]);
    let key_file=PathBuf::from(&args[5]);
    let key_id=args[6].to_str().ok_or("KEY_ID must be UTF-8")?;
    let target=args[7].to_str().ok_or("TARGET must be UTF-8")?;
    let module=args[8].to_str().ok_or("MODULE_PATH must be UTF-8")?;
    let cache_dir=PathBuf::from(&args[9]);
    let handler=args[10].to_str().ok_or("HANDLER_ID must be UTF-8")?
        .parse::<u32>().map_err(|e|format!("HANDLER_ID: {e}"))?;

    let source=std::fs::read_to_string(source)
        .map_err(|e|format!("read .cer source: {e}"))?;
    let parsed=parse(&source).map_err(|errors|format!(
        "CER syntax errors: {errors:?}"
    ))?;
    let plan=Arc::new(ActorPlan::compile(&parsed,actor_name,version)
        .map_err(|e|format!("typed ActorPlan: {e:?}"))?);
    let key_bytes=std::fs::read(key_file)
        .map_err(|e|format!("read verifying key: {e}"))?;
    let raw:[u8;32]=key_bytes.try_into().map_err(|_|
        "PUBKEY_RAW_32 must contain exactly 32 raw public-key bytes"
    )?;
    let key=VerifyingKey::from_bytes(&raw)
        .map_err(|e|format!("invalid Ed25519 public key: {e}"))?;
    let keys=HashMap::from([(key_id.to_owned(),key)]);
    let bytes=std::fs::read(package)
        .map_err(|e|format!("read ARB: {e}"))?;
    let cache=ImageCache::open(&cache_dir)
        .map_err(|e|format!("private release cache: {e:?}"))?;

    // SAFETY: This EXAMPLE must run only in an operator-controlled
    // environment with trusted native signer(s), protected staging
    // and a vetted OS dependency closure. Verifying the ARB alone is
    // insufficient to sandbox its native machine code.
    let prepared=unsafe{prepare_signed_stackless(
        &bytes,&keys,1,target,module,version as u64,
        actor_name,&plan,&cache
    )}.map_err(|e|format!("verify and stage native image: {e:?}"))?;

    let mut vm=Vm::new(2,1)
        .map_err(|e|format!("start VM: {e:?}"))?;
    // SAFETY: the Handler's symbol, typed schema and frame layout
    // came from the same already-verified PreparedStacklessRelease.
    let actor=unsafe{prepared.spawn_actor(
        &vm,8,Arc::clone(&plan),
        plan.contract().state_initial.clone(),8,handler
    )}.map_err(|e|format!("spawn signed native Actor: {e:?}"))?;
    // This demonstration uses a Counter Put(u64) signature.
    let rx=actor.try_call(handler,vec![TypedValue::U64(42)])
        .map_err(|e|format!("VM Actor admission: {e:?}"))?;
    let result=rx.recv_timeout(Duration::from_secs(5))
        .map_err(|e|format!("native Handler deadline: {e}"))?
        .map_err(|e|format!("native Handler failed: {e:?}"))?;
    println!("verified ARB signer: {}",prepared.key_id());
    println!("release counter: {}",prepared.release_counter());
    println!("native Handler {handler} reply: {result:?}");
    vm.shutdown();
    Ok(())
}
