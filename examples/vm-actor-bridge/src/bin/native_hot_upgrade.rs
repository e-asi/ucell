//! Local integration gate: .cer -> LLVM DLL -> signed ARB -> VM native
//! Actors -> group pause -> v2 migration/cutover -> same Actor addresses.
//! Uses a PUBLIC DEVELOPMENT KEY solely for locally built test artifacts.
use std::collections::HashMap;
use std::path::{Path,PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration,Instant};
use ed25519_dalek::SigningKey;
use ucell_cache::ImageCache;
use ucell_nested_vm::actor::ActorPlan;
use ucell_nested_vm::vm_actor_upgrade_batch::PausedCooperativeUpgradeBatch;
use ucell_release::{prepare_signed_stackless,PreparedStacklessRelease};
use ucell_runtime::Vm;
use ucell_schema::Value as WireValue;
use ucellc_mir::sum_layout::Value;
use ucellc_parser::parse;

const KEY_ID:&str="LOCAL-NATIVE-TEST-ONLY";
const MODULE:&str="native/actor-stackless.dll";

fn signed_release(
    compiler:&Path,project:&Path,run:&Path,version:u32,
    target:&str,plan:&ActorPlan,cache:&ImageCache,
)->Result<PreparedStacklessRelease,String>{
    let source=Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(if version==1{"program.cer"}else{"program-v2.cer"});
    let package=run.join(format!("counter-v{version}.arb"));
    let status=Command::new(compiler).arg("actor-arb-sign")
        .arg(source).arg("Counter").arg(version.to_string())
        .arg("stackless").arg(project).arg(project.join("actor-stackless.dll"))
        .arg(target).arg(KEY_ID).arg(run.join("development-only.key"))
        .arg(version.to_string()).arg(&package)
        .status().map_err(|e|format!("launch compiler signer: {e}"))?;
    if !status.success(){return Err(format!("sign v{version}: {status}"));}
    let bytes=std::fs::read(package).map_err(|e|e.to_string())?;
    let signer=SigningKey::from_bytes(&[83;32]);
    let keys=HashMap::from([(KEY_ID.to_owned(),signer.verifying_key())]);
    // SAFETY: this gate loads only its locally generated LLVM artifacts
    // from operator-controlled paths. The test key is not production trust.
    let prepared=unsafe{prepare_signed_stackless(
        &bytes,&keys,version as u64,target,MODULE,version as u64,
        "Counter",plan,cache,
    )}.map_err(|e|format!("prepare native v{version}: {e:?}"))?;
    let mut damaged=bytes;
    *damaged.last_mut().ok_or("empty ARB")?^=1;
    // Signature failure must be detected before loading altered code.
    assert!(unsafe{prepare_signed_stackless(
        &damaged,&keys,version as u64,target,MODULE,version as u64,
        "Counter",plan,cache,
    )}.is_err());
    Ok(prepared)
}

