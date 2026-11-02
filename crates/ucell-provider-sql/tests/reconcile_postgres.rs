//! Opt-in real-PostgreSQL proof-to-wire-replay integration fixture.
//! Requires isolated UCELL_TEST_PG_DSN. Never enable this for production.
//! NO test/build execution during source-first development.
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration,SystemTime,UNIX_EPOCH};
use postgres::{Client,NoTls};
 use ucell_inbox::{ActorKey,DurableInbox};
use ucell_postgres_authority::{
 PgAuthority,SqlOnceResult,SharedLeaseScheduler,LeasePollOutcome
};
use ucell_provider_sql::{GuardedSqlActor,Error};
use ucell_release::durable_wire_gate::{
 DurableWireGate,WireGateAdmission
};
use ucell_schema::Value;
use ucell_wire::{WireEnvelope,WireResponse,ResponseStatus};
#[test]
#[ignore = "isolated PostgreSQL required; set UCELL_TEST_PG_DSN"]
fn completed_same_database_effect_is_reconciled_without_reexecution(){
 let dsn=std::env::var("UCELL_TEST_PG_DSN")
  .expect("UCELL_TEST_PG_DSN required");
 // NoTls only allowed on local isolated test DB.
 let authority=Arc::new(PgAuthority::new(
  Client::connect(&dsn,NoTls).unwrap()
 ));
 authority.migrate().unwrap();
 let stamp=SystemTime::now().duration_since(UNIX_EPOCH)
  .unwrap().as_nanos();
 let actor=ActorKey{
  durable_id:stamp.max(1),incarnation:std::process::id() as u64
 };
 let path=std::env::temp_dir().join(format!(
  "ucell-sql-proof-{}-{stamp}.log",std::process::id()
 ));
 let original=DurableInbox::open(&path).unwrap();
 let head=original.checked_head().unwrap();
 drop(original);
 authority.bootstrap(actor,&path,head).unwrap();
 let owner=authority.claim(
  actor,stamp^0x12345,Duration::from_secs(30)
 ).unwrap();
 let inbox=Arc::new(DurableInbox::open_latest_from_authority(
  owner,authority.clone()
 ).unwrap());
 let gate=DurableWireGate::new(inbox,actor).unwrap();
 let wire=WireEnvelope{
  actor_type_id:55,schema_version:1,handler_id:7,
  request_id:9981,
  arguments:Value::Record(BTreeMap::from([(1,Value::U64(8))]))
 };
 let WireGateAdmission::New(intent)=gate.admit([9;32],&wire).unwrap()
 else{panic!("new Actor request required");};
 let _dispatched=intent.mark_dispatched().unwrap();
 let response=WireResponse{
  actor_type_id:55,client_schema_version:1,handler_id:7,
  request_id:9981,status:ResponseStatus::Ok,
  value:Value::U64(80),
 };
 let packet=ucell_wire::response::encode(&response).unwrap();
 let scheduler=SharedLeaseScheduler::new(
  authority.clone(),16
 ).unwrap();
 let bridge=GuardedSqlActor::new_registered(
  authority.clone(),&scheduler,owner,
  Duration::from_secs(30),Duration::from_secs(5)
 ).unwrap();
 let report=scheduler.poll(1);
 assert_eq!(report.len(),1);
 assert_eq!(report[0].owner,owner);
 assert_eq!(report[0].outcome,LeasePollOutcome::Healthy);
 assert!(!bridge.is_fenced());
 assert!(matches!(bridge.execute_wire_once(
  &gate,&wire,[9;32],|transaction|{
   // Application SQL runs inside the fenced owner-row transaction.
   transaction.query_one("SELECT 1",&[])
    .map_err(|e|ucell_inbox::Error::Io(std::io::Error::other(e)))?;
   Ok(response.clone())
  }
 ).unwrap(),SqlOnceResult::Executed(_)));
 assert!(matches!(bridge.execute_wire_once(
  &gate,&wire,[9;32],|_|panic!(
   "previously committed SQL callback cannot execute twice"
  )
 ).unwrap(),SqlOnceResult::Replayed(_)));
 let repaired=bridge.reconcile(&gate,&wire).unwrap().unwrap();
 assert_eq!(repaired,packet);
 assert!(matches!(gate.admit([9;32],&wire).unwrap(),
  WireGateAdmission::Committed(bytes) if bytes==packet
 ));
 assert!(matches!(bridge.reconcile(
  &gate,&wire
 ),Err(Error::NotUncertain)));
 assert!(scheduler.retire(owner));
 assert!(bridge.is_fenced());
 assert!(bridge.execute_wire_once(
  &gate,&wire,[9;32],|_|panic!("retired owner must not execute SQL")
 ).is_err());
 drop(gate);
 authority.release(owner).unwrap();
 std::fs::remove_file(path).unwrap();
}
