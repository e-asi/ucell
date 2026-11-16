//! Async call chains and per-call output. Development source, not executed.
use std::sync::Arc;
use std::time::Duration;
use ucell_code_lifetime::CodeImage;
use ucell_nested_vm::{async_actor::Plan,scheduled_actor::{Service,Config}};
use ucell_runtime::Vm;
use ucellc_mir::sum_layout::Value;
fn main(){
 let ast=ucellc_parser::parse(include_str!("../../../async-calls/main.cer")).unwrap();
 let plan=Arc::new(Plan::compile(&ast,"Trace",1).unwrap());
 let mut vm=Vm::new(2,4).unwrap();let service=Service::attach(&vm,Config::default()).unwrap();
 let actor=service.spawn(plan,Arc::new(CodeImage::new(1,[85;32],1,())),8).unwrap();
 let first=actor.try_call(1,vec![Value::Text("one".into())]).unwrap();
 let second=actor.try_call(1,vec![Value::Text("two".into())]).unwrap();
 assert!(first.receiver().recv_timeout(Duration::from_secs(5)).unwrap().is_ok());
 assert!(second.receiver().recv_timeout(Duration::from_secs(5)).unwrap().is_ok());
 // Read the first report AFTER the second message has completed. Output
 // and statistics belong to the original call, rather than Actor.last.
 assert_eq!(first.report().output,b"relay=one;leaf;17");
 assert_eq!(second.report().output,b"relay=two;leaf;17");
 assert!(first.report().stats.max_depth>=3);assert_eq!(actor.snapshot().0,2);
 vm.shutdown();
}
