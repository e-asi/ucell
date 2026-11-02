//! PostgreSQL-backed independent Actor ownership and journal-segment CAS.
//!
//! Use an authenticated, independently durable PostgreSQL installation.
//! Clients are supplied by the operator (TLS policy is outside this crate).
//! Every CAS runs against ONE row in a PostgreSQL transaction/UPDATE;
//! server clock_timestamp() is authoritative for lease expiration.
//!
//! IMPORTANT: ownership epochs also need verification AT THE EXTERNAL
//! EFFECT PROVIDER'S COMMIT POINT. Journal CAS alone cannot fence a
//! database/payment side effect on another system.
use std::io;
use std::path::{Path,PathBuf};
use std::sync::{Mutex,MutexGuard};
use std::time::Duration;
use postgres::{Client,Row};
use ucell_inbox::{
 ActiveSegment,ActorKey,RequestKey,CheckpointAnchor,Error,
 JournalHead,OwnerEpoch,OwnerEpochAuthority,SegmentAuthority
};

pub mod lease;
pub use lease::{LeaseSupervisor,RenewableOwner};
pub mod shared_lease_scheduler;
pub use shared_lease_scheduler::{SharedLeaseScheduler,ScheduleError,LeasePollEvent,LeasePollOutcome};
pub mod lease_control_plane;
pub use lease_control_plane::{LeaseControlPlane,ControlPlaneError};

pub const SCHEMA_SQL:&str=include_str!("../schema.sql");

fn lock<T>(mutex:&Mutex<T>)->MutexGuard<'_,T>{
 mutex.lock().unwrap_or_else(|poison|poison.into_inner())
}
fn db(err:impl std::fmt::Display)->Error{
 Error::Io(io::Error::other(format!("PostgreSQL authority: {err}")))
}
fn bytes<const N:usize>(row:&Row,column:&str)->Result<[u8;N],Error>{
 let raw:Vec<u8>=row.try_get(column).map_err(db)?;
 raw.try_into().map_err(|_|Error::Corrupt)
}
fn milliseconds(ttl:Duration)->Result<i64,Error>{
 let value=ttl.as_millis();
 // Bound leases to one minute: explicit renewal and fencing are
 // required for long-running native Effects or slow Host shutdown.
 if value==0||value>60_000{return Err(Error::Invalid);}
 i64::try_from(value).map_err(|_|Error::Invalid)
}
fn identity(actor:ActorKey)->Result<(Vec<u8>,Vec<u8>),Error>{
 if actor.durable_id==0||actor.incarnation==0{return Err(Error::Invalid);}
 Ok((actor.durable_id.to_le_bytes().to_vec(),
  actor.incarnation.to_le_bytes().to_vec()))
}
fn selected_path(path:&Path)->Result<String,Error>{
 let name=path.to_str().ok_or(Error::Invalid)?;
 if name.is_empty()||name.len()>4096||!path.is_absolute(){
  return Err(Error::Invalid);
 }
 Ok(name.to_owned())
}
fn segment(row:Row,owner:OwnerEpoch)->Result<ActiveSegment,Error>{
 let generation=u64::from_le_bytes(bytes::<8>(&row,"generation")?);
 let path: String=row.try_get("segment_path").map_err(db)?;
 let record=ActiveSegment{
  owner,generation,path:PathBuf::from(path),
  anchor:CheckpointAnchor{
   source_sequence:u64::from_le_bytes(bytes::<8>(&row,"source_sequence")?),
   source_tip:bytes::<32>(&row,"source_tip")?,
   checkpoint_tip:bytes::<32>(&row,"checkpoint_tip")?,
  },
  min_sequence:u64::from_le_bytes(bytes::<8>(&row,"min_sequence")?),
  exact_head:Some(JournalHead{
   sequence:u64::from_le_bytes(bytes::<8>(&row,"exact_sequence")?),
   tip:bytes::<32>(&row,"exact_tip")?,
  }),
 };
 record.validate()?;
 Ok(record)
}

