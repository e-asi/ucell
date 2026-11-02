//! Opt-in real PostgreSQL integration; never run during source-first
//! development. Set UCELL_TEST_PG_DSN for an isolated test database.
//! This exercises single-row SQL CAS, NOT network partition/power loss.
//! NoTls is ONLY for local ephemeral tests, never production.
use std::path::PathBuf;
use std::time::{Duration,SystemTime,UNIX_EPOCH};
use postgres::{Client,NoTls};
use ucell_inbox::{
 ActorKey,ActiveSegment,DurableInbox,JournalHead,SegmentAuthority,
 OwnerEpochAuthority
};
use ucell_postgres_authority::PgAuthority;

#[test]
#[ignore = "requires isolated PostgreSQL; never run with production authority"]
fn postgresql_reviews_and_atomically_adopts_three_orphan_transitions(){
 use std::collections::BTreeMap;
 use ucell_inbox::{RequestKey,Phase,Admission};
 use ucell_schema::{Value,encode};
 let dsn=std::env::var("UCELL_TEST_PG_DSN").expect("isolated DB required");
 let authority=std::sync::Arc::new(PgAuthority::new(
  Client::connect(&dsn,NoTls).unwrap()
 ));
 authority.migrate().unwrap();
 let nonce=SystemTime::now().duration_since(UNIX_EPOCH)
  .unwrap().as_nanos();
 let actor=ActorKey{durable_id:nonce.max(1),
  incarnation:std::process::id() as u64};
 let path=std::env::temp_dir().join(format!(
  "ucell-pg-batch-{}-{nonce}.log",std::process::id()
 ));
 let baseline=DurableInbox::open(&path).unwrap();
 let head=baseline.checked_head().unwrap();
 drop(baseline);
 authority.bootstrap(actor,&path,head).unwrap();
 let frame=encode(&Value::Record(BTreeMap::new())).unwrap();
 let response=encode(&Value::U64(15)).unwrap();
 let request=RequestKey{actor,request_id:8};
 let writer=DurableInbox::open_existing(&path,0).unwrap();
 writer.prepare(request,[1;32],[2;32],&frame).unwrap();
 writer.mark_dispatched(request).unwrap();
 writer.complete(request,&response).unwrap();
 let after=writer.checked_head().unwrap();
 drop(writer);
 let owner=authority.claim(actor,nonce^0x998877,
  Duration::from_secs(30)).unwrap();
 let adopted=DurableInbox::adopt_reviewed_tail_from_authority(
  owner,authority.clone(),|report,records|{
   assert!(report.review_complete());
   assert_eq!(records.len(),3);
   assert_eq!(records[0].phase,Phase::Prepared);
   assert_eq!(records[1].phase,Phase::IntentLogged);
   assert_eq!(records[2].phase,Phase::Committed);
   assert_eq!(records[2].record_tip,after.tip);
   assert_eq!(records[0].release_id,[1;32]);
   assert_eq!(records[0].request_fingerprint,[2;32]);
   Ok(())
  }
 ).unwrap();
 assert_eq!(adopted.checked_head().unwrap(),after);
 assert_eq!(authority.current_segment(owner).unwrap().min_sequence,3);
 assert_eq!(adopted.prepare(request,[1;32],[2;32],&frame).unwrap(),
  Admission::Committed(response));
 drop(adopted);
 authority.release(owner).unwrap();
 std::fs::remove_file(path).unwrap();
}
#[test]
#[ignore = "requires isolated PostgreSQL; never run with production authority"]
fn postgresql_operator_adopts_one_fsynced_orphan_without_effect_reexecution(){
 use ucell_inbox::{TailStatus,RequestKey,Admission};
 use ucell_schema::{Value,encode};
 use std::collections::BTreeMap;
 let dsn=std::env::var("UCELL_TEST_PG_DSN").expect("isolated DB required");
 let authority=std::sync::Arc::new(PgAuthority::new(
  Client::connect(&dsn,NoTls).unwrap()
 ));
 authority.migrate().unwrap();
 let nonce=SystemTime::now().duration_since(UNIX_EPOCH)
  .unwrap().as_nanos();
 let actor=ActorKey{durable_id:nonce.max(1),
  incarnation:std::process::id() as u64};
 let path=std::env::temp_dir().join(format!(
  "ucell-pg-orphan-{}-{nonce}.log",std::process::id()
 ));
 let genesis=JournalHead{sequence:0,tip:[0;32]};
 let fresh=DurableInbox::open(&path).unwrap();
 assert_eq!(fresh.checked_head().unwrap(),genesis);
 drop(fresh);
 authority.bootstrap(actor,&path,genesis).unwrap();
 let key=RequestKey{actor,request_id:1};
 let frame=encode(&Value::Record(BTreeMap::new())).unwrap();
 // Simulate a successfully fsynced append whose external CAS did
 // not happen. No Actoreffect has been executed or acknowledged.
 let local=DurableInbox::open_existing(&path,0).unwrap();
 local.prepare(key,[1;32],[2;32],&frame).unwrap();
 let orphan=local.checked_head().unwrap();
 drop(local);
 let owner=authority.claim(actor,nonce^0x987654321,
  Duration::from_secs(30)).unwrap();
 let report=DurableInbox::inspect_authoritative_tail(
  owner,authority.as_ref()
 ).unwrap();
 assert_eq!(report.status,TailStatus::UnanchoredTail);
 assert_eq!(report.unanchored_records,1);
 assert_eq!(report.local,orphan);
 let retained=DurableInbox::adopt_single_tail_from_authority(
  owner,authority.clone(),|audit|{
   assert_eq!(audit.examples[0].key,key);
   assert_eq!(audit.examples[0].phase,ucell_inbox::Phase::Prepared);
   Ok(())
  }
 ).unwrap();
 assert_eq!(retained.prepare(key,[1;32],[2;32],&frame).unwrap(),
  Admission::Prepared);
 assert_eq!(authority.current_segment(owner).unwrap().exact_head,
  Some(orphan));
 drop(retained);
 authority.release(owner).unwrap();
 std::fs::remove_file(path).unwrap();
}
#[test]
#[ignore = "requires an isolated PostgreSQL database, UCELL_TEST_PG_DSN"]
fn postgresql_fences_old_epoch_and_advances_exact_head_across_rotation(){
 let dsn=std::env::var("UCELL_TEST_PG_DSN")
  .expect("set UCELL_TEST_PG_DSN to an isolated test DB");
 let authority=PgAuthority::new(Client::connect(&dsn,NoTls).unwrap());
 let competitor=PgAuthority::new(Client::connect(&dsn,NoTls).unwrap());
 authority.migrate().unwrap();
 let now=SystemTime::now().duration_since(UNIX_EPOCH)
  .unwrap().as_nanos();
 let actor=ActorKey{
  durable_id:now.max(1),incarnation:std::process::id() as u64
 };
 let source=std::env::temp_dir().join(
  format!("ucell-pg-leader-{}-{now}.log",std::process::id())
 );
 let next=PathBuf::from(format!("{}-next",source.display()));
 let start=DurableInbox::open(&source).unwrap();
 let genesis=start.checked_head().unwrap();
 drop(start);
 authority.bootstrap(actor,&source,genesis).unwrap();
 let owner=authority.claim(actor,now^0xabc,Duration::from_secs(20)).unwrap();
 assert_eq!(owner.epoch,1);
 assert!(competitor.claim(
  actor,now^0xdef,Duration::from_secs(20)
 ).is_err());
 authority.renew(owner,Duration::from_secs(20)).unwrap();
 authority.verify_current(owner).unwrap();
 let request=ucell_inbox::RequestKey{actor,request_id:271};
 let first=authority.execute_once_sql(
  owner,request,[71;32],[99;32],|transaction|{
   let row=transaction.query_one("SELECT 71::bigint AS stored",&[])
    .map_err(|error|ucell_inbox::Error::Io(
     std::io::Error::other(error)
    ))?;
   let n:i64=row.get("stored");
   Ok(n.to_le_bytes().to_vec())
  }
 ).unwrap();
 assert!(matches!(first,
  ucell_postgres_authority::SqlOnceResult::Executed(_)));
 let cached=authority.execute_once_sql(
  owner,request,[71;32],[99;32],|_|panic!(
   "idempotent replay must not invoke SQL side-effect callback"
  )
 ).unwrap();
 assert!(matches!(cached,
  ucell_postgres_authority::SqlOnceResult::Replayed(_)));
 assert_eq!(first.response(),cached.response());
 assert_eq!(authority.confirmed_sql_response(
  owner,request,[71;32],[99;32]
 ).unwrap().as_deref(),Some(first.response()));
 assert!(authority.confirmed_sql_response(
  owner,ucell_inbox::RequestKey{actor,request_id:999},
  [71;32],[99;32]
 ).unwrap().is_none());
 assert!(matches!(authority.confirmed_sql_response(
  owner,request,[71;32],[100;32]
 ),Err(ucell_inbox::Error::Conflict)));
 assert!(matches!(
  authority.execute_once_sql(
   owner,request,[71;32],[100;32],|_|panic!(
    "mismatched fingerprint must not execute SQL"
   )
  ),Err(ucell_inbox::Error::Conflict)
  ));
 let guarded:i64=authority.with_fenced_sql(owner,|transaction|{
  let row=transaction.query_one("SELECT 42::bigint AS value",&[])
   .map_err(|error|ucell_inbox::Error::Io(std::io::Error::other(error)))?;
  Ok(row.get("value"))
 }).unwrap();
 assert_eq!(guarded,42);
 let original=authority.current_segment(owner).unwrap();
 assert!(original.is_legacy_genesis());
 assert_eq!(original.exact_head,Some(genesis));
 let one=JournalHead{sequence:1,tip:[31;32]};
 authority.publish_head(owner,1,genesis,one).unwrap();
 assert!(authority.publish_head(owner,1,genesis,one).is_err());
 let revised=authority.current_segment(owner).unwrap();
 assert_eq!(revised.min_sequence,1);
 assert_eq!(revised.exact_head,Some(one));
 let tip=[39;32];
 let proposed=ActiveSegment{
  owner,generation:2,path:next.clone(),
  anchor:ucell_inbox::CheckpointAnchor{
   source_sequence:one.sequence,source_tip:one.tip,
   checkpoint_tip:tip,
  },
  min_sequence:one.sequence,
  exact_head:Some(JournalHead{sequence:one.sequence,tip}),
 };
 authority.publish_rotation(owner,one,&proposed).unwrap();
 assert!(authority.publish_rotation(owner,one,&proposed).is_err());
 assert_eq!(authority.current_segment(owner).unwrap(),proposed);
 let two=JournalHead{sequence:2,tip:[47;32]};
 authority.publish_head(
  owner,2,JournalHead{sequence:1,tip},two
 ).unwrap();
 assert_eq!(authority.current_segment(owner).unwrap().exact_head,Some(two));
 assert_eq!(authority.current_segment(owner).unwrap().min_sequence,2);
 authority.release(owner).unwrap();
 assert!(authority.verify_current(owner).is_err());
 let mut stale_effect_ran=false;
 assert!(authority.with_fenced_sql(owner,|_|{
  stale_effect_ran=true;
  Ok(())
 }).is_err());
 assert!(!stale_effect_ran,"stale owner entered the SQL Effect transaction");
 let next_owner=authority.claim(
  actor,now^0x123456,Duration::from_secs(20)
 ).unwrap();
 assert_eq!(next_owner.epoch,2);
 let after_failover=authority.execute_once_sql(
  next_owner,request,[71;32],[99;32],|_|panic!(
   "new owner must not reexecute committed SQL effect"
  )
 ).unwrap();
 assert_eq!(after_failover.response(),first.response());
 assert!(matches!(after_failover,
  ucell_postgres_authority::SqlOnceResult::Replayed(_)));
 assert!(authority.publish_head(owner,2,two,JournalHead{
  sequence:3,tip:[53;32]
 }).is_err());
 assert!(authority.current_segment(next_owner).is_ok());
 authority.release(next_owner).unwrap();
 std::fs::remove_file(source).unwrap();
}
