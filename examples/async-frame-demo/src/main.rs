//! A source-level .cer async handler suspends twice across a code version
//! activation. The old code remains pinned until the frame is destroyed.
//! This is an illustrative host effect loop, not a native async Guest ABI.
use std::sync::Arc;
use ucell_async_vm::PlanMachine;
use ucell_code_lifetime::{CodeImage,CodeRegistry};
use ucell_coro::{Event,Frame,Step};
use ucell_schema::{decode,encode,Value};
use ucellc_continuation::lower;
use ucellc_parser::{parse,Item};

fn main(){
 let ast=parse(include_str!("../../continuations/async.cer")).unwrap();
 let handler=ast.items.iter().find_map(|item|match item{
  Item::Actor(actor)=>actor.handlers.iter().find(|f|f.name=="Run"),
  _=>None,
 }).expect("async handler in example");
 let plan=Arc::new(lower(handler).expect("lower two await sites"));
 let (machine,outbox)=PlanMachine::new(plan,1,vec![Value::I64(5)]).unwrap();
 let images=CodeRegistry::new(CodeImage::new(1,[1;32],1,()),3).unwrap();
 let old=images.active();
 let frame=Frame::new(old.clone(),machine);
 drop(old);
 let req1=((1u64)<<32)|1;
 assert_eq!(frame.resume(Event::Start,32).unwrap(),Step::Waiting{request_id:req1});
 let effect1=outbox.take().unwrap();
 assert_eq!(effect1.callee,"fetch");
 assert_eq!(effect1.arguments,vec![Value::I64(5)]);
 images.stage(CodeImage::new(2,[2;32],2,())).unwrap();
 images.activate(2).unwrap();
 // An in-flight continuation keeps the old native code resident after
 // the default active version has changed to V2.
 assert!(images.reclaim().is_empty());
 let req2=((1u64)<<32)|2;
 let answer=encode(&Value::I64(5)).unwrap();
 assert_eq!(frame.resume(Event::Reply{
  request_id:req1,body:answer.clone()
 },32).unwrap(),Step::Waiting{request_id:req2});
 let effect2=outbox.take().unwrap();
 assert_eq!(effect2.callee,"notify");
 assert_eq!(effect2.arguments,vec![Value::I64(5)]);
 let final_step=frame.resume(Event::Reply{request_id:req2,body:answer},32).unwrap();
 let Step::Complete(result)=final_step else{panic!("expected completion");};
 assert_eq!(decode(&result).unwrap(),Value::I64(5));
 assert_eq!(frame.code_version(),1);
 drop(frame);
 assert_eq!(images.reclaim(),vec![1]);
 println!("source async frame suspended twice and pinned V1 across V2 activation");
}