/// Same-database Effect result. For an existing request, the database
/// returns the identical committed response without executing the SQL
/// callback a second time, even after a new owner claims a higher epoch.
#[derive(Clone,Debug,PartialEq,Eq)]
pub enum SqlOnceResult{
 Executed(Vec<u8>),
 Replayed(Vec<u8>),
}
impl SqlOnceResult{
 pub fn response(&self)->&[u8]{
  match self{Self::Executed(bytes)|Self::Replayed(bytes)=>bytes}
 }
}

/// One synchronous PostgreSQL connection shared behind a small mutex.
/// This backend is deliberately non-pipelined and favors correctness
/// over latency; a remote RTT and WAL flush occur on every head CAS.
/// Use separate dedicated pooling/HA deployment and benchmark later.
pub struct PgAuthority{client:Mutex<Client>}
impl PgAuthority{
 pub fn new(client:Client)->Self{Self{client:Mutex::new(client)}}

 /// Install the independent authority schema. Prefer explicit DBA
 /// migrations in production rather than granting runtime DDL rights.
 pub fn migrate(&self)->Result<(),Error>{
  lock(&self.client).batch_execute(SCHEMA_SQL).map_err(db)
 }

 /// Register the initial, ALREADY EXISTING original journal as an
 /// unowned genesis record. Repeated calls never overwrite the
 /// generation/path or reset a lease. The Host must itself validate
 /// the local log and the independent initial exact head.
 pub fn bootstrap(
  &self,actor:ActorKey,path:&Path,initial:JournalHead
 )->Result<(),Error>{
  // Bootstrap is only safe for a stopped/unowned original journal:
  // take its exclusive OS lock, parse every hash-chained record,
  // verify the externally supplied exact tip, and NEVER manufacture
  // an empty source file by implicitly creating a missing path.
  let inspected=ucell_inbox::DurableInbox::open_existing(
   path,initial.sequence
  )?;
  if inspected.checked_head()?!=initial{return Err(Error::Rollback);}
  drop(inspected);
  let (id,inc)=identity(actor)?;
  let path=selected_path(path)?;
  let zero_epoch=0u64.to_le_bytes().to_vec();
  let zero_token=0u128.to_le_bytes().to_vec();
  let one=1u64.to_le_bytes().to_vec();
  let zero=0u64.to_le_bytes().to_vec();
  let zero_hash=[0u8;32].to_vec();
  let initial_seq=initial.sequence.to_le_bytes().to_vec();
  let initial_tip=initial.tip.to_vec();
  lock(&self.client).execute(
   "INSERT INTO ucell_actor_authority
    (actor_id,incarnation,owner_epoch,owner_token,lease_until,
     generation,segment_path,source_sequence,source_tip,checkpoint_tip,
     min_sequence,exact_sequence,exact_tip)
    VALUES ($1,$2,$3,$4,'-infinity'::timestamptz,
            $5,$6,$7,$8,$9,$10,$11,$12)
    ON CONFLICT(actor_id,incarnation) DO NOTHING",
   &[&id,&inc,&zero_epoch,&zero_token,&one,&path,
     &zero,&zero_hash,&zero_hash,
     &initial_seq,&initial_seq,&initial_tip]
  ).map_err(db)?;
  Ok(())
 }

