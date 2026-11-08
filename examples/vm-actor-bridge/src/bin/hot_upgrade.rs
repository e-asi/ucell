//! In-memory VM Actor MIR hot cutover: same Actor address, new
//! CodeImage, additive state migration and new Handler implementation.
//! This demo does not certify signed native libraries or distributed CAS.
use std::sync::Arc;
use std::time::{Duration,Instant};
use ucell_code_lifetime::CodeImage;
use ucell_nested_vm::actor::ActorPlan;
use ucell_nested_vm::vm_actor_cooperative::CooperativeVmActor;
use ucell_runtime::Vm;
use ucell_schema::Value as WireValue;
use ucellc_mir::sum_layout::Value;
use ucellc_parser::parse;

fn main(){
    let previous=parse(include_str!("../../program.cer"))
        .expect("Counter v1 .cer source");
    let old=Arc::new(ActorPlan::compile(&previous,"Counter",1)
        .expect("v1 typed MIR"));
    let updated=parse(r#"
        actor Counter {
            state {
                @id(1) count:u64=0
                @id(2) previous:u64=99
            }
            on @id(7) Put(next:u64)->u64 {
                state.previous=state.count;
                state.count=next;
                return state.previous;
            }
        }
    "#).expect("Counter v2 .cer source");
    let next=Arc::new(ActorPlan::compile(&updated,"Counter",2)
        .expect("v2 typed MIR"));
    let mut vm=Vm::new(2,1).expect("VM runtime");
    let actor=CooperativeVmActor::spawn(
        &vm,8,Arc::clone(&old),
        Arc::new(CodeImage::new(1,[1;32],1,())),
        old.contract().state_initial.clone(),1,
    ).expect("v1 VM Actor");
    let actor_id=actor.actor().id();
    let result=actor.try_call(7,vec![Value::U64(17)])
        .expect("v1 mailbox admission");
    assert_eq!(result.recv_timeout(Duration::from_secs(5)).unwrap(),
        Ok(WireValue::U64(17)));
    let pause=actor.actor().request_pause_after_drain()
        .expect("obtain Actor pause capability");
    let deadline=Instant::now()+Duration::from_secs(5);
    while !pause.is_quiescent(){
        assert!(Instant::now()<deadline,"Actor did not reach safepoint");
        std::thread::yield_now();
    }
    let (revision,_)=actor.upgrade_mir_paused(
        &pause,Arc::clone(&next),
        Arc::new(CodeImage::new(2,[2;32],2,())),
    ).expect("additive v2 migration and CodeImage cutover");
    assert_eq!(revision,2);
    assert_eq!(actor.current_code_image().version,2);
    assert!(pause.resume());
    let answer=actor.try_call(7,vec![Value::U64(25)])
        .expect("v2 mailbox admission");
    assert_eq!(answer.recv_timeout(Duration::from_secs(5)).unwrap(),
        Ok(WireValue::U64(17)));
    assert_eq!(actor.actor().id(),actor_id);
    let (revision,state)=actor.store().snapshot();
    assert_eq!(revision,3);
    assert_eq!(next.contract().read_state_field(&state,1).unwrap(),
        Value::U64(25));
    assert_eq!(next.contract().read_state_field(&state,2).unwrap(),
        Value::U64(17));
    println!("same Actor {:?}: v1 -> v2, revision={revision}",actor_id);
    vm.shutdown();
}
