//! Cooperative Owned async frames with explicitly handled await requests.
//! Source development example; no external I/O or native image is loaded.
use std::sync::Arc;
use ucell_code_lifetime::CodeImage;
use ucell_nested_vm::owned_async::{Frame,Options,Poll};
use ucellc_mir::sum_layout::Value;

fn main(){
 let ast=ucellc_parser::parse(include_str!("../../../async-owned/main.cer"))
  .expect("Owned async source");
 let plan=Arc::new(ucellc_async_mir::owned::lower(&ast,"workflow").expect("Owned async plan"));
 let image=Arc::new(CodeImage::new(1,[72;32],1,()));
 let mut frame=Frame::new(image,plan,&[Value::Text("a".into())],Options::default())
  .expect("Owned async frame");
 let mut waits=0;
 loop{
  match frame.poll(4){
   Poll::Yielded=>{},
   Poll::Awaiting(ticket)=>{
    let request=frame.take_request().expect("take each await intent once");
    assert_eq!(request.ticket,ticket);assert_eq!(request.callee,"enrich");
    let mut arguments=request.arguments.into_iter();
    let Some(Value::Text(mut text))=arguments.next() else{panic!("enrich expects String");};
    assert!(arguments.next().is_none());
    // A real embedding submits work through its effect/Reactor driver and
    // resumes on completion. This example supplies an immediate typed reply.
    text.push('!');
    frame.resume(ticket,Some(Value::Text(text))).expect("matching one-shot await reply");
    waits+=1;
   },
   Poll::Complete(Some(Value::Text(reply)))=>{
    assert_eq!(reply,"a-a-!xx!a");assert_eq!(waits,2);
    println!("Owned async result: {reply}; await boundaries: {waits}");break;
   },
   Poll::Complete(reply)=>panic!("unexpected reply: {reply:?}"),
   Poll::Failed(error)=>panic!("Owned async failed: {error:?}"),
  }
 }
}
