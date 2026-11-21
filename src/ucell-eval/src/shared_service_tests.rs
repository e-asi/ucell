use super::*;
use std::time::{Duration,Instant};
use ucellc_mir::sum_layout::Value as V;
const HOLDERS:&str=r#"
actor Maker{on Create()->Result<Shared<u64>,String>{return shared_new(7);}}
fn finish(pending:Ref)->Result<Shared<u64>,String>{case receive(pending,Maker::Create,1000)? of Some(result) -> begin return result; end; None -> begin return Err("timeout"); end end}
fn finish_read(pending:Ref)->Result<u64,String>{case receive(pending,Holder::Read,1000)? of Some(result) -> begin return result; end; None -> begin return Err("timeout"); end end}
fn finish_clear(pending:Ref)->bool{case receive(pending,Holder::Clear,1000) of Ok(response) -> begin case response of Some(done) -> begin return done; end; None -> begin return false; end end end; Err(error) -> begin return false; end end}
actor Holder{
 state{cell:Option<Shared<u64>>=None;}
 on Put(cell:Shared<u64>){state.cell=Some(cell);}
 on Read()->Result<u64,String>{case state.cell of Some(cell) -> begin return shared_get(cell); end; None -> begin return Err("empty"); end end}
 on Clear()->bool{state.cell=None;return true;}
}
actor Root{
 state{first:Option<ActorRef<Holder>>=None;second:Option<ActorRef<Holder>>=None;}
 on Init()->Result<u64,String>{
  maker:ActorRef<Maker>=spawn(Maker);pending=request(maker,Maker::Create());
  cell:Shared<u64>=finish(pending)?;
  first:ActorRef<Holder>=spawn(Holder);second:ActorRef<Holder>=spawn(Holder);
  send(first,Holder::Put(cell));send(second,Holder::Put(cell));
  state.first=Some(first);state.second=Some(second);stop(maker,Maker);return shared_get(cell);
 }
 on ClearFirst()->bool{case state.first of Some(first) -> begin return finish_clear(request(first,Holder::Clear())); end; None -> begin return false; end end}
 on ReadSecond()->Result<u64,String>{case state.second of Some(second) -> begin return finish_read(request(second,Holder::Read())); end; None -> begin return Err("missing"); end end}
 on StopSecond()->bool{case state.second of Some(second) -> begin stop(second,Holder); end; None -> begin end end return true;}
 on Orphan()->Result<bool,String>{unused:Shared<u64>=shared_new(1)?;return Ok(true);}
 on Fail()->Result<bool,String>{unused:Shared<u64>=shared_new(2)?;assert(false);return Ok(true);}
 on Expire()->Result<bool,String>{unused:Shared<u64>=shared_new(3)?;std::time::sleep_ms(1000);return Ok(true);}
 on Reject()->Result<bool,String>{unused:Shared<u64>=shared_new(4)?;return Err("rejected");}
}
"#;
fn start(source:&str)->resident::Session{resident::Plan::compile(source,"Root",Default::default()).unwrap().start().unwrap()}
fn request(s:&mut resident::Session,input:&str)->Execution{let r=s.request(input).unwrap_or_else(|e|panic!("{input}: {e:?}"));assert_eq!(r.outcome.error,None,"{input}");r}
fn live(s:&resident::Session,want:usize){
 let until=Instant::now()+Duration::from_secs(2);
 loop{s.lifecycle_stats();let stats=s.shared_stats();if stats.passes>0&&stats.live==want{return;}assert!(Instant::now()<until,"expected {want} Shared cells, found {stats:?}");std::thread::sleep(Duration::from_millis(5));}
}
#[test]
fn shared_service_state_aliases_outlive_creator_and_last_owner_exit_collects(){
 let mut s=start(HOLDERS);
 assert_eq!(request(&mut s,"Init()").outcome.reply,Some(V::Ok(Box::new(V::U64(7)))));live(&s,1);
 request(&mut s,"ClearFirst()");live(&s,1);
 assert_eq!(request(&mut s,"ReadSecond()").outcome.reply,Some(V::Ok(Box::new(V::U64(7)))));
 request(&mut s,"StopSecond()");live(&s,0);assert_eq!(s.shared_stats().created,1);assert_eq!(s.shared_stats().collected,1);
 for _ in 0..3{request(&mut s,"Orphan()");live(&s,0);}assert_eq!(s.shared_stats().collected,4);
}
#[test]
fn shared_service_failed_and_expired_turns_release_orphans_and_service_recovers(){
 let mut s=resident::Plan::compile(HOLDERS,"Root",resident::Config{request_timeout:Duration::from_millis(100),..Default::default()}).unwrap().start().unwrap();
 assert!(s.request("Fail()").unwrap().outcome.error.is_some());live(&s,0);
 assert!(matches!(request(&mut s,"Reject()").outcome.reply,Some(V::Err(_))));live(&s,0);
 assert_eq!(s.request("Expire()").unwrap().outcome.error,Some(ucell_nested_vm::eval::Error::DeadlineExceeded));live(&s,0);
 request(&mut s,"Orphan()");live(&s,0);assert!(!s.is_stopped());assert_eq!(s.shared_stats().created,4);
}
#[test]
fn shared_service_queued_reply_retains_cell_until_receive_consumes_it(){
 let source=r#"actor Maker{on Make()->Result<Shared<u64>,String>{return shared_new(9);}}
 fn finish(pending:Ref)->Result<Shared<u64>,String>{case receive(pending,Maker::Make,1000)? of Some(result) -> begin return result; end; None -> begin return Err("timeout"); end end}
 actor Root{state{waiting:Option<Ref>=None;}
 on Begin()->bool{maker:ActorRef<Maker>=spawn(Maker);state.waiting=Some(request(maker,Maker::Make()));return true;}
 on Fetch()->Result<u64,String>{case state.waiting of Some(pending) -> begin cell:Shared<u64>=finish(pending)?;state.waiting=None;return shared_get(cell); end; None -> begin return Err("missing"); end end}
 on Cancel()->bool{case state.waiting of Some(pending) -> begin cancel_request(pending);state.waiting=None; end; None -> begin end end return true;}}
 "#;
 let mut s=start(source);request(&mut s,"Begin()");live(&s,1);
 assert_eq!(request(&mut s,"Fetch()").outcome.reply,Some(V::Ok(Box::new(V::U64(9)))));live(&s,0);
 request(&mut s,"Begin()");live(&s,1);request(&mut s,"Cancel()");live(&s,0);
}
#[test]
fn shared_service_unrooted_ref_reply_cycles_are_collected_without_losing_live_cycles(){
 let source=r#"actor Root{
 state{token:Option<Ref>=None;}
 on Make(keep:bool)->Result<bool,String>{token:Ref=make_ref();cell:Shared<Ref>=shared_new(token)?;
  post(self(Root),token,Root::Payload(Ok(cell)));if keep -> begin state.token=Some(token); end end return Ok(true);
 }
 on Payload()->Result<Shared<Ref>,String>{return Err("reply schema");}
 on Clear(){state.token=None;}
 on Fetch()->Result<bool,String>{case state.token of Some(token) -> begin
  case receive(token,Root::Payload,1000)? of Some(result) -> begin cell:Shared<Ref>=result?;return Ok(ref_eq(shared_get(cell)?,token)); end; None -> begin return Err("timeout"); end end
 end; None -> begin return Err("empty"); end end}
 }"#;
 let mut s=start(source);request(&mut s,"Make(false)");live(&s,0);
 request(&mut s,"Make(true)");live(&s,1);assert_eq!(request(&mut s,"Fetch()").outcome.reply,Some(V::Ok(Box::new(V::Bool(true)))));live(&s,0);
 request(&mut s,"Make(true)");live(&s,1);request(&mut s,"Clear()");live(&s,0);assert_eq!(s.shared_stats().collected,3);
}
#[test]
fn shared_service_ref_fifo_and_timeout_semantics_hold_with_collection_enabled(){
 for (source,expected) in [
  (include_str!("../../../examples/receive-ref/main.cer"),V::Ok(Box::new(V::Some(Box::new(V::I64(40)))))),
  (include_str!("../../../examples/receive-ref/post.cer"),V::Ok(Box::new(V::Some(Box::new(V::I64(78)))))),
  (include_str!("../../../examples/receive-ref/timeout.cer"),V::Record(vec![V::Ok(Box::new(V::None)),V::Ok(Box::new(V::Some(Box::new(V::I64(9)))))])),
 ]{
  let source=format!("{source}\nfn unused_shared()->Result<Shared<u64>,String>{{return shared_new(0);}}");
  let r=evaluate(&source,Mode::Program,Options::default()).unwrap();assert_eq!(r.outcome.error,None);assert_eq!(r.outcome.reply,Some(expected));
 }
}
#[test]
fn shared_service_supervisor_restart_template_keeps_shared_arguments_until_removal(){
 let source=r#"actor Worker{on Init(cell:Shared<u64>)->Result<bool,String>{assert(shared_get(cell)?==23);return Ok(true);}}
 actor Root{state{spec:Option<ChildRef<Worker>>=None;}
 on Init()->Result<bool,String>{cell:Shared<u64>=shared_new(23)?;spec=supervise_start(Worker::Init(cell),"temporary",4,10000,1000);state.spec=Some(spec);
  case child_ready(spec,Worker,1000)? of Some(worker) -> begin return Ok(true); end; None -> begin return Err("startup timeout"); end end
 }
 on Stop()->bool{case state.spec of Some(spec) -> begin return terminate_child(spec,Worker); end; None -> begin return false; end end}
 on Restart()->Result<bool,String>{case state.spec of Some(spec) -> begin restart_child(spec,Worker);case child_ready(spec,Worker,1000)? of Some(worker) -> begin return Ok(true); end; None -> begin return Err("restart timeout"); end end end; None -> begin return Err("missing"); end end}
 on Remove(){case state.spec of Some(spec) -> begin unsupervise(spec,Worker);state.spec=None; end; None -> begin end end}
 }"#;
 let mut s=start(source);request(&mut s,"Init()");live(&s,1);request(&mut s,"Stop()");live(&s,1);
 request(&mut s,"Restart()");live(&s,1);request(&mut s,"Remove()");live(&s,0);assert_eq!(s.shared_stats().collected,1);
}
#[test]
fn shared_service_host_reply_guard_survives_call_drop_and_releases_last_root(){
 let source="actor Root{on Make()->Result<Shared<u64>,String>{return shared_new(11);}on Read(cell:Shared<u64>)->Result<u64,String>{return shared_get(cell);}}";
 let s=start(source);let actor=s.scheduled_root();let call=actor.try_call(1,vec![]).unwrap();
 let wire=call.receiver().recv_timeout(Duration::from_secs(2)).unwrap().unwrap();
 let value=ucellc_actor::nested_contract::decode_typed(s.contract().handlers[0].output.as_ref().unwrap(),&wire).unwrap();
 let guard=call.retain_shared_reply().expect("Shared reply custody");drop(call);live(&s,1);
 let V::Ok(cell)=value else{panic!("cell result expected")};
 let read=actor.try_call(2,vec![*cell]).unwrap();assert!(read.receiver().recv_timeout(Duration::from_secs(2)).unwrap().is_ok());drop(read);live(&s,1);
 drop(guard);live(&s,0);
 let receiver=actor.try_call(1,vec![]).unwrap().into_receiver();assert!(receiver.recv_timeout(Duration::from_secs(2)).unwrap().is_ok());live(&s,1);
 drop(receiver);live(&s,0);
}
#[test]
fn shared_service_cancelled_turn_releases_cells_and_keeps_old_aliases(){
 use std::sync::{Arc,atomic::{AtomicBool,Ordering}};
 let cancel=Arc::new(AtomicBool::new(false));
 let config=resident::Config{options:Options{cancel:Some(cancel.clone()),..Default::default()},..Default::default()};
 let mut s=resident::Plan::compile(HOLDERS,"Root",config).unwrap().start().unwrap();
 request(&mut s,"Init()");live(&s,1);
 let trigger=cancel.clone();let thread=std::thread::spawn(move||{std::thread::sleep(Duration::from_millis(60));trigger.store(true,Ordering::Release);});
 let r=s.request("Expire()").unwrap();thread.join().unwrap();assert_eq!(r.outcome.error,Some(ucell_nested_vm::eval::Error::Cancelled));live(&s,1);
 cancel.store(false,Ordering::Release);assert_eq!(request(&mut s,"ReadSecond()").outcome.reply,Some(V::Ok(Box::new(V::U64(7)))));
 request(&mut s,"ClearFirst()");request(&mut s,"StopSecond()");live(&s,0);
}
#[test]
fn shared_service_long_running_turn_collects_dead_locals_while_other_actors_wait(){
 let source=r#"fn discard()->Result<bool,String>{c:Shared<u64>=shared_new(1)?;return Ok(true);}
 actor Sleeper{on Wait(){std::time::sleep_ms(10000);}}
 actor Root{
 on Run()->Result<u64,String>{
  sleeper:ActorRef<Sleeper>=spawn(Sleeper);send(sleeper,Sleeper::Wait());
  i:u64=0;while i<150{discard()?;std::time::sleep_ms(2);i+=1;}return Ok(i);
 }}"#;
 let mut s=start(source);let root=s.scheduled_root();let call=root.try_call(1,vec![]).unwrap();
 let wire=call.receiver().recv_timeout(Duration::from_secs(8)).unwrap().unwrap();
 let result=ucellc_actor::nested_contract::decode_typed(s.contract().handlers[0].output.as_ref().unwrap(),&wire).unwrap();
 assert_eq!(result,V::Ok(Box::new(V::U64(150))));drop(call);live(&s,0);assert_eq!(s.shared_stats().collected,150);
 s.shutdown();assert_eq!(s.shared_stats().live,0);
}
#[test]
fn shared_service_closure_state_and_nested_cells_are_transitive_roots(){
 let source=r#"actor Root{
 state{callback:Option<Fn<Result<u64,String>>>=None;}
 on Make()->Result<bool,String>{
  inner:Shared<u64>=shared_new(19)?;outer:Shared<Shared<u64>>=shared_new(inner)?;
  state.callback=Some(fn[outer:Shared<Shared<u64>>]()->Result<u64,String>{std::time::sleep_ms(0);return shared_get(shared_get(outer)?);});return Ok(true);
 }
 on Read()->Result<u64,String>{case clone(state.callback) of Some(callback) -> begin return callback(); end; None -> begin return Err("empty"); end end}
 on Clear(){state.callback=None;}
 }"#;
 let mut s=start(source);request(&mut s,"Make()");live(&s,2);
 assert_eq!(request(&mut s,"Read()").outcome.reply,Some(V::Ok(Box::new(V::U64(19)))));
 request(&mut s,"Clear()");live(&s,0);assert_eq!(s.shared_stats().collected,2);
}
