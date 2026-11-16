//! Scheduler/timer integration example. Source only in this development batch.
use std::sync::Arc;
use std::time::Duration;
use ucell_code_lifetime::CodeImage;
use ucell_nested_vm::{async_actor::Plan,scheduled_actor::{Service,Config}};
use ucell_runtime::Vm;
use ucellc_mir::sum_layout::Value;

fn main(){
 let ast=ucellc_parser::parse(include_str!("../../../async-timer/main.cer")).expect("timer source");
 let plan=Arc::new(Plan::compile(&ast,"Clock",1).expect("timer Actor plan"));
 let mut vm=Vm::new(2,4).unwrap();
 let service=Service::attach(&vm,Config::default()).expect("scheduler/clock owner");
 let actor=service.spawn(Arc::clone(&plan),Arc::new(CodeImage::new(1,[83;32],1,())),8).unwrap();
 let after=actor.try_call(1,vec![Value::Text("ready".into()),Value::U64(10)]).unwrap();
 let peek=actor.try_call(2,Vec::new()).unwrap();
 // No guest poll/resume/expire loop: the timer wakes the waiting turn and
 // the queued Peek starts only after the After candidate state commits.
 let after=after.receiver().recv_timeout(Duration::from_secs(5)).unwrap().unwrap();
 let peek=peek.receiver().recv_timeout(Duration::from_secs(5)).unwrap().unwrap();
 assert_eq!(after,peek);assert_eq!(actor.snapshot().0,2);
 assert_eq!(service.wait_stats().registered,0);
 // Closing a long parked call does not depend on another scheduler slice.
 let parked=actor.try_call(1,vec![Value::Text("cancelled".into()),Value::U64(60_000)]).unwrap();
 vm.shutdown();
 assert!(parked.receiver().recv_timeout(Duration::from_secs(1)).unwrap().is_err());
 assert_eq!(service.wait_stats().registered,0);
 assert_eq!(actor.snapshot().0,2);
}