 /// Claim an expired Actor lease using PostgreSQL row locking.
 /// token MUST be freshly generated by a cryptographic random source
 /// outside this crate and MUST NOT be reused across owner claims.
 /// PostgreSQL assigns monotonically increasing epoch per Actor row.
 pub fn claim(
  &self,actor:ActorKey,token:u128,ttl:Duration
 )->Result<OwnerEpoch,Error>{
  let ttl_ms=milliseconds(ttl)?;
  if token==0{return Err(Error::Invalid);}
  let (id,inc)=identity(actor)?;
  let mut client=lock(&self.client);
  let mut tx=client.transaction().map_err(db)?;
  let row=tx.query_opt(
   "SELECT owner_epoch,owner_token,
      lease_until <= clock_timestamp() AS expired
    FROM ucell_actor_authority
    WHERE actor_id=$1 AND incarnation=$2 FOR UPDATE",
   &[&id,&inc]
  ).map_err(db)?.ok_or(Error::Fenced)?;
  let expired:bool=row.try_get("expired").map_err(db)?;
  if !expired{return Err(Error::Fenced);}
  let previous=u64::from_le_bytes(bytes::<8>(&row,"owner_epoch")?);
  let old_token=u128::from_le_bytes(bytes::<16>(&row,"owner_token")?);
  if old_token==token{return Err(Error::Fenced);}
  let epoch=previous.checked_add(1).ok_or(Error::Capacity)?;
  let new_epoch=epoch.to_le_bytes().to_vec();
  let token_bytes=token.to_le_bytes().to_vec();
  let rows=tx.execute(
   "UPDATE ucell_actor_authority
     SET owner_epoch=$3,owner_token=$4,
         lease_until=clock_timestamp()+
           ($5::bigint * INTERVAL '1 millisecond')
     WHERE actor_id=$1 AND incarnation=$2",
   &[&id,&inc,&new_epoch,&token_bytes,&ttl_ms]
  ).map_err(db)?;
  if rows!=1{return Err(Error::Fenced);}
  tx.commit().map_err(db)?;
  Ok(OwnerEpoch{actor,epoch,token})
 }

 /// Refresh ONLY the still-valid current owner. A completed expiration
 /// cannot be revived: claim() must allocate the next higher epoch.
 pub fn renew(&self,owner:OwnerEpoch,ttl:Duration)->Result<(),Error>{
  owner.validate()?;
  let ttl_ms=milliseconds(ttl)?;
  let (id,inc)=identity(owner.actor)?;
  let epoch=owner.epoch.to_le_bytes().to_vec();
  let token=owner.token.to_le_bytes().to_vec();
  let changed=lock(&self.client).execute(
   "UPDATE ucell_actor_authority
     SET lease_until=clock_timestamp()+
       ($5::bigint * INTERVAL '1 millisecond')
    WHERE actor_id=$1 AND incarnation=$2
      AND owner_epoch=$3 AND owner_token=$4
      AND lease_until>clock_timestamp()",
   &[&id,&inc,&epoch,&token,&ttl_ms]
  ).map_err(db)?;
  if changed==1{Ok(())}else{Err(Error::Fenced)}
 }

 /// Run a DATABASE-LOCAL Effect using the same PostgreSQL
 /// transaction and locked owner row as the lease authority.
 ///
 /// Only mutations performed through the supplied transaction are
 /// fenced. No network calls, payments, external queues or detached
 /// threads are permitted inside the callback: those cannot be rolled
 /// back if an owner expires or this transaction aborts.
 ///
 /// The row-level lock serializes lease claim/release/rotation and
 /// this Effect. The second server-clock check before commit rejects
 /// an Effect that ran past its lease deadline. Never rely on
 /// client wall-clock time or an out-of-transaction SELECT.
 pub fn with_fenced_sql<T,F>(
  &self,owner:OwnerEpoch,run:F
 )->Result<T,Error>
 where F:FnOnce(&mut postgres::Transaction<'_>)->Result<T,Error>{
  owner.validate()?;
  let (id,inc)=identity(owner.actor)?;
  let epoch=owner.epoch.to_le_bytes().to_vec();
  let token=owner.token.to_le_bytes().to_vec();
  let mut client=lock(&self.client);
  let mut transaction=client.transaction().map_err(db)?;
  let row=transaction.query_opt(
   "SELECT lease_until FROM ucell_actor_authority
    WHERE actor_id=$1 AND incarnation=$2
      AND owner_epoch=$3 AND owner_token=$4
      AND lease_until>clock_timestamp()
    FOR UPDATE",
   &[&id,&inc,&epoch,&token]
  ).map_err(db)?;
  if row.is_none(){return Err(Error::Fenced);}
  let result=run(&mut transaction)?;
  // Recheck AFTER all SQL mutations. No newer owner can claim this
  // locked row until the transaction commits or rolls back.
  let still_current:bool=transaction.query_one(
   "SELECT lease_until>clock_timestamp() AS alive
    FROM ucell_actor_authority
    WHERE actor_id=$1 AND incarnation=$2
      AND owner_epoch=$3 AND owner_token=$4",
   &[&id,&inc,&epoch,&token]
  ).map_err(db)?.try_get("alive").map_err(db)?;
  if !still_current{return Err(Error::Fenced);}
  transaction.commit().map_err(db)?;
  Ok(result)
 }

