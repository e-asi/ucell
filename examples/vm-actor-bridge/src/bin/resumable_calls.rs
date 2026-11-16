//! Development embedding: recursive helpers yield on the existing Actor VM.
use std::sync::Arc;
use std::time::Duration;
use ucell_code_lifetime::CodeImage;
use ucell_nested_vm::{actor::ActorPlan,vm_actor_cooperative::CooperativeVmActor};
use ucell_runtime::Vm;
use ucellc_mir::sum_layout::Value;
fn main(){
 let ast=ucellc_parser::parse(include_str!("../../../actor-calls/main.cer")).unwrap();
 let plan=Arc::new(ActorPlan::compile_vm(&ast,"Counter",1).expect("Actor helpers"));
 let mut vm=Vm::new(2,32).unwrap();
 let actor=CooperativeVmActor::spawn(&vm,8,Arc::clone(&plan),
  Arc::new(CodeImage::new(1,[81;32],1,())),plan.contract().state_initial.clone(),1).unwrap();
 let reply=actor.try_call(1,vec![Value::U64(8)]).unwrap().recv_timeout(Duration::from_secs(5)).unwrap().unwrap();
 assert_eq!(reply,ucell_schema::Value::U64(36));
 println!("Recursive helper completed in {} slices",actor.executed_slices());
 vm.shutdown();
}
