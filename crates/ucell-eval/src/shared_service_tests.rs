use super::*;
use std::time::{Duration,Instant};
use ucellc_mir::sum_layout::Value as V;
const HOLDERS:&str=r#"
actor Maker{on @id(1) Create()->Result<Shared<u64>,String>{return shared_new(7);}}
fn finish(pending:Ref)->Result<Shared<u64>,String>{match receive(pending,Maker::Create,1000)?{Some(result)=>{return result;},None=>{return Err("timeout");}}}
fn finish_read(pending:Ref)->Result<u64,String>{match receive(pending,Holder::Read,1000)?{Some(result)=>{return result;},None=>{return Err("timeout");}}}
fn finish_clear(pending:Ref)->bool{match receive(pending,Holder::Clear,1000){Ok(response)=>{match response{Some(done)=>{return done;},None=>{return false;}}},Err(error)=>{return false;}}}
actor Holder{
 state{cell:Option<Shared<u64>>=None;}
 on @id(1) Put(cell:Shared<u64>){state.cell=Some(cell);}
 on @id(2) Read()->Result<u64,String>{match state.cell{Some(cell)=>{return shared_get(cell);},None=>{return Err("empty");}}}
 on @id(3) Clear()->bool{state.cell=None;return true;}
}
actor Root{
 state{first:Option<ActorRef<Holder>>=None;second:Option<ActorRef<Holder>>=None;}
 on @id(1) Init()->Result<u64,String>{
  let maker:ActorRef<Maker>=spawn(Maker);let pending=request(maker,Maker::Create());
  let cell:Shared<u64>=finish(pending)?;
  let first:ActorRef<Holder>=spawn(Holder);let second:ActorRef<Holder>=spawn(Holder);
  send(first,Holder::Put(cell));send(second,Holder::Put(cell));
  state.first=Some(first);state.second=Some(second);stop(maker,Maker);return shared_get(cell);
 }
 on @id(2) ClearFirst()->bool{match state.first{Some(first)=>{return finish_clear(request(first,Holder::Clear()));},None=>{return false;}}}
 on @id(3) ReadSecond()->Result<u64,String>{match state.second{Some(second)=>{return finish_read(request(second,Holder::Read()));},None=>{return Err("missing");}}}
 on @id(4) StopSecond()->bool{match state.second{Some(second)=>{stop(second,Holder);},None=>{}}return true;}
 on @id(5) Orphan()->Result<bool,String>{let unused:Shared<u64>=shared_new(1)?;return Ok(true);}
 on @id(6) Fail()->Result<bool,String>{let unused:Shared<u64>=shared_new(2)?;assert(false);return Ok(true);}
 on @id(7) Expire()->Result<bool,String>{let unused:Shared<u64>=shared_new(3)?;std::time::sleep_ms(1000);return Ok(true);}
 on @id(8) Reject()->Result<bool,String>{let unused:Shared<u64>=shared_new(4)?;return Err("rejected");}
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
 let source=r#"actor Maker{on @id(1) Make()->Result<Shared<u64>,String>{return shared_new(9);}}
 fn finish(pending:Ref)->Result<Shared<u64>,String>{match receive(pending,Maker::Make,1000)?{Some(result)=>{return result;},None=>{return Err("timeout");}}}
 actor Root{state{waiting:Option<Ref>=None;}
 on @id(1) Begin()->bool{let maker:ActorRef<Maker>=spawn(Maker);state.waiting=Some(request(maker,Maker::Make()));return true;}
 on @id(2) Fetch()->Result<u64,String>{match state.waiting{Some(pending)=>{let cell:Shared<u64>=finish(pending)?;state.waiting=None;return shared_get(cell);},None=>{return Err("missing");}}}
 on @id(3) Cancel()->bool{match state.waiting{Some(pending)=>{cancel_request(pending);state.waiting=None;},None=>{}}return true;}}
 "#;
 let mut s=start(source);request(&mut s,"Begin()");live(&s,1);
 assert_eq!(request(&mut s,"Fetch()").outcome.reply,Some(V::Ok(Box::new(V::U64(9)))));live(&s,0);
 request(&mut s,"Begin()");live(&s,1);request(&mut s,"Cancel()");live(&s,0);
}
#[test]
fn shared_service_unrooted_ref_reply_cycles_are_collected_without_losing_live_cycles(){
 let source=r#"actor Root{
 state{token:Option<Ref>=None;}
 on @id(1) Make(keep:bool)->Result<bool,String>{let token:Ref=make_ref();let cell:Shared<Ref>=shared_new(token)?;
  post(self(Root),token,Root::Payload(Ok(cell)));if keep{state.token=Some(token);}return Ok(true);
 }
 on @id(2) Payload()->Result<Shared<Ref>,String>{return Err("reply schema");}
 on @id(3) Clear(){state.token=None;}
 on @id(4) Fetch()->Result<bool,String>{match state.token{Some(token)=>{
  match receive(token,Root::Payload,1000)?{Some(result)=>{let cell:Shared<Ref>=result?;return Ok(ref_eq(shared_get(cell)?,token));},None=>{return Err("timeout");}}
 },None=>{return Err("empty");}}}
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
 let source=r#"actor Worker{on @id(1) Init(cell:Shared<u64>)->Result<bool,String>{assert(shared_get(cell)?==23);return Ok(true);}}
 actor Root{state{spec:Option<ChildRef<Worker>>=None;}
 on @id(1) Init()->Result<bool,String>{let cell:Shared<u64>=shared_new(23)?;let spec=supervise_start(Worker::Init(cell),"temporary",4,10000,1000);state.spec=Some(spec);
  match child_ready(spec,Worker,1000)?{Some(worker)=>{return Ok(true);},None=>{return Err("startup timeout");}}
 }
 on @id(2) Stop()->bool{match state.spec{Some(spec)=>{return terminate_child(spec,Worker);},None=>{return false;}}}
 on @id(3) Restart()->Result<bool,String>{match state.spec{Some(spec)=>{restart_child(spec,Worker);match child_ready(spec,Worker,1000)?{Some(worker)=>{return Ok(true);},None=>{return Err("restart timeout");}}},None=>{return Err("missing");}}}
 on @id(4) Remove(){match state.spec{Some(spec)=>{unsupervise(spec,Worker);state.spec=None;},None=>{}}}
 }"#;
 let mut s=start(source);request(&mut s,"Init()");live(&s,1);request(&mut s,"Stop()");live(&s,1);
 request(&mut s,"Restart()");live(&s,1);request(&mut s,"Remove()");live(&s,0);assert_eq!(s.shared_stats().collected,1);
}
#[test]
fn shared_service_host_reply_guard_survives_call_drop_and_releases_last_root(){
 let source="actor Root{on @id(1) Make()->Result<Shared<u64>,String>{return shared_new(11);}on @id(2) Read(cell:Shared<u64>)->Result<u64,String>{return shared_get(cell);}}";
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
 let source=r#"fn discard()->Result<bool,String>{let c:Shared<u64>=shared_new(1)?;return Ok(true);}
 actor Sleeper{on @id(1) Wait(){std::time::sleep_ms(10000);}}
 actor Root{
 on @id(1) Run()->Result<u64,String>{
  let sleeper:ActorRef<Sleeper>=spawn(Sleeper);send(sleeper,Sleeper::Wait());
  let i:u64=0;while i<150{discard()?;std::time::sleep_ms(2);i+=1;}return Ok(i);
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
 on @id(1) Make()->Result<bool,String>{
  let inner:Shared<u64>=shared_new(19)?;let outer:Shared<Shared<u64>>=shared_new(inner)?;
  state.callback=Some(fn[outer:Shared<Shared<u64>>]()->Result<u64,String>{std::time::sleep_ms(0);return shared_get(shared_get(outer)?);});return Ok(true);
 }
 on @id(2) Read()->Result<u64,String>{match clone(state.callback){Some(callback)=>{return callback();},None=>{return Err("empty");}}}
 on @id(3) Clear(){state.callback=None;}
 }"#;
 let mut s=start(source);request(&mut s,"Make()");live(&s,2);
 assert_eq!(request(&mut s,"Read()").outcome.reply,Some(V::Ok(Box::new(V::U64(19)))));
 request(&mut s,"Clear()");live(&s,0);assert_eq!(s.shared_stats().collected,2);
}