 /// Perform a same-PostgreSQL business operation once per stable
 /// (ActorKey, request_id), across ANY owner-epoch transition.
 ///
 /// The original SQL mutations, immutable fingerprint/release ID and
 /// complete response bytes commit in the SAME PostgreSQL transaction
 /// as the existing owner-row fence. If commit acknowledgement is lost,
 /// a later current owner reads the saved response and NEVER invokes
 /// the callback again. No external I/O is allowed in the callback.
 ///
 /// Request IDs and fingerprints MUST come from authenticated Actor
 /// ingress, not arbitrary untrusted business identifiers. There is
 /// no automatic ledger eviction, cross-provider atomicity, or retry
 /// of a possibly-running out-of-transaction native Effect.
 pub fn execute_once_sql<F>(
  &self,owner:OwnerEpoch,key:RequestKey,
  release_id:[u8;32],fingerprint:[u8;32],effect:F
 )->Result<SqlOnceResult,Error>
 where F:FnOnce(&mut postgres::Transaction<'_>)->Result<Vec<u8>,Error>{
  if key.actor!=owner.actor||key.request_id==0||
     release_id==[0;32]||fingerprint==[0;32]{
   return Err(Error::Invalid);
  }
  let (actor,incarnation)=identity(key.actor)?;
  let request=key.request_id.to_le_bytes().to_vec();
  let release=release_id.to_vec();
  let digest=fingerprint.to_vec();
  self.with_fenced_sql(owner,|transaction|{
   let previous=transaction.query_opt(
    "SELECT release_id,fingerprint,response
     FROM ucell_actor_effect_once
     WHERE actor_id=$1 AND incarnation=$2 AND request_id=$3
     FOR UPDATE",
    &[&actor,&incarnation,&request]
   ).map_err(db)?;
   if let Some(row)=previous{
    let old_release:Vec<u8>=row.try_get("release_id").map_err(db)?;
    let old_fingerprint:Vec<u8>=row.try_get("fingerprint").map_err(db)?;
    if old_release!=release||old_fingerprint!=digest{
     return Err(Error::Conflict);
    }
    let response:Vec<u8>=row.try_get("response").map_err(db)?;
    if response.len()>1024*1024{return Err(Error::Corrupt);}
    return Ok(SqlOnceResult::Replayed(response));
   }
   // The idempotency row is inserted ONLY if the Effect callback
   // succeeds. An error rolls back both business SQL and the row.
   // The outer with_fenced_sql checks lease validity once more
   // AFTER the callback and BEFORE committing the transaction.
   let response=effect(transaction)?;
   if response.len()>1024*1024{return Err(Error::Capacity);}
   let inserted=transaction.execute(
    "INSERT INTO ucell_actor_effect_once
      (actor_id,incarnation,request_id,release_id,fingerprint,response)
     VALUES($1,$2,$3,$4,$5,$6)
     ON CONFLICT DO NOTHING",
    &[&actor,&incarnation,&request,&release,&digest,&response]
   ).map_err(db)?;
   if inserted!=1{return Err(Error::Conflict);}
   Ok(SqlOnceResult::Executed(response))
  })
 }

