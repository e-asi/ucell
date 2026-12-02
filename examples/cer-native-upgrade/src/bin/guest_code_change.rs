//! Windows integration for actual compiler-produced, precompiled Guest ARBs.
use std::collections::HashMap;
use std::path::Path;
use std::sync::mpsc::sync_channel;
use std::time::{Duration,Instant};

use ed25519_dalek::SigningKey;
use sha2::{Digest,Sha256};
use ucell_app::{CallError,GuestBatchError,GuestError,VersionedActorRef};
use ucell_release::{CommitProgress,Error,ReleaseManager,RoutedActorMessage};
use ucell_runtime::{ActorDecision,Runtime};
use ucell_schema::{Field,Kind,Schema,Value,decode,encode};
use ucell_wire::WireEnvelope;

const TIMEOUT:Duration=Duration::from_secs(10);

fn schema(version:u32)->Schema{
    let digest=Sha256::digest(b"ucell.Actor.type_id.v1\0\0Checkpoint");
    let type_id=u128::from_le_bytes(digest[..16].try_into().unwrap());
    let (name,kind,default)=if version==1{
        ("count",Kind::U64,Value::U64(0))
    }else{
        ("enabled",Kind::Bool,Value::Bool(false))
    };
    let mut fields = vec![
        Field{id:if version==1{1}else{3},name:name.into(),kind,default:Some(default)},
        Field{id:2,name:"touched".into(),kind:Kind::Bool,default:Some(Value::Bool(false))},
    ];
    fields.sort_by_key(|field|field.id);
    Schema{type_id,version,fields}
}

fn record(fields:impl IntoIterator<Item=(u32,Value)>)->Value{
    Value::Record(fields.into_iter().collect())
}
fn request(id:u64,arg:Option<u64>)->Value{
    record([(0,Value::U64(id))].into_iter().chain(arg.map(|value|(1,Value::U64(value)))))
}
fn until<T>(mut progress:impl FnMut()->Option<T>)->T{
    let deadline=Instant::now()+TIMEOUT;
    loop{
        if let Some(result)=progress(){return result;}
        assert!(Instant::now()<deadline,"GuestV1 integration timed out");
        std::thread::sleep(Duration::from_millis(1));
    }
}
fn route_result(route:RoutedActorMessage,releases:&ReleaseManager,runtime:&Runtime)->Value{
    match route{
        RoutedActorMessage::Synchronous(receipt)=>receipt.wait(TIMEOUT).unwrap(),
        RoutedActorMessage::Asynchronous(mut pending)=>{
            let session=until(||pending.try_start_allocated(releases,runtime,8,128,|request,reply|{
                reply.reply(request.request_id,encode(&request.arguments[0]).unwrap()).unwrap();
            }).unwrap());
            decode(&session.recv_timeout(TIMEOUT).unwrap()).unwrap()
        }
    }
}

fn with_paused_queue<T>(
    runtime:&Runtime,releases:&ReleaseManager,actors:[&VersionedActorRef;2],
    target:[u8;32],queue:impl FnOnce()->T,
)->(Result<(),Error>,T){
    let (entered,ready)=sync_channel(0);
    let (release,wait)=sync_channel(0);
    let worker=runtime.spawn(1,move |(),_|{
        entered.send(()).unwrap();
        wait.recv_timeout(TIMEOUT).unwrap();
        ActorDecision::Stop
    }).unwrap();
    worker.try_send(()).unwrap();
    ready.recv_timeout(TIMEOUT).unwrap();
    let queued=queue();
    let result=std::thread::scope(|scope|{
        let migration=scope.spawn(||releases.migrate_actor_group(&actors,target,TIMEOUT));
        until(||actors.iter().all(|actor|actor.pause_requested()).then_some(()));
        release.send(()).unwrap();
        migration.join().unwrap()
    });
    (result,queued)
}

