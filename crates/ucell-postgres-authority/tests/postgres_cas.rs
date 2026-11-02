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
 assert!(authority.publish_head(owner,2,two,JournalHead{
  sequence:3,tip:[53;32]
 }).is_err());
 assert!(authority.current_segment(next_owner).is_ok());
 authority.release(next_owner).unwrap();
 std::fs::remove_file(source).unwrap();
}