 /// Independently confirmed provider result for an uncertain
 /// inbox IntentLogged request. The exact stable idempotency key,
 /// release ID and fingerprint MUST match. This is a READ of the
 /// original committed transaction, not a repeat of the Effect.
 ///
 /// None means "not present in this ledger" and is NOT proof that an
 /// out-of-database or in-flight native Effect never happened. Only
 /// Some(bytes) may serve as positive committed-result evidence.
 pub fn confirmed_sql_response(
  &self,owner:OwnerEpoch,key:RequestKey,
  release_id:[u8;32],fingerprint:[u8;32]
 )->Result<Option<Vec<u8>>,Error>{
  if key.actor!=owner.actor||key.request_id==0||
     release_id==[0;32]||fingerprint==[0;32]{
   return Err(Error::Invalid);
  }
  let (actor,incarnation)=identity(key.actor)?;
  let request=key.request_id.to_le_bytes().to_vec();
  let release=release_id.to_vec();
  let digest=fingerprint.to_vec();
  self.with_fenced_sql(owner,|transaction|{
   let row=transaction.query_opt(
    "SELECT release_id,fingerprint,response
     FROM ucell_actor_effect_once
     WHERE actor_id=$1 AND incarnation=$2 AND request_id=$3",
    &[&actor,&incarnation,&request]
   ).map_err(db)?;
   let Some(row)=row else{return Ok(None);};
   let old_release:Vec<u8>=row.try_get("release_id").map_err(db)?;
   let old_fingerprint:Vec<u8>=row.try_get("fingerprint").map_err(db)?;
   if old_release!=release||old_fingerprint!=digest{
    return Err(Error::Conflict);
   }
   let response:Vec<u8>=row.try_get("response").map_err(db)?;
   if response.len()>1024*1024{return Err(Error::Corrupt);}
   Ok(Some(response))
  })
 }