fn main(){
    let mut args=std::env::args().skip(1);
    let profile=args.next().unwrap();
    let directory=args.next().unwrap();
    let directory=Path::new(&directory);
    let key=SigningKey::from_bytes(&[73;32]);
    let target=if cfg!(windows){"x86_64-pc-windows-msvc"}else{"x86_64-unknown-linux-gnu"};
    let module=if cfg!(windows){"native/actor.dll"}else{"native/actor.so"};
    let releases=ReleaseManager::open(&directory.join("cache"),
        HashMap::from([("LOCAL-GUEST-TEST".into(),key.verifying_key())]),
        target.into(),1,4).unwrap();
    let prepare=|version|{
        let bundle=std::fs::read(directory.join(format!("v{version}.arb"))).unwrap();
        if version==2{
            let mut damaged=bundle.clone();
            *damaged.last_mut().unwrap()^=1;
            assert!(matches!(releases.prepare(&damaged,module,2,schema(2)),Err(Error::Package(_))));
        }
        releases.prepare(&bundle,module,u64::from(version),schema(version)).unwrap()
    };
    let old=prepare(1);
    let next=prepare(2);
    let program=releases.activate(old).unwrap();
    let mut runtime=Runtime::new(1,1).unwrap();
    let spawn=|count|ucell_app::spawn(&runtime,8,program.clone(),
        record([(1,Value::U64(count))])).unwrap();
    let first=spawn(17);
    let second=spawn(99);
    drop(program);
    let actors=[&first,&second];
    let identities=actors.map(VersionedActorRef::id);
    let routed=releases.bind_actor(&first);
    let has_async=profile!="sync";
    let read=||if has_async{request(3,Some(7))}else{request(2,None)};

    let unread=routed.send(read()).unwrap();
    // The unread route's old snapshot/reply precedes this mailbox barrier.
    first.submit_snapshot().unwrap().wait(TIMEOUT).unwrap();
    let in_flight=if has_async{
        let RoutedActorMessage::Asynchronous(mut pending)=routed.send(read()).unwrap() else{panic!("expected async Handler");};
        let (started,waiting)=sync_channel(1);
        let session=until(||{
            let started=started.clone();
            pending.try_start_allocated(&releases,&runtime,8,128,move |request,reply|{
                started.send((request.request_id,request.arguments[0].clone(),reply)).unwrap();
            }).unwrap()
        });
        Some((session,waiting.recv_timeout(TIMEOUT).unwrap()))
    }else{None};
    releases.activate(next).unwrap();
    let original=actors.map(|actor|actor.snapshot_ticket().unwrap());
    let (failed,queued)=with_paused_queue(&runtime,&releases,actors,next,||
        routed.send(read()).unwrap());
    assert!(matches!(&failed,Err(Error::Migration(reason)) if reason.contains("count rejected")),"{failed:?}");
    let old_reply=if has_async{24}else{17};
    assert_eq!(route_result(queued,&releases,&runtime),Value::U64(old_reply));
    let mut after_queued=original;
    if !has_async{after_queued[0].revision+=1;}
    assert_eq!(actors.map(|actor|actor.snapshot_ticket().unwrap()),after_queued);

    second.commit_ticket(second.snapshot_ticket().unwrap(),
        record([(1,Value::U64(0)),(2,Value::Bool(false))]),TIMEOUT).unwrap();
    let mut admitted_commit=None;
    if profile=="hybrid"{
        let RoutedActorMessage::Asynchronous(mut pending)=releases.bind_actor(&second)
            .send(request(4,None)).unwrap() else{panic!("expected Mark");};
        let (started,waiting)=sync_channel(1);
        let mut session=until(||{
            let started=started.clone();
            pending.try_start_for_commit_allocated(&releases,&runtime,8,128,move |request,reply|{
                started.send((request.request_id,reply)).unwrap();
            }).unwrap()
        });
        let (id,reply)=waiting.recv_timeout(TIMEOUT).unwrap();
        assert_eq!(releases.migrate_actor_group(&actors,next,Duration::from_millis(20)),
            Err(Error::Batch(GuestBatchError::TimedOut)));
        assert_eq!(actors.map(VersionedActorRef::version),[1,1]);
        reply.reply(id,encode(&Value::Bool(true)).unwrap()).unwrap();
        until(||match releases.poll_actor_async_patch(&mut session,4).unwrap(){
            CommitProgress::Committed(revision)=>Some(revision),
            _=>None,
        });
        let RoutedActorMessage::Asynchronous(pending)=routed.send(request(4,None)).unwrap()
            else{panic!("expected second Mark");};
        first.submit_snapshot().unwrap().wait(TIMEOUT).unwrap();
        admitted_commit=Some(pending);
    }
    let (result,(queued,second_read,wire))=with_paused_queue(&runtime,&releases,actors,next,||{
        let queued=routed.send(read()).unwrap();
        // A second request stays behind Set for the synchronous profiles.
        let second_read=if profile.starts_with("async:"){None}else{
            Some((routed.send(request(1,Some(0))).unwrap(),routed.send(read()).unwrap()))
        };
        let wire=(profile=="sync").then(||routed.send_wire(WireEnvelope{
            actor_type_id:schema(1).type_id,schema_version:1,handler_id:2,
            request_id:23,arguments:record([]),
        }).unwrap().route);
        (queued,second_read,wire)
    });
    result.unwrap();
    assert_eq!(actors.map(VersionedActorRef::id),identities);
    assert_eq!(actors.map(VersionedActorRef::version),[2,2]);
    assert_eq!(route_result(queued,&releases,&runtime),Value::U64(if has_async{107}else{100}));
    if let Some((set,read))=second_read{
        assert_eq!(route_result(set,&releases,&runtime),Value::U64(100));
        assert_eq!(route_result(read,&releases,&runtime),Value::U64(if has_async{7}else{0}));
    }
    if let Some(wire)=wire{
        let RoutedActorMessage::Synchronous(receipt)=wire else{panic!("expected wire Read");};
        assert_eq!(receipt.wait(TIMEOUT),Err(CallError::Guest(GuestError::Version)));
    }
    assert_eq!(route_result(unread,&releases,&runtime),Value::U64(old_reply));
    if let Some((session,(id,value,reply)))=in_flight{
        assert_eq!(value,Value::U64(24));
        reply.reply(id,encode(&value).unwrap()).unwrap();
        assert_eq!(decode(&session.recv_timeout(TIMEOUT).unwrap()).unwrap(),value);
    }
    let first_flag=profile.starts_with("async:");
    assert_eq!(decode(&first.snapshot().unwrap()).unwrap(),
        record([(3,Value::Bool(first_flag)),(2,Value::Bool(false))]));
    assert_eq!(decode(&second.snapshot().unwrap()).unwrap(),
        record([(3,Value::Bool(false)),(2,Value::Bool(profile=="hybrid"))]));
    if let Some(mut pending)=admitted_commit{
        let mut session=until(||pending.try_start_for_commit_allocated(&releases,&runtime,8,128,|request,reply|{
            reply.reply(request.request_id,encode(&Value::Bool(true)).unwrap()).unwrap();
        }).unwrap());
        assert_eq!(session.ticket().release_id,next);
        until(||match releases.poll_actor_async_patch(&mut session,4).unwrap(){
            CommitProgress::Committed(revision)=>Some(revision),
            _=>None,
        });
        assert_eq!(decode(&first.snapshot().unwrap()).unwrap(),
            record([(3,Value::Bool(false)),(2,Value::Bool(true))]));
    }
    runtime.shutdown();
    println!("signed {profile}: code_change rename and type conversion, group rollback/retry, FIFO and replies preserved");
}
