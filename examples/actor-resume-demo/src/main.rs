//! In-memory, stackless Actor continuation demonstration.
//! Unlike the LLVM fuel profile, this executes verified recursive MIR
//! and resumes from the exact SSA instruction position after each yield.
use std::sync::Arc;
use std::time::{Duration,Instant};
use cel_code_lifetime::CodeImage;
use cel_nested_vm::actor::{ActorPlan,ActorStore};
use cel_scheduler::Scheduler;
use celc_mir::sum_layout::Value;
use celc_parser::parse;

fn main(){
 let ast=parse(include_str!("../../actor/recursive-native-budgeted.cer"))
  .expect("valid recursive Actor source");
 let plan=ActorPlan::compile(&ast,"Counter",1)
  .expect("typed Actor MIR plan");
 let initial=plan.contract().state_initial.clone();
 let store=ActorStore::new(&plan,&initial,1)
  .expect("canonical Actor state");
 let code=Arc::new(CodeImage::new(1,[1;32],1,()));
 let invocation=store.start(&plan,code,7,&[Value::U64(9)])
  .expect("typed recursive invocation");
 let mut scheduler=Scheduler::new(2,4);
 assert!(invocation.enqueue(&scheduler.handle()));
 let deadline=Instant::now()+Duration::from_secs(5);
 while !invocation.is_finished()&&Instant::now()<deadline{
  std::thread::sleep(Duration::from_millis(1));
 }
 if !invocation.is_finished(){
  invocation.cancel();
  scheduler.shutdown();
  panic!("Actor continuation did not complete in time");
 }
 // All scheduler work must have finished before the following
 // revision-fenced, single-consumer state publication.
 let reply=store.commit(&invocation)
  .expect("successful Actor Handler execution")
  .expect("terminal result available");
 let (revision,updated)=store.snapshot();
 let count=plan.contract().read_state_field(&updated,1)
  .expect("typed updated count");
 let latest=plan.contract().read_state_field(&updated,2)
  .expect("typed nested result");
 println!("revision={revision} count={count:?} latest={latest:?} reply={reply:?}");
 scheduler.shutdown();
}
