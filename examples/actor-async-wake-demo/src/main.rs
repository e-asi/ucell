//! Demonstrates an actual source-level async fn progressing through
//! two waits without replaying work before the first await.
//! This demo supplies fake remote replies; it does not contact network.
use std::sync::Arc;
use std::time::{Duration,Instant};
use std::thread;
use ucell_code_lifetime::CodeImage;
use ucell_nested_vm::async_wake::{AsyncOutcome,AsyncWakeTask,PendingEffect};
use ucell_nested_vm::wait_registry::{WaitRegistry,Wake};
use ucell_scheduler::Scheduler;
use ucell_schema::{decode,encode,Value};
use ucellc_parser::{parse,Item};
use ucellc_continuation::lower;

fn next_request(task:&AsyncWakeTask)->PendingEffect{
 let until=Instant::now()+Duration::from_secs(5);
 loop{
  if let Some(effect)=task.take_effect(){return effect;}
  assert!(!task.is_finished(),"async function finished without expected await");
  assert!(Instant::now()<until,"await was never registered");
  thread::yield_now();
 }
}
fn main(){
 let program=parse(include_str!("../program.cer")).expect("valid .cer source");
 let Some(Item::Function(function))=program.items.iter().find(|item|
  matches!(item,Item::Function(_))
 ) else{panic!("expected async function")};
 let plan=Arc::new(lower(function).expect("lowered async continuation"));
 let mut scheduler=Scheduler::new(2,3);
 let waits=Arc::new(WaitRegistry::new(scheduler.handle(),8)
  .expect("bounded wait registry"));
 let image=Arc::new(CodeImage::new(1,[7;32],1,()));
 let task=AsyncWakeTask::new(&waits,image,plan,1,
  vec![Value::I64(4)],42,Duration::from_secs(5))
  .expect("typed source continuation");
 task.start().expect("initial scheduler admission");

 let fetched=next_request(&task);
 assert_eq!(fetched.request.callee,"fetch");
 assert_eq!(fetched.request.arguments,vec![Value::I64(4)]);
 assert_eq!(fetched.correlation_id>>64,42);
 assert!(fetched.begin_submission(&waits), "first transport handoff must succeed");
 assert!(!fetched.begin_submission(&waits), "second transport handoff must fail");
 assert_eq!(waits.try_complete_rpc_ticket_owned(fetched.ticket,fetched.correlation_id,
  encode(&Value::I64(10)).unwrap()),Ok(Wake::Scheduled));

 let second=next_request(&task);
 assert_eq!(second.request.callee,"multiply");
 assert_eq!(second.request.arguments,vec![Value::I64(10)]);
 assert_ne!(second.correlation_id,fetched.correlation_id);
 assert!(second.begin_submission(&waits), "first transport handoff must succeed");
 assert!(!second.begin_submission(&waits), "second transport handoff must fail");
 assert_eq!(waits.try_complete_rpc_ticket_owned(second.ticket,second.correlation_id,
  encode(&Value::I64(30)).unwrap()),Ok(Wake::Scheduled));

 let until=Instant::now()+Duration::from_secs(5);
 while !task.is_finished(){
  assert!(Instant::now()<until,"continuation stalled");
  thread::yield_now();
 }
 let Some(AsyncOutcome::Complete(bytes))=task.take_result() else{
  panic!("async continuation must finish normally");
 };
 assert_eq!(decode(&bytes).unwrap(),Value::I64(31));
 assert_eq!(waits.stats().registered,0);
 scheduler.shutdown();
 println!("async .cer continuation: 2 awaits, 2 wakeups, final=31");
}
