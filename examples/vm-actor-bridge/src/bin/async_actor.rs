//! Explicit async Actor driver; await replies are simulated, not network I/O.
use std::sync::Arc;
use ucell_code_lifetime::CodeImage;
use ucell_nested_vm::{async_actor::{Actor,Plan,Poll},owned_async::Options};
use ucellc_mir::sum_layout::Value;
fn main(){
 let ast=ucellc_parser::parse(include_str!("../../../async-actor/main.cer")).unwrap();
 let plan=Arc::new(Plan::compile_external(&ast,"Cache",1,&["fetch"]).expect("async Actor plan"));
 let mut actor=Actor::new(plan,Arc::new(CodeImage::new(1,[82;32],1,())),8,Options::default()).unwrap();
 let loaded=actor.try_call(1,vec![Value::Text("key".into())]).unwrap();
 let peeked=actor.try_call(2,Vec::new()).unwrap();
 loop{
  match actor.poll(2){
   Poll::Awaiting(ticket)=>{
    assert!(loaded.try_recv().is_err());
    assert!(peeked.try_recv().is_err());
    assert_eq!(actor.snapshot().0,0); // pre-await "pending" is not committed.
    let request=actor.take_request().expect("one await request");
    assert_eq!(request.ticket,ticket);assert_eq!(request.callee,"fetch");
    actor.resume(ticket,Some(Value::Text("reply".into()))).unwrap();
   }
   Poll::Idle=>break,
   Poll::Yielded|Poll::Finished{..}=>{},
  }
 }
 assert!(loaded.recv().unwrap().is_ok());
 assert!(peeked.recv().unwrap().is_ok());
 assert_eq!(actor.snapshot().0,2);
 actor.shutdown();
}
