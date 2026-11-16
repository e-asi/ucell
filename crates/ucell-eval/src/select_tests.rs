use super::*;
use ucellc_mir::sum_layout::Value;
#[test]
fn select_legacy_explicit_suspension_remains_compatible(){
 let source=r#"async fn ready()->u64{return 5;}async fn late()->u64{await std::time::sleep_ms(10000);return 0;}async fn main()->u64{return await select((ready()),late());}"#;
 let result=evaluate(source,Mode::Program,Options::default()).unwrap();assert_eq!(result.outcome.error,None);assert_eq!(result.outcome.reply,Some(Value::U64(5)));
}
#[test]
fn select_ref_selection_preserves_unselected_and_timed_out_requests(){
 let source=r#"actor Worker{on @id(1) Read(ms:u64)->String{std::time::sleep_ms(ms);return "ready";}}
 fn main()->u64{let slow=spawn(Worker);let fast=spawn(Worker);let a=request(slow,Worker::Read(100));let b=request(fast,Worker::Read(0));let refs:Vec<Ref>=vec_from([a,b]);
 match select(clone(refs),1000){Ok(result)=>{match result{Some(index)=>{assert(index==1);},None=>{assert(false);}}},Err(error)=>{assert(false);}}
 match receive(b,Worker::Read,0){Ok(result)=>{match result{Some(text)=>{assert(str_eq(text,"ready"));},None=>{assert(false);}}},Err(error)=>{assert(false);}}
 match receive(a,Worker::Read,1000){Ok(result)=>{match result{Some(text)=>{assert(str_eq(text,"ready"));},None=>{assert(false);}}},Err(error)=>{assert(false);}}
 let late=request(slow,Worker::Read(50));let pending:Vec<Ref>=vec_from([late]);match select(pending,0){Ok(result)=>{match result{Some(index)=>{assert(false);},None=>{}}},Err(error)=>{assert(false);}}
 match receive(late,Worker::Read,1000){Ok(result)=>{match result{Some(text)=>{},None=>{assert(false);}}},Err(error)=>{assert(false);}}
 stop(slow,Worker);stop(fast,Worker);return 3;}"#;
 let result=evaluate(source,Mode::Program,Options::default()).unwrap();assert_eq!(result.outcome.error,None);assert_eq!(result.outcome.reply,Some(Value::U64(3)));
}
#[test]
fn select_plain_functions_infer_transitive_suspension_and_support_sync_branches(){
 for(source,expected)in [
  (r#"fn delay()->u64{std::time::sleep_ms(0);return 7;}fn chain()->u64{return delay();}fn later()->u64{std::time::sleep_ms(10000);return 0;}fn main()->u64{return select(chain(),later());}"#,7),
  (r#"fn ready()->u64{return 9;}fn other()->u64{return 9;}fn main()->u64{return select(ready(),other());}"#,9),
  (r#"fn main()->u64{std::time::sleep_ms(0);return 11;}"#,11),
 ]{let result=evaluate(source,Mode::Program,Options::default()).unwrap();assert_eq!(result.outcome.error,None);assert_eq!(result.outcome.reply,Some(Value::U64(expected)));}
}
#[test]
fn select_legacy_call_shorthand_preserves_result_values_and_requires_common_types(){
 let source=r#"actor Worker{on @id(1) Read(ms:u64)->Result<String,String>{std::time::sleep_ms(ms);return Err("business error");}}
 fn fallback()->Result<String,String>{std::time::sleep_ms(10000);return Ok("late");}
 fn main()->String{let worker=spawn(Worker);let result=select(call(worker,Worker::Read(0)),fallback());stop(worker,Worker);match result{Ok(text)=>{return text;},Err(error)=>{return error;}}}"#;
 let result=evaluate(source,Mode::Program,Options::default()).unwrap();assert_eq!(result.outcome.error,None);assert_eq!(result.outcome.reply,Some(Value::Text("business error".into())));
 let mismatched=r#"fn text()->String{return "text";}fn number()->u64{return 1;}fn main(){select(text(),number());}"#;
 assert!(evaluate(mismatched,Mode::Program,Options::default()).is_err());
}
#[test]
fn select_repeated_owned_results_cancel_losers_without_ref_budget_leaks(){
 let source=r#"fn pick(ms:u64,text:String)->String{std::time::sleep_ms(ms);return text;}
 fn main()->u64{let n:u64=0;while n<16{let value:String=select(pick(10000,"late"),pick(0,"ready"));assert(str_eq(value,"ready"));n+=1;}return n;}"#;
 let result=evaluate(source,Mode::Program,Options::default()).unwrap();assert_eq!(result.outcome.error,None);assert_eq!(result.outcome.reply,Some(Value::U64(16)));
}
#[test]
fn select_supports_nested_calls_unit_and_rejects_implicit_owned_aliases(){
 let source=r#"fn number(ms:u64)->u64{std::time::sleep_ms(ms);return ms;}
 fn main()->u64{select(std::time::sleep_ms(1),std::time::sleep_ms(10000));return select(select(number(0),number(10000)),number(10000));}"#;
 let result=evaluate(source,Mode::Program,Options::default()).unwrap();assert_eq!(result.outcome.error,None);assert_eq!(result.outcome.reply,Some(Value::U64(0)));
 let moved=r#"fn keep(text:String)->String{return text;}fn main()->String{let text:String="owned";return select(keep(text),keep(text));}"#;
 assert!(evaluate(moved,Mode::Program,Options::default()).is_err());
}
#[test]
fn select_outer_call_cancellation_retires_scoped_tasks_and_parent_stays_usable(){
 use std::{sync::Arc,time::{Duration,Instant}};
 use ucell_nested_vm::{local_actor::Catalog,async_actor::Plan,scheduled_actor::{Service,Config}};
 let source=r#"fn blocked()->u64{std::time::sleep_ms(10000);return 1;}
 actor Root{on @id(1) Run()->u64{return select(blocked(),blocked());}on @id(2) Ping()->u64{return 9;}}"#;
 let ast=ucellc_parser::parse(source).unwrap();let prepared=ucellc_actor::local_actor::prepare(&ast).unwrap();
 let image=Arc::new(ucell_code_lifetime::CodeImage::new(1,[7;32],1,()));let catalog=Arc::new(Catalog::compile(&prepared,Arc::clone(&image)).unwrap());
 let root=Arc::new(Plan::compile(prepared.program(),"Root",1).unwrap());
 let mut vm=ucell_runtime::Vm::new(1,64).unwrap();let service=Service::attach_local(&vm,Config{max_actors:4,..Default::default()},catalog,8,None).unwrap();
 let actor=service.spawn(root,image,8).unwrap();let call=actor.try_call(1,vec![]).unwrap();
 let until=Instant::now()+Duration::from_secs(2);while service.pending()<3{assert!(Instant::now()<until);std::thread::sleep(Duration::from_millis(1));}
 call.cancel();let until=Instant::now()+Duration::from_secs(2);
 while service.pending()!=0||service.local_stats().unwrap().inflight!=0{assert!(Instant::now()<until,"scoped tasks outlived cancelled parent call");std::thread::sleep(Duration::from_millis(2));}
 let ping=actor.try_call(2,vec![]).unwrap();assert!(ping.receiver().recv_timeout(Duration::from_secs(1)).unwrap().is_ok());
 service.shutdown();vm.shutdown();
}
