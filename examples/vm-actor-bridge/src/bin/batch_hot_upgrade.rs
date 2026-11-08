//! Two cooperative Actors, one process-local pause group, one
//! forward MIR release. The group stays frozen until all Actors have
//! migrated and both code/state bindings pass final verification.
//! This is not a crash-recoverable or distributed atomic transaction.
use std::sync::Arc;
use std::time::{Duration,Instant};
use ucell_code_lifetime::CodeImage;
use ucell_nested_vm::actor::ActorPlan;
use ucell_nested_vm::vm_actor_cooperative::CooperativeVmActor;
use ucell_nested_vm::vm_actor_upgrade_batch::PausedCooperativeUpgradeBatch;
use ucell_runtime::Vm;
use ucell_schema::Value as WireValue;
use ucellc_mir::sum_layout::Value;
use ucellc_parser::parse;

fn main(){
    let v1=parse(include_str!("../../program.cer"))
        .expect("Counter v1 syntax");
    let old=Arc::new(ActorPlan::compile(&v1,"Counter",1)
        .expect("Counter v1 contract"));
    let v2=parse(r#"
        actor Counter{
            state{@id(1) count:u64=0 @id(2) previous:u64=99}
            on @id(7) Put(next:u64)->u64{
                state.previous=state.count;
                state.count=next;
                return state.previous;
            }
        }
    "#).expect("Counter v2 syntax");
    let next=Arc::new(ActorPlan::compile(&v2,"Counter",2)
        .expect("Counter v2 contract"));
    let mut vm=Vm::new(2,1).expect("VM");
    let previous_image=Arc::new(CodeImage::new(1,[1;32],1,()));
    let first=CooperativeVmActor::spawn(
        &vm,8,Arc::clone(&old),Arc::clone(&previous_image),
        old.contract().state_initial.clone(),1,
    ).expect("first Actor");
    let second=CooperativeVmActor::spawn(
        &vm,8,Arc::clone(&old),previous_image,
        old.contract().state_initial.clone(),1,
    ).expect("second Actor");
    for (actor,value) in [(&first,12),(&second,28)]{
        let result=actor.try_call(7,vec![Value::U64(value)])
            .expect("mailbox admission");
        assert_eq!(result.recv_timeout(Duration::from_secs(5)).unwrap(),
            Ok(WireValue::U64(value)));
    }
    let mut paused=PausedCooperativeUpgradeBatch::acquire(&[
        &first,&second
    ]).expect("group pause");
    let deadline=Instant::now()+Duration::from_secs(5);
    while !paused.all_quiescent(){
        assert!(Instant::now()<deadline,"batch safepoint timeout");
        std::thread::yield_now();
    }
    let changed=paused.upgrade_all_mir(
        Arc::clone(&next),Arc::new(CodeImage::new(2,[2;32],2,())),
    ).expect("forward additive group release");
    assert_eq!(changed.len(),2);
    assert_eq!(paused.resume_all().ok(),Some(2));
    for (actor,next_value,old_value) in [
        (&first,34,12),(&second,56,28)
    ]{
        let result=actor.try_call(7,vec![Value::U64(next_value)])
            .expect("v2 mailbox admission");
        assert_eq!(result.recv_timeout(Duration::from_secs(5)).unwrap(),
            Ok(WireValue::U64(old_value)));
        let (_,state)=actor.store().snapshot();
        assert_eq!(next.contract().read_state_field(&state,1).unwrap(),
            Value::U64(next_value));
        assert_eq!(next.contract().read_state_field(&state,2).unwrap(),
            Value::U64(old_value));
    }
    println!("two Actors upgraded at a group safepoint, ingress reopened");
    vm.shutdown();
}
