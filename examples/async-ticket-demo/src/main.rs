//! Source-only acceptance scenario for async Actor state, bounded I/O
//! executor and active-version migration fencing (no production IO here).
use std::collections::BTreeMap;
use std::sync::{Arc,mpsc};
use std::time::Duration;
use ucell_app::{self,GuestError,GuestProgram};
use ucell_code_lifetime::CodeImage;
use ucell_effects_executor::EffectExecutor;
use ucell_runtime::Runtime;
use ucell_schema::{decode,Field,Kind,Schema,Value};

fn program(version:u32)->Arc<GuestProgram>{
 let mut fields=vec![Field{id:1,name:"balance".into(),kind:Kind::I64,default:None}];
 if version>=2{
  fields.push(Field{id:2,name:"enabled".into(),kind:Kind::Bool,
   default:Some(Value::Bool(true))});
 }
 let schema=Schema{type_id:0xC11_u128,version,fields};
 let image=Arc::new(CodeImage::new(version as u64,[version as u8;32],version,()));
 Arc::new(GuestProgram::new(image,schema,
  |_actor,state,message|{
   let Value::Record(fields)=state else{return Err(GuestError::Rejected)};
   let Value::I64(delta)=message else{return Err(GuestError::Rejected)};
   let Some(Value::I64(balance))=fields.get_mut(&1) else{
    return Err(GuestError::Rejected);
   };
   *balance=balance.checked_add(*delta).ok_or(GuestError::Rejected)?;
   Ok(Value::I64(*balance))
  },
 ).expect("valid demo program"))
}
fn main(){
 let runtime=Runtime::new(2,16).expect("Actor scheduler");
 let actor=ucell_app::spawn(&runtime,32,program(1),
  Value::Record(BTreeMap::from([(1,Value::I64(0))]))
 ).expect("spawn Actor");
 let mut pool=EffectExecutor::new(2,8).expect("bounded effect pool");

 // Simulate a slow external API. It started using the version 1 snapshot,
 // then the default Actor code upgrades to version 2 during the wait.
 let old_ticket=actor.snapshot_ticket().expect("owned state snapshot");
 let old_actor=actor.clone();
 let (started_tx,started_rx)=mpsc::sync_channel::<()>(1);
 let (unblock_tx,unblock_rx)=mpsc::sync_channel::<()>(0);
 let (result_tx,result_rx)=mpsc::sync_channel(1);
 pool.handle().try_submit(move||{
  started_tx.send(()).expect("started");
  unblock_rx.recv().expect("complete external operation");
  let candidate=Value::Record(BTreeMap::from([(1,Value::I64(100))]));
  let outcome=old_actor.commit_ticket(old_ticket,candidate,Duration::from_secs(2));
  result_tx.send(outcome).expect("send conflict result");
 }).expect("bounded admission");
 started_rx.recv_timeout(Duration::from_secs(2)).expect("worker started");

 // Migration is serialized against Actor handlers. The first async effect
 // cannot overwrite the new schema or Actor revision after this boundary.
 actor.migrate_additive(program(2)).expect("additive migration");
 unblock_tx.send(()).expect("finish slow effect");
 let stale=result_rx.recv_timeout(Duration::from_secs(2)).expect("stale response");
 assert_eq!(stale,Err(ucell_app::CallError::Guest(GuestError::StateConflict)));

 // A new invocation reads version 2 and preserves all required fields.
 let fresh_ticket=actor.snapshot_ticket().expect("current state");
 let Value::Record(mut fields)=decode(&fresh_ticket.snapshot).expect("canonical")
  else{panic!("expected record")};
 assert_eq!(fields.get(&2),Some(&Value::Bool(true)));
 fields.insert(1,Value::I64(42));
 assert!(actor.commit_ticket(fresh_ticket,Value::Record(fields),
  Duration::from_secs(2)).is_ok());
 assert_eq!(actor.call(Value::I64(1),Duration::from_secs(2)),
  Ok(Value::I64(43)));

 pool.shutdown();
 println!("async optimistic Actor state: old version fenced, new version result=43");
}
