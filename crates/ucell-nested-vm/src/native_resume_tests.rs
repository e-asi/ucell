//! Finite correctness checks; no elapsed-time or throughput measurements.
use super::*;
use crate::owned_async::{Executable,Frame,Poll,Options};
use ucellc_mir::sum_layout::Value;
use std::sync::atomic::AtomicBool;
#[test]
fn native_checkpoint_resume_late_actor_runs_while_another_actor_never_finishes(){
 use std::time::{Duration,Instant};
 use crate::{async_actor::Plan,scheduled_actor::{Service,Config as ServiceConfig}};
 let ast=ucellc_parser::parse(r#"fn spin()->u64{let n:u64=0;while true{n+=1;}return n;}
 actor Busy{on @id(1) Run()->u64{return spin();}on @id(2) Ping()->u64{return 8;}}
 actor Probe{on @id(1) Ping()->u64{return 7;}}"#).unwrap();
 let busy=Plan::compile(&ast,"Busy",1).unwrap();let probe=Plan::compile(&ast,"Probe",1).unwrap();
 let programs=busy.native_programs().into_iter().chain(probe.native_programs()).collect();
 let registry=Registry::prepare(programs,&Config::new(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/native-resume-20261115/actor-test")),false).unwrap();
 let busy=Arc::new(busy.with_native(&registry).unwrap());let probe=Arc::new(probe.with_native(&registry).unwrap());
 let image=Arc::new(ucell_code_lifetime::CodeImage::new(1,[4;32],1,()));let mut vm=ucell_runtime::Vm::new(1,32).unwrap();
 let service=Service::attach(&vm,ServiceConfig{frame:Options{fuel:100_000_000,..Default::default()},..Default::default()}).unwrap();
 let hot=service.spawn(busy,Arc::clone(&image),4).unwrap();let cold=service.spawn(probe,image,4).unwrap();let work=hot.try_call(1,vec![]).unwrap();
 let until=Instant::now()+Duration::from_secs(2);while registry.module.as_ref().unwrap().yields.load(Ordering::Acquire)==0{assert!(Instant::now()<until);std::thread::yield_now();}
 let short=cold.try_call(1,vec![]).unwrap();let wire=short.receiver().recv_timeout(Duration::from_secs(2)).unwrap().unwrap();
 assert_eq!(ucellc_actor::nested_contract::decode_typed(&ucellc_mir::sum_layout::ValueShape::U64,&wire).unwrap(),Value::U64(7));
 assert!(matches!(work.receiver().try_recv(),Err(std::sync::mpsc::TryRecvError::Empty)));
 work.cancel();assert!(matches!(work.receiver().recv_timeout(Duration::from_secs(2)).unwrap(),Err(crate::Fault::Cancelled)));
 let next=hot.try_call(2,vec![]).unwrap();assert!(next.receiver().recv_timeout(Duration::from_secs(2)).unwrap().is_ok());
 service.shutdown();vm.shutdown();registry.write_usage().unwrap();
}
#[test]
fn native_checkpoint_resume_preserves_helpers_owned_phis_output_and_cancel(){
 let source=r#"fn work(n:u64,text:String)->String{
  let three:u64=3;let five:u64=5;let items:Vec<u64>=vec_from([three,five]);let popped:Option<u64>=vec_pop(items);assert(len(items)==1);
  match popped{Some(last)=>{assert(last==5);},None=>{assert(false);}}
  let fields:Map<String,Json>=map_new();map_put(fields,"key",std::json::string("temporary"));let removed:Option<Json>=map_remove(fields,"key");assert(len(fields)==0);
  match removed{Some(value)=>{assert(str_eq(std::json::stringify(value),"\"temporary\""));},None=>{assert(false);}}
  let i:u64=0;let total:u64=0;let tag:String=text;
  while i<n{if i%2==0{tag=clone(tag);}else{tag=str_concat(str_slice(tag,0,len(tag)),"");}total+=i;i+=1;}
  return str_concat(tag,std::json::stringify(std::json::unsigned(total)));
 }
 fn recurse(depth:u64,n:u64,text:String)->String{if depth==0{return work(n,text);}return recurse(depth-1,n,text);}
 fn entry(n:u64)->String{print("start|");let answer:String=recurse(3,n,"sum=");print("done");return answer;}"#;
 let mut ast=ucellc_parser::parse(source).unwrap();for item in &mut ast.items{if let ucellc_parser::Item::Function(f)=item{if f.name=="entry"{f.is_async=true;}}}
 let program=Arc::new(ucellc_async_mir::owned::lower_program(&ast,"entry").unwrap());
 let directory=Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/native-resume-20261115/frame-test");
 let registry=Registry::prepare(vec![Arc::clone(&program)],&Config::new(directory),false).unwrap();
 let executable=Executable::prepare(Arc::clone(&program)).unwrap().with_native(registry.engine(&program).unwrap());
 let make=|options|Frame::with_executable(Arc::new(ucell_code_lifetime::CodeImage::new(1,[9;32],1,())),Arc::clone(&executable),&[Value::U64(2000)],options).unwrap();
 let mut frame=make(Options::default());for _ in 0..25{assert_eq!(frame.poll(3),Poll::Yielded);}
 // Continuations carry no worker-affine native stack/TLS state.
 let(out,output,stats,slices)=std::thread::spawn(move||{let mut slices=0;loop{slices+=1;assert!(slices<200000);match frame.poll(7){Poll::Yielded=>{},result=>return(result,frame.take_output(),frame.statistics(),slices)}}}).join().unwrap();
 assert_eq!(out,Poll::Complete(Some(Value::Text("sum=1999000".into()))));assert_eq!(output,b"start|done");assert!(slices>10);assert!(stats.fuel_used>16384);assert!(stats.max_depth>=5);
 let mut limited=make(Options{fuel:2000,..Default::default()});let mut slices=0;loop{slices+=1;match limited.poll(7){Poll::Yielded=>{},result=>{assert_eq!(result,Poll::Failed(Error::FuelExceeded));break;}}}assert!(slices>1);assert_eq!(limited.output(),b"start|");
 let cancelled=Arc::new(AtomicBool::new(false));let mut frame=make(Options{cancel:Some(Arc::clone(&cancelled)),..Default::default()});for _ in 0..25{assert_eq!(frame.poll(3),Poll::Yielded);}cancelled.store(true,Ordering::Release);assert_eq!(frame.poll(7),Poll::Failed(Error::Cancelled));assert_eq!(frame.output(),b"start|");
 let mut shallow=make(Options{max_depth:3,..Default::default()});loop{match shallow.poll(7){Poll::Yielded=>{},result=>{assert_eq!(result,Poll::Failed(Error::DepthExceeded));break;}}}
 registry.write_usage().unwrap();
}
