//! Runtime regression sources. Compilation does not execute Actors or timers.
use super::*;
use ucellc_mir::sum_layout::Value;
fn run(source:&str)->Execution{
 let execution=evaluate_with_runtime(source,Mode::Program,Options::default(),Runtime::default()).unwrap();
 assert_eq!(execution.outcome.error,None);execution
}
#[test]
fn request_refs_receive_later_reply_without_discarding_older_one(){
 let returned=run(include_str!("../../../examples/receive-ref/main.cer"));
 assert_eq!(returned.outcome.reply,Some(Value::Ok(Box::new(Value::Some(Box::new(Value::I64(40)))))));
 assert_eq!(returned.outcome.output,b"1");
}
#[test]
fn two_messages_with_one_ref_keep_original_fifo(){
 let returned=run(include_str!("../../../examples/receive-ref/post.cer"));
 assert_eq!(returned.outcome.reply,Some(Value::Ok(Box::new(Value::Some(Box::new(Value::I64(78)))))));
}
#[test]
fn timeout_does_not_cancel_or_consume_a_late_reply(){
 let source=include_str!("../../../examples/receive-ref/timeout.cer");
 let returned=run(source);
 assert_eq!(returned.outcome.reply,Some(Value::Record(vec![Value::Ok(Box::new(Value::None)),Value::Ok(Box::new(Value::Some(Box::new(Value::I64(9)))))])));
}
