//! Owned .cer state/messages -> cooperative VM mailbox -> typed reply.
//! Development source only; this binary is not run during this batch.
use std::sync::Arc;
use std::time::Duration;
use ucell_code_lifetime::CodeImage;
use ucell_nested_vm::actor::ActorPlan;
use ucell_nested_vm::vm_actor_cooperative::CooperativeVmActor;
use ucell_runtime::Vm;
use ucell_schema::Value as WireValue;
use ucellc_actor::nested_contract::decode_typed;
use ucellc_mir::sum_layout::Value;

fn main(){
 let ast=ucellc_parser::parse(include_str!("../../../actor-owned/handlers.cer"))
  .expect("Owned Actor source");
 let plan=Arc::new(ActorPlan::compile_vm(&ast,"Library",1).expect("Owned Actor VM plan"));
 let image=Arc::new(CodeImage::new(1,[71;32],1,()));
 let mut vm=Vm::new(2,32).expect("VM");
 let actor=CooperativeVmActor::spawn(&vm,8,Arc::clone(&plan),image,
  plan.contract().state_initial.clone(),8).expect("cooperative Owned Actor");
 for (index,title,bytes) in [(1,"first",vec![0,255]),(2,"second",vec![42])]{
  let reply=actor.try_call(1,vec![Value::Text(title.into()),Value::Bytes(bytes.into())])
   .expect("Add admission").recv_timeout(Duration::from_secs(5))
   .expect("Add completion").expect("Add succeeded");
  assert_eq!(reply,WireValue::U64(index));
 }
 let snapshot=actor.try_call(2,Vec::new()).expect("Snapshot admission")
  .recv_timeout(Duration::from_secs(5)).expect("Snapshot completion").expect("Snapshot succeeded");
 let shape=plan.contract().handlers.iter().find(|handler|handler.id==2)
  .and_then(|handler|handler.output.as_ref()).expect("Snapshot return shape");
 let decoded=decode_typed(shape,&snapshot).expect("Owned Snapshot payload");
 let Value::Vector{elements,..}=decoded else{panic!("Snapshot must return Vec<Document>");};
 assert_eq!(elements.len(),2);
 let reset=actor.try_call(5,Vec::new()).expect("Reset admission")
  .recv_timeout(Duration::from_secs(5)).expect("Reset completion").expect("Reset succeeded");
 let shape=plan.contract().handlers.iter().find(|handler|handler.id==5)
  .and_then(|handler|handler.output.as_ref()).expect("Reset return shape");
 assert_eq!(decode_typed(shape,&reset).unwrap(),Value::Bytes(vec![0,255,42].into()));
 // The returned snapshot owns independent values after clearing Actor state.
 assert_eq!(elements.len(),2);
 println!("Owned Actor committed {} revisions in {} slices",
  actor.store().snapshot().0,actor.executed_slices());
 vm.shutdown();
}
