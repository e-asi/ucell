//! Source .cer Actor -> typed MIR -> VM Actor mailbox -> atomic state commit.
//! Cooperative, version-pinned MIR Handler demonstration, not LLVM/JIT.
use std::sync::Arc;
use std::time::Duration;
use ucell_code_lifetime::CodeImage;
use ucell_nested_vm::actor::ActorPlan;
use ucell_nested_vm::vm_actor_cooperative::CooperativeVmActor;
use ucell_runtime::Vm;
use ucell_schema::Value as WireValue;
use ucellc_mir::sum_layout::Value;
use ucellc_parser::parse;

fn main(){
    let ast=parse(include_str!("../program.cer")).expect("valid Actor source");
    let plan=Arc::new(ActorPlan::compile(&ast,"Counter",1)
        .expect("typed Actor Handler"));
    let image=Arc::new(CodeImage::new(1,[1;32],1,()));
    let mut vm=Vm::new(2,16).expect("VM scheduler");
    let actor=CooperativeVmActor::spawn(
        &vm,8,Arc::clone(&plan),image,
        plan.contract().state_initial.clone(),1,
    ).expect("VM mailbox-bound Actor");
    let first=actor.try_call(1,vec![Value::U64(5)])
        .expect("first mailbox admission");
    let second=actor.try_call(1,vec![Value::U64(9)])
        .expect("second mailbox admission");
    assert_eq!(first.recv_timeout(Duration::from_secs(5)).unwrap(),
        Ok(WireValue::U64(5)));
    assert_eq!(second.recv_timeout(Duration::from_secs(5)).unwrap(),
        Ok(WireValue::U64(9)));
    let (revision,stored)=actor.store().snapshot();
    assert_eq!(revision,2);
    assert_eq!(plan.contract().read_state_field(&stored,1).unwrap(),
        Value::U64(9));
    assert!(actor.executed_slices()>2);
    println!("ucell VM Actor: revision={revision} state.count=9 slices={}",
        actor.executed_slices());
    vm.shutdown();
}
