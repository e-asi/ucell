//! Local integration gate: .cer -> LLVM DLL -> signed ARB -> VM native
//! Actors -> group pause -> v2 migration/cutover -> same Actor addresses.
//! Uses a PUBLIC DEVELOPMENT KEY solely for locally built test artifacts.
use std::collections::HashMap;
use std::path::{Path,PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::mpsc::{TryRecvError,sync_channel};
use std::time::{Duration,Instant};
use ed25519_dalek::SigningKey;
use ucell_cache::ImageCache;
use ucell_nested_vm::actor::ActorPlan;
use ucell_nested_vm::vm_actor_cooperative::CooperativeVmActor;
use ucell_nested_vm::vm_actor_upgrade_batch::{CooperativeBatchError,PausedCooperativeUpgradeBatch};
use ucell_release::{prepare_signed_stackless,PreparedStacklessRelease};
use ucell_runtime::{ActorDecision,Vm};
use ucell_schema::Value as WireValue;
use ucellc_mir::sum_layout::Value;
use ucellc_parser::parse;

const KEY_ID:&str="LOCAL-NATIVE-TEST-ONLY";
const LIB_NAME:&str=if cfg!(windows){"actor-stackless.dll"}else{"actor-stackless.so"};
const MODULE:&str=if cfg!(windows){"native/actor-stackless.dll"}else{"native/actor-stackless.so"};
const TIMEOUT:Duration=Duration::from_secs(5);

fn signed_release(
    compiler:&Path,build:(&str,&Path),run:&Path,version:u32,
    target:&str,plan:&ActorPlan,cache:&ImageCache,
)->Result<PreparedStacklessRelease,String>{
    let (filename,project)=build;
    let source=Path::new(env!("CARGO_MANIFEST_DIR")).join(filename);
    let package=run.join(Path::new(filename).with_extension("arb"));
    let status=Command::new(compiler).arg("actor-arb-sign")
        .arg(source).arg("Counter").arg(version.to_string())
        .arg("stackless").arg(project).arg(project.join(LIB_NAME))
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
    let args=std::env::args_os().skip(1).map(PathBuf::from).collect::<Vec<_>>();
    if !(4..=5).contains(&args.len()){
        return Err("usage: native_hot_upgrade UCELLC V1_PROJECT V2_PROJECT NEW_RUN_DIR [CODE_CHANGE_PROJECT]".into());
    }
    let compiler=args[0].canonicalize().map_err(|e|e.to_string())?;
    let v1=args[1].canonicalize().map_err(|e|e.to_string())?;
    let v2=args[2].canonicalize().map_err(|e|e.to_string())?;
    std::fs::create_dir(&args[3]).map_err(|e|format!("new run directory: {e}"))?;
    let run=args[3].canonicalize().map_err(|e|e.to_string())?;
    // Intentionally public fixture key, written outside generated projects.
    let key_path=run.join("development-only.key");
    std::fs::write(&key_path,[83;32]).map_err(|e|e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&key_path,std::fs::Permissions::from_mode(0o600)).map_err(|e|e.to_string())?;
    }
    let old=Arc::new(ActorPlan::compile(
        &parse(include_str!("../../program.cer")).map_err(|e|format!("{e:?}"))?,
        "Counter",1,
    ).map_err(|e|format!("{e:?}"))?);
    let next=Arc::new(ActorPlan::compile(
        &parse(include_str!("../../program-v2.cer")).map_err(|e|format!("{e:?}"))?,
        "Counter",2,
    ).map_err(|e|format!("{e:?}"))?);
    let cache=ImageCache::open(&run.join("cache")).map_err(|e|format!("{e:?}"))?;
    let target=if cfg!(windows){"x86_64-pc-windows-msvc"}else{"x86_64-unknown-linux-gnu"};
    let previous=signed_release(&compiler,("program.cer",&v1),&run,1,target,&old,&cache)?;
    let updated=signed_release(&compiler,("program-v2.cer",&v2),&run,2,target,&next,&cache)?;
    if let Some(migration)=args.get(4){
        let migration=migration.canonicalize().map_err(|e|e.to_string())?;
        let source=include_str!("../../program-code-change.cer");
        let caller_source=source.replace("old.count >= 50","old.count >= 0");
        let caller_plan=Arc::new(ActorPlan::compile_source(&caller_source,"caller.cer","Counter",2)
            .map_err(|e|format!("compile caller plan: {e:?}"))?);
        let migrated=signed_release(&compiler,("program-code-change.cer",&migration),&run,2,target,&caller_plan,&cache)?;
        verify_code_change(&previous,&migrated,&old,&caller_plan)?;
    }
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
        let rx=actor.try_call(1,vec![Value::U64(value)]).map_err(|e|format!("{e:?}"))?;
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap(),Ok(WireValue::U64(value)));
        let rx=actor.try_call(2,vec![]).map_err(|e|format!("{e:?}"))?;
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
    assert!(first.try_call(1,vec![Value::U64(99)]).is_err());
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
        let rx=actor.try_call(1,vec![Value::U64(value)]).map_err(|e|format!("{e:?}"))?;
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap(),Ok(WireValue::U64(value)));
        let rx=actor.try_call(2,vec![]).map_err(|e|format!("{e:?}"))?;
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
        let rx=actor.try_call(1,vec![Value::U64(value)]).map_err(|e|format!("{e:?}"))?;
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap(),Ok(WireValue::U64(old_value)));
        let rx=actor.try_call(2,vec![]).map_err(|e|format!("{e:?}"))?;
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

fn await_boundary(batch:&PausedCooperativeUpgradeBatch<'_>)->Result<(),String>{
    let deadline=Instant::now()+TIMEOUT;
    while !batch.all_quiescent(){
        if Instant::now()>=deadline{return Err("native Actor safepoint timeout".into());}
        std::thread::yield_now();
    }
    Ok(())
}

