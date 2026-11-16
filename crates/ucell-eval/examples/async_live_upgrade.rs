//! Functional embedding demo, without network services or a performance loop.
use std::{sync::Arc,time::{Duration,Instant}};
use ucell_code_lifetime::CodeImage;
use ucell_nested_vm::{async_actor::{Plan,UpgradeStatus},owned_async::Options,
    scheduled_actor::{Service,Config,ScheduledActor,Effect}};
use ucell_runtime::Vm;
use ucellc_mir::sum_layout::{Value,ValueShape};
use ucellc_actor::nested_contract::decode_typed;

fn compile(source:&str,version:u32)->Arc<Plan>{
    Arc::new(Plan::compile_external(&ucellc_parser::parse(source).unwrap(),"Store",version,&["hold"]).unwrap())
}
fn effect(actor:&ScheduledActor)->Effect{
    let deadline=Instant::now()+Duration::from_secs(3);
    loop{if let Some(effect)=actor.take_effect(){return effect;}assert!(Instant::now()<deadline,"missing hold request");std::thread::sleep(Duration::from_millis(1));}
}
fn reply(mut effect:Effect){
    assert!(effect.begin_submission());
    effect.encode_result(Some(Value::I64(0))).ok().unwrap().try_deliver().ok().unwrap();
}
fn main(){
    // Local trusted-source demo. A deployer must authenticate the release and
    // match its plan/image before calling request_upgrade; this is no verifier.
    let old=compile(include_str!("../../../examples/async-upgrade/v1.cer"),1);
    let next=compile(include_str!("../../../examples/async-upgrade/v2.cer"),2);
    let mut vm=Vm::new(1,32).unwrap();
    let service=Service::attach(&vm,Config{frame:Options::default(),..Default::default()}).unwrap();
    let image=Arc::new(CodeImage::new(1,[1;32],1,()));let old_pin=Arc::downgrade(&image);
    let actor=service.spawn(old,image,8).unwrap();let(_,before)=actor.snapshot();
    let first=actor.try_call(1,vec![Value::I64(5)]).unwrap();let waiting=effect(&actor);
    assert_eq!(waiting.request().ticket.code_version(),1);
    let upgrade=actor.request_upgrade(Arc::clone(&next),Arc::new(CodeImage::new(2,[2;32],2,()))).unwrap();
    assert_eq!(upgrade.status(),UpgradeStatus::Pending);
    let second=actor.try_call(1,vec![Value::I64(7)]).unwrap();reply(waiting);
    let first=first.receiver().recv_timeout(Duration::from_secs(3)).unwrap().unwrap();
    assert_eq!(decode_typed(&ValueShape::I64,&first).unwrap(),Value::I64(5));
    let waiting=effect(&actor);assert_eq!(waiting.request().ticket.code_version(),2);
    assert!(matches!(upgrade.status(),UpgradeStatus::Applied{..}));assert!(old_pin.upgrade().is_none());
    reply(waiting);
    let second=second.receiver().recv_timeout(Duration::from_secs(3)).unwrap().unwrap();
    assert_eq!(decode_typed(&ValueShape::I64,&second).unwrap(),Value::I64(112));
    let(_,after)=actor.snapshot();
    for id in [1,2,3,4,6]{assert_eq!(next.contract().read_state_field(&before,id).unwrap(),next.contract().read_state_field(&after,id).unwrap());}
    assert_eq!(next.contract().read_state_field(&after,7).unwrap(),Value::Text("new field".into()));
    println!("{{\"oldReply\":5,\"newReply\":112,\"version\":2,\"preservedOwnedState\":true,\"oldImageRetired\":true,\"addedDefault\":true}}");
    service.shutdown();vm.shutdown();
}
