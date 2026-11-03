//! Bounded per-Actor request deduplication and response replay.
//! A repeated request ID with different Handler, typed arguments, or
//! CodeImage identity is rejected; it cannot be silently coalesced.
//! This guarantees at-most-one local queue admission during retention,
//! NOT durable exactly-once effects across process failures.
use std::collections::HashMap;
use std::sync::{Arc,Mutex,MutexGuard};
use std::time::{Duration,Instant};
use sha2::{Digest,Sha256};
use ucellc_actor::nested_contract::ActorTypeContract;
use ucell_mailbox::{Tag,SendError};
use crate::actor_inbox::{ActorInbox,QueuedCall,Receipt,IngressError};
use crate::Fault;

fn lock<T>(m:&Mutex<T>)->MutexGuard<'_,T>{
 m.lock().unwrap_or_else(|p|p.into_inner())
}
#[derive(Clone,Debug,PartialEq,Eq)]
pub enum Duplicate{Pending,Replayed(Receipt)}
#[derive(Clone,Debug,PartialEq,Eq)]
pub enum Admit{Queued,Duplicate(Duplicate)}
#[derive(Debug)]
pub enum AdmissionError{
 Invalid(Fault,QueuedCall),Conflict(QueuedCall),
 Capacity(QueuedCall),Inbox(IngressError),
}
impl AdmissionError{
 pub fn into_call(self)->QueuedCall{
  match self{
   Self::Invalid(_,call)|Self::Conflict(call)|Self::Capacity(call)=>call,
   Self::Inbox(IngressError::Invalid(_,call))=>call,
   Self::Inbox(IngressError::Queue(SendError::Full(call)))=>call,
   Self::Inbox(IngressError::Queue(SendError::Closed(call)))=>call,
   Self::Inbox(IngressError::Queue(SendError::SequenceExhausted(call)))=>call,
  }
 }
}
#[derive(Clone)]
enum Status{
 Pending,
 Completed{receipt:Receipt,expires_at:Instant},
}
struct Entry{fingerprint:[u8;32],status:Status}
struct Index{entries:HashMap<u128,Entry>}
pub struct DeduplicatedInbox{
 inbox:Arc<ActorInbox>,
 contract:Arc<ActorTypeContract>,
 index:Mutex<Index>,
 capacity:usize,
 retention:Duration,
}
impl DeduplicatedInbox{
 pub fn new(
  inbox:Arc<ActorInbox>,contract:Arc<ActorTypeContract>,
  capacity:usize,retention:Duration
 )->Result<Self,Fault>{
  if capacity==0||capacity>1_000_000||retention.is_zero(){
   return Err(Fault::InvalidPlan(
    "request deduplication needs bounded capacity and nonzero retention".into()
   ));
  }
  Ok(Self{
   inbox,contract,index:Mutex::new(Index{entries:HashMap::new()}),
   capacity,retention,
  })
 }
 fn fingerprint(&self,call:&QueuedCall)->Result<[u8;32],Fault>{
  let handler=self.contract.handlers.iter().find(|h|h.id==call.handler_id)
   .ok_or_else(||Fault::InvalidValue("unknown dedup Handler ID".into()))?;
  if handler.arguments.len()!=call.arguments.len(){
   return Err(Fault::InvalidValue("dedup argument count mismatch".into()));
  }
  let mut sha=Sha256::new();
  sha.update(b"ucell.actor.request.v1\0");
  sha.update(self.contract.actor_type_id.to_le_bytes());
  sha.update(self.contract.version.to_le_bytes());
  sha.update(self.contract.directory_hash);
  sha.update(call.handler_id.to_le_bytes());
  sha.update(call.code.version.to_le_bytes());
  sha.update(call.code.release_id);
  sha.update((call.arguments.len() as u32).to_le_bytes());
  for (value,field) in call.arguments.iter().zip(&handler.arguments){
   let payload=field.shape.encode(value)
    .map_err(|e|Fault::InvalidValue(e.0))?;
   sha.update(field.id.to_le_bytes());
   sha.update((payload.len() as u32).to_le_bytes());
   sha.update(&payload);
  }
  Ok(sha.finalize().into())
 }
 fn purge(index:&mut Index,now:Instant){
  index.entries.retain(|_,entry|match &entry.status{
   Status::Pending=>true,
   Status::Completed{expires_at,..}=>*expires_at>now,
  });
 }
 /// Serializes reservation plus mailbox admission under one lock.
 /// Retries with identical typed payloads are merged, but their local
 /// deadline does not change the original in-flight request deadline.
 pub fn submit(&self,call:QueuedCall)->Result<Admit,AdmissionError>{
  let signature=match self.fingerprint(&call){
   Ok(signature)=>signature,
   Err(fault)=>return Err(AdmissionError::Invalid(fault,call)),
  };
  let mut index=lock(&self.index);
  Self::purge(&mut index,Instant::now());
  if let Some(old)=index.entries.get(&call.request_id){
   if old.fingerprint!=signature{return Err(AdmissionError::Conflict(call));}
   return Ok(Admit::Duplicate(match &old.status{
    Status::Pending=>Duplicate::Pending,
    Status::Completed{receipt,..}=>Duplicate::Replayed(receipt.clone()),
   }));
  }
  if index.entries.len()>=self.capacity{
   return Err(AdmissionError::Capacity(call));
  }
  let id=call.request_id;
  match self.inbox.try_send(call){
   Ok(())=>{
    index.entries.insert(id,Entry{fingerprint:signature,status:Status::Pending});
    Ok(Admit::Queued)
   }
   Err(error)=>Err(AdmissionError::Inbox(error)),
  }
 }
 /// On completion, store the already committed Actor receipt once.
 /// A successful reply is never synthesized before state revision CAS.
 pub fn pump(&self,preferred:&[Tag])->Option<Receipt>{
  let receipt=self.inbox.pump(preferred)?;
  let mut index=lock(&self.index);
  if let Some(entry)=index.entries.get_mut(&receipt.request_id){
   if matches!(entry.status,Status::Pending){
    let expiry=Instant::now().checked_add(self.retention)
     .unwrap_or_else(Instant::now);
    entry.status=Status::Completed{
     receipt:receipt.clone(),expires_at:expiry
    };
   }
  }
  Some(receipt)
 }
 pub fn lookup(&self,id:u128)->Option<Duplicate>{
  let mut index=lock(&self.index);
  Self::purge(&mut index,Instant::now());
  Some(match &index.entries.get(&id)?.status{
   Status::Pending=>Duplicate::Pending,
   Status::Completed{receipt,..}=>Duplicate::Replayed(receipt.clone()),
  })
 }
 /// Return original unprocessed requests for handoff, releasing only
 /// their reservations. Already completed replay entries remain.
 pub fn close_and_take_pending(&self)->Vec<QueuedCall>{
  let mut index=lock(&self.index);
  let calls=self.inbox.close_and_take_pending();
  for call in &calls{index.entries.remove(&call.request_id);}
  calls
 }
 pub fn sweep(&self)->usize{
  let mut index=lock(&self.index);
  let before=index.entries.len();
  Self::purge(&mut index,Instant::now());
  before-index.entries.len()
 }
 pub fn tracked(&self)->usize{lock(&self.index).entries.len()}
 pub fn inbox(&self)->&ActorInbox{&self.inbox}
}