fn main()->Result<(),String>{
    if !cfg!(windows){return Err("this integration gate expects Windows DLLs".into());}
    let args=std::env::args_os().skip(1).map(PathBuf::from).collect::<Vec<_>>();
    if args.len()!=4{
        return Err("usage: native_hot_upgrade UCELLC V1_PROJECT V2_PROJECT NEW_RUN_DIR".into());
    }
    let compiler=args[0].canonicalize().map_err(|e|e.to_string())?;
    let v1=args[1].canonicalize().map_err(|e|e.to_string())?;
    let v2=args[2].canonicalize().map_err(|e|e.to_string())?;
    std::fs::create_dir(&args[3]).map_err(|e|format!("new run directory: {e}"))?;
    let run=args[3].canonicalize().map_err(|e|e.to_string())?;
    // Intentionally public fixture key, written outside generated projects.
    std::fs::write(run.join("development-only.key"),[83;32]).map_err(|e|e.to_string())?;
    let old=Arc::new(ActorPlan::compile(
        &parse(include_str!("../../program.cer")).map_err(|e|format!("{e:?}"))?,
        "Counter",1,
    ).map_err(|e|format!("{e:?}"))?);
    let next=Arc::new(ActorPlan::compile(
        &parse(include_str!("../../program-v2.cer")).map_err(|e|format!("{e:?}"))?,
        "Counter",2,
    ).map_err(|e|format!("{e:?}"))?);
    let cache=ImageCache::open(&run.join("cache")).map_err(|e|format!("{e:?}"))?;
    let target="x86_64-pc-windows-msvc";
    let previous=signed_release(&compiler,&v1,&run,1,target,&old,&cache)?;
    let updated=signed_release(&compiler,&v2,&run,2,target,&next,&cache)?;
    let old_pin=Arc::downgrade(&previous.image());
    let mut vm=Vm::new(2,1).map_err(|e|format!("{e:?}"))?;
    // SAFETY: PreparedStacklessRelease checked the signatures, source
    // contracts, frame fingerprints and every entrypoint before spawn.
    let first=unsafe{previous.spawn_actor_all(
        &vm,8,Arc::clone(&old),old.contract().state_initial.clone(),1,
    )}.map_err(|e|format!("{e:?}"))?;
    let second=unsafe{previous.spawn_actor_all(
        &vm,8,Arc::clone(&old),old.contract().state_initial.clone(),1,
    )}.map_err(|e|format!("{e:?}"))?;
    let identities=[first.actor().id(),second.actor().id()];
    for (actor,value) in [(&first,17),(&second,28)]{
        let rx=actor.try_call(7,vec![Value::U64(value)]).map_err(|e|format!("{e:?}"))?;
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap(),Ok(WireValue::U64(value)));
        let rx=actor.try_call(8,vec![]).map_err(|e|format!("{e:?}"))?;
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap(),Ok(WireValue::U64(value)));
        let revision=actor.store().snapshot().0;
        let rejected=actor.try_call(999,vec![]).map_err(|e|format!("{e:?}"))?;
        assert!(rejected.recv_timeout(Duration::from_secs(5)).unwrap().is_err());
        assert_eq!(actor.store().snapshot().0,revision);
    }
    let mut batch=PausedCooperativeUpgradeBatch::acquire(&[&first,&second])
        .map_err(|e|format!("{e:?}"))?;
    let deadline=Instant::now()+Duration::from_secs(5);
    while !batch.all_quiescent(){
        if Instant::now()>=deadline{return Err("native Actor safepoint timeout".into());}
        std::thread::yield_now();
    }
    assert!(first.try_call(7,vec![Value::U64(99)]).is_err());
    // SAFETY: the target's descriptor and native CodeImage come from
    // the same authenticated, locally built v2 release.
    let migrated=unsafe{updated.upgrade_paused_group_all(&mut batch,Arc::clone(&next))}
        .map_err(|e|format!("native group cutover: {e:?}"))?;
    assert_eq!(migrated.len(),2);
    // Revert before publication, then actually invoke the old native
    // Handler. A rollback must restore its entrypoint as well as state.
    assert_eq!(batch.rollback_all().map_err(|e|format!("rollback: {e:?}"))?,2);
    assert_eq!(batch.cancel().map_err(|e|format!("cancel pause: {e:?}"))?,2);
    for (actor,value) in [(&first,25),(&second,56)]{
        assert_eq!(actor.current_code_image().version,1);
        let rx=actor.try_call(7,vec![Value::U64(value)]).map_err(|e|format!("{e:?}"))?;
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap(),Ok(WireValue::U64(value)));
        let rx=actor.try_call(8,vec![]).map_err(|e|format!("{e:?}"))?;
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap(),Ok(WireValue::U64(value)));
        assert_eq!(actor.store().snapshot().0,6);
    }
    let mut batch=PausedCooperativeUpgradeBatch::acquire(&[&first,&second])
        .map_err(|e|format!("{e:?}"))?;
    let deadline=Instant::now()+Duration::from_secs(5);
    while !batch.all_quiescent(){
        if Instant::now()>=deadline{return Err("native retry safepoint timeout".into());}
        std::thread::yield_now();
    }
    // SAFETY: retry the same authenticated v2 release after rollback.
    assert_eq!(unsafe{updated.upgrade_paused_group_all(&mut batch,Arc::clone(&next))}
        .map_err(|e|format!("retry cutover: {e:?}"))?.len(),2);
    assert_eq!(batch.resume_all().map_err(|(e,_)|format!("resume: {e:?}"))?,2);
    drop(previous);
    assert!(old_pin.upgrade().is_none(),"retired native CodeImage must be released");
    for (index,actor,value,old_value) in [(0,&first,33,25),(1,&second,70,56)]{
        assert_eq!(actor.actor().id(),identities[index]);
        assert_eq!(actor.current_code_image().version,2);
        let rx=actor.try_call(7,vec![Value::U64(value)]).map_err(|e|format!("{e:?}"))?;
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap(),Ok(WireValue::U64(old_value)));
        let rx=actor.try_call(8,vec![]).map_err(|e|format!("{e:?}"))?;
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap(),Ok(WireValue::U64(old_value)));
        let (revision,state)=actor.store().snapshot();
        assert_eq!(revision,9);
        assert_eq!(next.contract().read_state_field(&state,1).unwrap(),Value::U64(value));
        assert_eq!(next.contract().read_state_field(&state,2).unwrap(),Value::U64(old_value));
        assert!(actor.executed_slices()>2,"native execution must span multiple quanta");
    }
    vm.shutdown();
    println!("native v1 -> v2: 2 Actors x 2 Handlers, rollback/retry, same addresses, migrated state, old CodeImage released");
    Ok(())
}