fn with_worker_blocked<T>(vm:&Vm,action:impl FnOnce()->T)->T{
    let (entered,ready)=sync_channel(0);
    let (release,wait)=sync_channel(0);
    let blocker=vm.spawn(1,move |(),_|{
        entered.send(()).unwrap();
        wait.recv_timeout(TIMEOUT).unwrap();
        ActorDecision::Continue
    }).unwrap();
    blocker.try_send(()).unwrap();
    ready.recv_timeout(TIMEOUT).unwrap();
    let result=action();
    release.send(()).unwrap();
    result
}

fn verify_code_change(
    previous:&PreparedStacklessRelease,updated:&PreparedStacklessRelease,
    old:&Arc<ActorPlan>,caller_plan:&Arc<ActorPlan>,
)->Result<(),String>{
    let mut vm=Vm::new(1,1).map_err(|e|format!("migration VM: {e:?}"))?;
    let spawn=||{
        // SAFETY: only the fixture's authenticated DLL and full manifest are loaded.
        unsafe{previous.spawn_actor_all(&vm,8,Arc::clone(old),old.contract().state_initial.clone(),1)}
            .map_err(|e|format!("spawn Counter: {e:?}"))
    };
    let first=spawn()?;
    let second=spawn()?;
    let identities=[first.actor().id(),second.actor().id()];
    let put=|actor:&CooperativeVmActor,value|actor.try_call(1,vec![Value::U64(value)]).unwrap();
    let get=|actor:&CooperativeVmActor|actor.try_call(2,vec![]).unwrap();
    assert_eq!(put(&first,17).recv_timeout(TIMEOUT).unwrap(),Ok(WireValue::U64(17)));
    assert_eq!(put(&second,99).recv_timeout(TIMEOUT).unwrap(),Ok(WireValue::U64(99)));
    let pending_reply=get(&first);
    assert_eq!(get(&first).recv_timeout(TIMEOUT).unwrap(),Ok(WireValue::U64(17)));
    let original=[first.store().snapshot(),second.store().snapshot()];
    let (mut batch,queued_put,queued_get)=with_worker_blocked(&vm,||{
        let replies=(put(&first,19),get(&first));
        (PausedCooperativeUpgradeBatch::acquire_preserving_mailboxes(&[&first,&second]).unwrap(),replies.0,replies.1)
    });
    await_boundary(&batch)?;
    assert_eq!(first.actor().status().pending,2);
    // SAFETY: signed DLL, validated native entrypoints and authenticated migration source.
    let result=unsafe{updated.upgrade_paused_group_all(&mut batch,Arc::clone(caller_plan))};
    let Err(CooperativeBatchError::Partial{completed:0,cause})=result else{
        panic!("second Counter's code_change must fail before cutover: {result:?}");
    };
    assert!(format!("{cause:?}").contains("count rejected"),"{cause:?}");
    assert_eq!(batch.completed(),0);
    assert_eq!([first.store().snapshot(),second.store().snapshot()],original);
    assert_eq!(first.current_code_image().version,1);
    assert_eq!(second.current_code_image().version,1);
    assert_eq!(queued_put.try_recv(),Err(TryRecvError::Empty));
    assert_eq!(queued_get.try_recv(),Err(TryRecvError::Empty));
    assert_eq!(batch.cancel().unwrap(),2);
    assert_eq!(queued_put.recv_timeout(TIMEOUT).unwrap(),Ok(WireValue::U64(19)));
    assert_eq!(queued_get.recv_timeout(TIMEOUT).unwrap(),Ok(WireValue::U64(19)));
    assert_eq!(put(&second,5).recv_timeout(TIMEOUT).unwrap(),Ok(WireValue::U64(5)));

    let (mut batch,queued_put,queued_get)=with_worker_blocked(&vm,||{
        let replies=(put(&first,30),get(&first));
        (PausedCooperativeUpgradeBatch::acquire_preserving_mailboxes(&[&first,&second]).unwrap(),replies.0,replies.1)
    });
    await_boundary(&batch)?;
    assert_eq!(first.actor().status().pending,2);
    // The caller's plan would reject all inputs. Only the ARB's signed hook may run.
    let updates=unsafe{updated.upgrade_paused_group_all(&mut batch,Arc::clone(caller_plan))}
        .map_err(|e|format!("signed code_change retry: {e:?}"))?;
    assert_eq!(updates.len(),2);
    assert_eq!(queued_put.try_recv(),Err(TryRecvError::Empty));
    assert_eq!(queued_get.try_recv(),Err(TryRecvError::Empty));
    assert_eq!(batch.resume_all().map_err(|(e,_)|format!("resume: {e:?}"))?,2);
    assert_eq!(queued_put.recv_timeout(TIMEOUT).unwrap(),Ok(WireValue::U64(19)));
    assert_eq!(queued_get.recv_timeout(TIMEOUT).unwrap(),Ok(WireValue::U64(30)));
    assert_eq!(pending_reply.recv_timeout(TIMEOUT).unwrap(),Ok(WireValue::U64(17)));
    for (index,actor,value) in [(0,&first,30),(1,&second,5)]{
        assert_eq!(actor.actor().id(),identities[index]);
        assert_eq!(actor.current_code_image().version,2);
        let (_,state)=actor.store().snapshot();
        assert_eq!(caller_plan.contract().read_state_field(&state,1).unwrap(),Value::Some(Box::new(Value::U64(value))));
    }
    vm.shutdown();
    println!("signed stackless code_change: rename and type change, group rollback/retry, FIFO and unread replies preserved");
    Ok(())
}
