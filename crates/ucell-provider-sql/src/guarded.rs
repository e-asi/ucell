//! Host-facing owner-fenced SQL Effect driver. A per-Actor durable
//! journal must persist IntentLogged BEFORE this driver is invoked.
//! This never automatically submits a Prepared/uncertain request.
use std::sync::Arc;
use std::time::Duration;
use postgres::Transaction;
use sha2::{Digest,Sha256};
use ucell_inbox::{Error as InboxError,OwnerEpoch,RequestKey};
use ucell_postgres_authority::{
 LeaseSupervisor,SharedLeaseScheduler,PgAuthority,SqlOnceResult
};
use ucell_release::durable_wire_gate::{
 DurableWireGate,ExistingWireRequest
};
use ucell_wire::{WireEnvelope,WireResponse,ResponseStatus};
use super::{Error,reconcile_confirmed_sql,validate_response};

/// Combined lease+provider adapter. The same authoritative
/// PgAuthority instance is used for ownership checks, database
/// transactions and read-only reconciliation evidence.
pub struct GuardedSqlActor{
 authority:Arc<PgAuthority>,
 lease:Arc<LeaseSupervisor<PgAuthority>>,
}
impl GuardedSqlActor{
 pub fn new(
  authority:Arc<PgAuthority>,owner:OwnerEpoch,
  ttl:Duration,heartbeat:Duration
 )->Result<Self,Error>{
  let lease=Arc::new(LeaseSupervisor::new(
   authority.clone(),owner,ttl,heartbeat
  ).map_err(Error::Provider)?);
  Ok(Self{authority,lease})
 }
 /// Register the same lease handle with a shared Host scheduler
 /// BEFORE returning any Effect capability. The caller must drive
 /// scheduler.poll() on an independent Host service scheduler even
 /// while all Actor mailboxes are idle.
 pub fn new_registered(
  authority:Arc<PgAuthority>,
  scheduler:&SharedLeaseScheduler<PgAuthority>,
  owner:OwnerEpoch,ttl:Duration,heartbeat:Duration
 )->Result<Self,Error>{
  let guarded=Self::new(authority,owner,ttl,heartbeat)?;
  scheduler.register(Arc::clone(&guarded.lease))
   .map_err(Error::Schedule)?;
  Ok(guarded)
 }
 /// The returned handle is registered with SharedLeaseScheduler,
 /// and retirement permanently invalidates this SAME Host adapter.
 pub fn lease_handle(&self)->Arc<LeaseSupervisor<PgAuthority>>{
  Arc::clone(&self.lease)
 }
 pub fn owner(&self)->OwnerEpoch{self.lease.owner()}
 pub fn is_fenced(&self)->bool{self.lease.is_fenced()}
 /// Call from shared Host lease scheduler; never rely on incoming
 /// traffic to keep the lease alive while mailbox processing stalls.
 pub fn heartbeat(&self)->Result<bool,Error>{
  self.lease.tick().map_err(Error::Provider)
 }
 fn verify_gate(&self,gate:&DurableWireGate)->Result<(),Error>{
  self.lease.verify_healthy().map_err(Error::Provider)?;
  if gate.actor()!=self.owner().actor||
     gate.owner_epoch()!=Some(self.owner()){
   return Err(Error::WrongOwner);
  }
  Ok(())
 }
 /// Execute the original same-PostgreSQL SQL Effect at most once for
 /// its durable request ID. The callback must execute SQL only using
 /// the supplied TRANSACTION; the entire canonical WireResponse is
 /// recorded atomically with business mutations and can be replayed.
 ///
 /// An IntentLogged journal phase is mandatory. If a previous
 /// execution committed, the callback is NOT invoked again. Provider
 /// errors are not interpreted as proof of nonexecution.
 pub fn execute_wire_once<F>(
  &self,gate:&DurableWireGate,
  wire:&WireEnvelope,release_id:[u8;32],
  effect:F
 )->Result<SqlOnceResult,Error>
 where F:FnOnce(&mut Transaction<'_>)->Result<WireResponse,InboxError>{
  self.verify_gate(gate)?;
  match gate.lookup_existing(wire).map_err(Error::Gate)?{
   Some(ExistingWireRequest::Uncertain{release_id:original})
     if original==release_id=>{},
   _=>return Err(Error::NotUncertain),
  };
  let encoded=ucell_wire::encode(wire).map_err(Error::Request)?;
  let fingerprint:[u8;32]=Sha256::digest(&encoded).into();
  let key=RequestKey{
   actor:gate.actor(),request_id:wire.request_id
  };
  let result=self.authority.execute_once_sql(
   self.owner(),key,release_id,fingerprint,|transaction|{
    let response=effect(transaction)?;
    if response.status!=ResponseStatus::Ok||
       response.actor_type_id!=wire.actor_type_id||
       response.client_schema_version!=wire.schema_version||
       response.handler_id!=wire.handler_id||
       response.request_id!=wire.request_id{
     return Err(InboxError::Conflict);
    }
    ucell_wire::response::encode(&response).map_err(|_|
     InboxError::Invalid
    )
   }
  ).map_err(Error::Provider)?;
  // Also check the previously committed bytes on replay: no
  // response from another signed Handler can be returned.
  validate_response(wire,result.response())?;
  // A registered lease can be retired while the SQL transaction is
  // in flight. SQL may have committed, but return an uncertain error
  // rather than reporting a stale Host as current.
  self.lease.verify_healthy().map_err(Error::Provider)?;
  Ok(result)
 }
 /// Only a matching, positively committed canonical SQL receipt
 /// can settle the original IntentLogged journal response.
 pub fn reconcile(
  &self,gate:&DurableWireGate,wire:&WireEnvelope
 )->Result<Option<Vec<u8>>,Error>{
  self.verify_gate(gate)?;
  reconcile_confirmed_sql(
   gate,self.owner(),self.authority.as_ref(),wire
  )
 }
}