 /// Voluntarily expire the lease. This is NOT a substitute for
 /// provider-side fencing of native Effects already in flight.
 pub fn release(&self,owner:OwnerEpoch)->Result<(),Error>{
  owner.validate()?;
  let (id,inc)=identity(owner.actor)?;
  let epoch=owner.epoch.to_le_bytes().to_vec();
  let token=owner.token.to_le_bytes().to_vec();
  let changed=lock(&self.client).execute(
   "UPDATE ucell_actor_authority
    SET lease_until='-infinity'::timestamptz
    WHERE actor_id=$1 AND incarnation=$2
      AND owner_epoch=$3 AND owner_token=$4",
   &[&id,&inc,&epoch,&token]
  ).map_err(db)?;
  if changed==1{Ok(())}else{Err(Error::Fenced)}
 }
}
impl OwnerEpochAuthority for PgAuthority{
 fn verify_current(&self,owner:OwnerEpoch)->Result<(),Error>{
  owner.validate()?;
  let (id,inc)=identity(owner.actor)?;
  let epoch=owner.epoch.to_le_bytes().to_vec();
  let token=owner.token.to_le_bytes().to_vec();
  let row=lock(&self.client).query_opt(
   "SELECT owner_epoch FROM ucell_actor_authority
    WHERE actor_id=$1 AND incarnation=$2
      AND owner_epoch=$3 AND owner_token=$4
      AND lease_until>clock_timestamp()",
   &[&id,&inc,&epoch,&token]
  ).map_err(db)?;
  if row.is_some(){Ok(())}else{Err(Error::Fenced)}
 }
}
impl SegmentAuthority for PgAuthority{
 fn current_segment(&self,owner:OwnerEpoch)->Result<ActiveSegment,Error>{
  owner.validate()?;
  let (id,inc)=identity(owner.actor)?;
  let epoch=owner.epoch.to_le_bytes().to_vec();
  let token=owner.token.to_le_bytes().to_vec();
  let row=lock(&self.client).query_opt(
   "SELECT generation,segment_path,source_sequence,source_tip,
     checkpoint_tip,min_sequence,exact_sequence,exact_tip
    FROM ucell_actor_authority
    WHERE actor_id=$1 AND incarnation=$2
      AND owner_epoch=$3 AND owner_token=$4
      AND lease_until>clock_timestamp()",
   &[&id,&inc,&epoch,&token]
  ).map_err(db)?.ok_or(Error::Fenced)?;
  segment(row,owner)
 }
 fn publish_rotation(
  &self,owner:OwnerEpoch,expected:JournalHead,
  proposed:&ActiveSegment
 )->Result<(),Error>{
  owner.validate()?;
  proposed.validate()?;
  if proposed.owner!=owner||
     proposed.generation<=1||
     proposed.anchor.source_sequence!=expected.sequence||
     proposed.anchor.source_tip!=expected.tip||
     proposed.min_sequence!=expected.sequence||
     proposed.exact_head!=Some(JournalHead{
      sequence:expected.sequence,tip:proposed.anchor.checkpoint_tip
     }){return Err(Error::Fenced);}
  let prev_generation=proposed.generation.checked_sub(1).ok_or(Error::Fenced)?;
  let path=selected_path(&proposed.path)?;
  let (id,inc)=identity(owner.actor)?;
  let epoch=owner.epoch.to_le_bytes().to_vec();
  let token=owner.token.to_le_bytes().to_vec();
  let previous=prev_generation.to_le_bytes().to_vec();
  let successor=proposed.generation.to_le_bytes().to_vec();
  let seq=expected.sequence.to_le_bytes().to_vec();
  let prev_tip=expected.tip.to_vec();
  let checkpoint_tip=proposed.anchor.checkpoint_tip.to_vec();
  let rows=lock(&self.client).execute(
   "UPDATE ucell_actor_authority SET
     generation=$8,segment_path=$9,
     source_sequence=$10,source_tip=$11,checkpoint_tip=$12,
     min_sequence=$10,exact_sequence=$10,exact_tip=$12
    WHERE actor_id=$1 AND incarnation=$2
      AND owner_epoch=$3 AND owner_token=$4
      AND lease_until>clock_timestamp()
      AND generation=$5 AND exact_sequence=$6 AND exact_tip=$7",
   &[&id,&inc,&epoch,&token,&previous,&seq,&prev_tip,
     &successor,&path,&seq,&prev_tip,&checkpoint_tip]
  ).map_err(db)?;
  if rows==1{Ok(())}else{Err(Error::Fenced)}
 }
 fn publish_reconciled_tail(
  &self,owner:OwnerEpoch,generation:u64,
  expected:JournalHead,updated:JournalHead,records:usize
 )->Result<(),Error>{
  owner.validate()?;
  if generation==0||records<2||
     records>ucell_inbox::tail_recovery::MAX_REVIEW_RECORDS||
     expected.sequence.checked_add(
      u64::try_from(records).map_err(|_|Error::Capacity)?
     )!=Some(updated.sequence)||
     updated.tip==[0;32]{return Err(Error::Fenced);}
  let (id,inc)=identity(owner.actor)?;
  let epoch=owner.epoch.to_le_bytes().to_vec();
  let token=owner.token.to_le_bytes().to_vec();
  let generation=generation.to_le_bytes().to_vec();
  let before_seq=expected.sequence.to_le_bytes().to_vec();
  let before_tip=expected.tip.to_vec();
  let next_seq=updated.sequence.to_le_bytes().to_vec();
  let next_tip=updated.tip.to_vec();
  let changed=lock(&self.client).execute(
   "UPDATE ucell_actor_authority
    SET exact_sequence=$8,exact_tip=$9,min_sequence=$8
    WHERE actor_id=$1 AND incarnation=$2
      AND owner_epoch=$3 AND owner_token=$4
      AND lease_until>clock_timestamp()
      AND generation=$5
      AND exact_sequence=$6 AND exact_tip=$7",
   &[&id,&inc,&epoch,&token,&generation,&before_seq,&before_tip,
     &next_seq,&next_tip]
  ).map_err(db)?;
  if changed==1{Ok(())}else{Err(Error::Fenced)}
 }
 fn publish_reconciled_long_tail(
  &self,owner:OwnerEpoch,generation:u64,
  expected:JournalHead,updated:JournalHead,records:u64
 )->Result<(),Error>{
  owner.validate()?;
  // The journal is capped at 64 MiB; each UCELINBX record has a
  // minimum of 125 header + 32 digest bytes. This independent
  // upper bound prevents an arbitrary multi-million-record CAS.
  const MAX_RECORDS:u64=64*1024*1024/157;
  if generation==0||
     records<=ucell_inbox::tail_recovery::MAX_REVIEW_RECORDS as u64||
     records>MAX_RECORDS||
     expected.sequence.checked_add(records)!=Some(updated.sequence)||
     updated.tip==[0;32]{return Err(Error::Fenced);}
  let (id,inc)=identity(owner.actor)?;
  let epoch=owner.epoch.to_le_bytes().to_vec();
  let token=owner.token.to_le_bytes().to_vec();
  let generation=generation.to_le_bytes().to_vec();
  let before_seq=expected.sequence.to_le_bytes().to_vec();
  let before_tip=expected.tip.to_vec();
  let next_seq=updated.sequence.to_le_bytes().to_vec();
  let next_tip=updated.tip.to_vec();
  // One atomic update: no page checkpoints and no intermediate
  // adoption. A lost DB acknowledgement requires renewed review
  // of the independently selected exact head, never blind retry.
  let changed=lock(&self.client).execute(
   "UPDATE ucell_actor_authority
    SET exact_sequence=$8,exact_tip=$9,min_sequence=$8
    WHERE actor_id=$1 AND incarnation=$2
      AND owner_epoch=$3 AND owner_token=$4
      AND lease_until>clock_timestamp()
      AND generation=$5
      AND exact_sequence=$6 AND exact_tip=$7",
   &[&id,&inc,&epoch,&token,&generation,&before_seq,&before_tip,
     &next_seq,&next_tip]
  ).map_err(db)?;
  if changed==1{Ok(())}else{Err(Error::Fenced)}
 }
 fn publish_head(
  &self,owner:OwnerEpoch,generation:u64,
  expected:JournalHead,updated:JournalHead
 )->Result<(),Error>{
  owner.validate()?;
  if generation==0||expected.sequence.checked_add(1)!=Some(updated.sequence)||
     updated.tip==[0;32]{return Err(Error::Fenced);}
  let (id,inc)=identity(owner.actor)?;
  let epoch=owner.epoch.to_le_bytes().to_vec();
  let token=owner.token.to_le_bytes().to_vec();
  let gen=generation.to_le_bytes().to_vec();
  let previous=expected.sequence.to_le_bytes().to_vec();
  let before=expected.tip.to_vec();
  let current=updated.sequence.to_le_bytes().to_vec();
  let after=updated.tip.to_vec();
  let changed=lock(&self.client).execute(
   "UPDATE ucell_actor_authority
    SET exact_sequence=$8,exact_tip=$9,min_sequence=$8
    WHERE actor_id=$1 AND incarnation=$2
      AND owner_epoch=$3 AND owner_token=$4
      AND lease_until>clock_timestamp()
      AND generation=$5
      AND exact_sequence=$6 AND exact_tip=$7",
   &[&id,&inc,&epoch,&token,&gen,&previous,&before,
     &current,&after]
  ).map_err(db)?;
  if changed==1{Ok(())}else{Err(Error::Fenced)}
 }
}
#[cfg(test)]
mod tests{
 use super::*;
 #[test]
 fn lease_expiry_units_and_explicit_identity_are_checked(){
  assert!(milliseconds(Duration::ZERO).is_err());
  assert_eq!(milliseconds(Duration::from_millis(500)).unwrap(),500);
  assert!(milliseconds(Duration::from_secs(61)).is_err());
  assert!(identity(ActorKey{durable_id:0,incarnation:1}).is_err());
 }
 #[test]
 fn authority_ddl_has_primary_key_and_independent_exact_tip(){
  assert!(SCHEMA_SQL.contains("PRIMARY KEY (actor_id, incarnation)"));
  assert!(SCHEMA_SQL.contains("exact_tip"));
  assert!(SCHEMA_SQL.contains("lease_until"));
 }
}
