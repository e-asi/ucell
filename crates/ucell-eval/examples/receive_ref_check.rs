//! Compile-only checks: no reference allocation, Actor, receive or timer runs.
use ucell_eval::{evaluate_with_runtime,Diagnostic,Execution,Mode,Options,Runtime};
fn checked(label:&str,result:Result<Execution,Vec<Diagnostic>>)->Result<(),String>{
 let execution=result.map_err(|errors|format!("{label}: {errors:?}"))?;
 assert!(execution.checked_only&&execution.outcome.error.is_none()&&execution.outcome.reply.is_none());println!("checked: {label}");Ok(())
}
fn main()->Result<(),String>{
 for (label,source) in [
  ("independent request Refs and selective receive",include_str!("../../../examples/receive-ref/main.cer")),
  ("same Ref receives preserve payload FIFO",include_str!("../../../examples/receive-ref/post.cer")),
  ("timeout retains a later reply",include_str!("../../../examples/receive-ref/timeout.cer")),
  ("standalone general Ref","fn main()->Ref{let first=make_ref();let second=make_ref();let equal=ref_eq(first,second);return first;}"),
  ("normal helpers propagate receive suspension","fn issue()->Ref{return make_ref();}fn pass()->Ref{return issue();}fn main()->Ref{return pass();}"),
  ("unused receive code does not require async main","fn unused()->Ref{return make_ref();}fn main()->i64{return 1;}"),
  ("Ref copied through a nominal message","struct Packet{reference:Ref} fn main()->Ref{let reference=make_ref();let packet=Packet{reference:reference};return packet.reference;}"),
 ]{checked(label,evaluate_with_runtime(source,Mode::Program,Options::default(),Runtime{check_only:true,..Runtime::default()}))?;}
 for source in [
  "fn main(){let ref_=make_ref();ref_eq(ref_,1);}",
  "fn main(){let worker=spawn(Worker);let ref_=request(worker,Worker::One());let result=receive(ref_,Worker::One,true);} actor Worker{state{}on @id(1) One()->i64{1}}",
  "fn main(){let worker=spawn(Worker);let ref_=request(worker,Worker::One());} actor Worker{state{}on @id(1) One(){}}",
 ]{
  match evaluate_with_runtime(source,Mode::Program,Options::default(),Runtime{check_only:true,..Runtime::default()}){
   Ok(_)=>return Err(format!("expected rejection: {source}")),Err(errors)=>{assert!(!errors.is_empty());println!("rejected as expected: {source}");},
  }
 }
 Ok(())
}
