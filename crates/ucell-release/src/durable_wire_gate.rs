//! Opt-in durable wire request gate using the existing fsync-backed
//! DurableInbox. It is NOT an exactly-once database transaction.
//!
//! IMPORTANT ordering: admit -> persist intent -> submit to Actor.
//! A crash after persisting intent is UNCERTAIN even when the Actor
//! was never reached. Never auto-retry an uncertain external effect.
use std::collections::BTreeMap;
use std::sync::Arc;
use sha2::{Digest,Sha256};
use ucell_inbox::{DurableInbox,ActorKey,RequestKey,Admission};
use ucell_schema::{Value,encode as encode_value,decode as decode_value};
use ucell_wire::{WireEnvelope,WireResponse};

#[derive(Debug)]
pub enum WireGateError{
 InvalidIdentity,
 Wire(ucell_wire::Error),
 Response(ucell_wire::ResponseError),
 Schema(ucell_schema::Error),
 Journal(ucell_inbox::Error),
 ReplayCorrupt,
 WrongResponse,
}
impl From<ucell_wire::Error> for WireGateError{
 fn from(e:ucell_wire::Error)->Self{Self::Wire(e)}
}
impl From<ucell_wire::ResponseError> for WireGateError{
 fn from(e:ucell_wire::ResponseError)->Self{Self::Response(e)}
}
impl From<ucell_schema::Error> for WireGateError{
 fn from(e:ucell_schema::Error)->Self{Self::Schema(e)}
}
impl From<ucell_inbox::Error> for WireGateError{
 fn from(e:ucell_inbox::Error)->Self{Self::Journal(e)}
}
/// A signed release ID must be obtained from ReleaseManager, and the
/// ActorKey must come from an authenticated, stable actor identity.
/// Slots/generations of a process-local ActorRef are NOT stable IDs.
pub struct DurableWireGate{
 inbox:Arc<DurableInbox>,
 actor:ActorKey,
}
/// A journaled request which has NOT yet crossed the irreversible
/// dispatch fence. Both New and recovered Prepared entries have a
/// stable canonical request fingerprint and release identity.
pub struct PreparedWireIntent{
 inbox:Arc<DurableInbox>,
 key:RequestKey,
 release_id:[u8;32],
 actor_type_id:u128,
 handler_id:u32,
 schema_version:u32,
}
/// A request whose dispatch intent has been fsync-backed. It may
/// execute (or may already have executed) exactly once at the Host
/// admission layer; failures after this state are UNCERTAIN until
/// an external reconciliation or authoritative completion.
pub struct DispatchedWireIntent{intent:PreparedWireIntent}
pub enum WireGateAdmission{
 New(PreparedWireIntent),
 Prepared(PreparedWireIntent),
 Uncertain,
 /// Fully fsync-backed response bytes. Resend the exact same bytes,
 /// never re-run the original Effect or Actor message.
 Committed(Vec<u8>),
}
impl DurableWireGate{
 pub fn new(inbox:Arc<DurableInbox>,actor:ActorKey)->Result<Self,WireGateError>{
  if actor.durable_id==0||actor.incarnation==0{
   return Err(WireGateError::InvalidIdentity);
  }
  Ok(Self{inbox,actor})
 }
 pub fn actor(&self)->ActorKey{self.actor}
 /// Host must verify that release_id belongs to this Actor's signed
 /// prepared CodeImage BEFORE calling admit(). Caller-supplied request
 /// bytes never authorize loading native code or accessing an Actor.
 pub fn admit(
  &self,release_id:[u8;32],wire:&WireEnvelope
 )->Result<WireGateAdmission,WireGateError>{
  if release_id==[0;32]||wire.request_id==0||
     wire.actor_type_id==0{
   return Err(WireGateError::InvalidIdentity);
  }
  let bytes=ucell_wire::encode(wire)?;
  let fingerprint:[u8;32]=Sha256::digest(&bytes).into();
  let prepared=Value::Record(BTreeMap::from([
   (1,Value::Bytes(wire.actor_type_id.to_le_bytes().to_vec())),
   (2,Value::U64(wire.schema_version as u64)),
   (3,Value::U64(wire.handler_id as u64)),
   (4,wire.arguments.clone()),
  ]));
  let frame=encode_value(&prepared)?;
  let key=RequestKey{actor:self.actor,request_id:wire.request_id};
  let result=self.inbox.prepare(key,release_id,fingerprint,&frame)?;
  let intent=PreparedWireIntent{
   inbox:Arc::clone(&self.inbox),
   key,release_id,actor_type_id:wire.actor_type_id,
   handler_id:wire.handler_id,schema_version:wire.schema_version,
  };
  match result{
   Admission::New=>Ok(WireGateAdmission::New(intent)),
   Admission::Prepared=>Ok(WireGateAdmission::Prepared(intent)),
   Admission::Uncertain=>Ok(WireGateAdmission::Uncertain),
   Admission::Committed(raw)=>{
    let Value::Bytes(packet)=decode_value(&raw)? else{
     return Err(WireGateError::ReplayCorrupt);
    };
    let response=ucell_wire::response::decode(&packet)?;
    if !intent.matches(&response){
     return Err(WireGateError::ReplayCorrupt);
    }
    Ok(WireGateAdmission::Committed(packet))
   }
  }
 }
 pub fn pending_reconciliation(&self)->Vec<RequestKey>{
  self.inbox.pending_reconciliation().into_iter()
   .filter_map(|(key,_)|if key.actor==self.actor{Some(key)}else{None})
   .collect()
 }
}
impl PreparedWireIntent{
 pub fn key(&self)->RequestKey{self.key}
 pub fn release_id(&self)->[u8;32]{self.release_id}
 fn matches(&self,response:&WireResponse)->bool{
  response.request_id==self.key.request_id&&
  response.actor_type_id==self.actor_type_id&&
  response.handler_id==self.handler_id&&
  response.client_schema_version==self.schema_version
 }
 /// MUST happen before enqueueing any operation that can reach guest
 /// code or external Effects. A crash after this point requires
 /// reconciliation, not an automatic replay of the native call.
 pub fn mark_dispatched(self)->Result<DispatchedWireIntent,WireGateError>{
  // The ticket binds its original inbox handle. It can never be
  // mistakenly advanced in another Actor's or namespace's journal.
  self.inbox.mark_dispatched(self.key)?;
  Ok(DispatchedWireIntent{intent:self})
 }
}
impl DispatchedWireIntent{
 pub fn key(&self)->RequestKey{self.intent.key}
 /// A terminal response is synced BEFORE the caller is allowed to
 /// acknowledge it to a client. Caller must never interpret this
 /// as atomic commit of the external side effect itself.
 pub fn complete(
  self,response:&WireResponse
 )->Result<Vec<u8>,WireGateError>{
  if !self.intent.matches(response){
   return Err(WireGateError::WrongResponse);
  }
  let packet=ucell_wire::response::encode(response)?;
  let response_value=encode_value(&Value::Bytes(packet.clone()))?;
  self.intent.inbox.complete(self.intent.key,&response_value)?;
  Ok(packet)
 }
}
#[cfg(test)]
mod tests{
 use super::*;
 use std::time::{SystemTime,UNIX_EPOCH};
 use ucell_wire::ResponseStatus;
 fn packet(id:u128)->WireEnvelope{
  WireEnvelope{actor_type_id:77,schema_version:2,
   handler_id:4,request_id:id,
   arguments:Value::Record(BTreeMap::from([
    (1,Value::U64(9))
   ]))
  }
 }
 fn response(id:u128)->WireResponse{
  WireResponse{actor_type_id:77,client_schema_version:2,
   handler_id:4,request_id:id,status:ResponseStatus::Ok,
   value:Value::Bool(true)
  }
 }
 #[test]
 fn committed_wire_response_replays_after_durable_restart_without_reexecution(){
  let nonce=SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
  let path=std::env::temp_dir().join(format!(
   "ucell-wire-gate-{}-{nonce}.journal",std::process::id()
  ));
  let actor=ActorKey{durable_id:200,incarnation:1};
  let request=packet(900);
  let exact={
   let gate=DurableWireGate::new(
    Arc::new(DurableInbox::open(&path).unwrap()),actor
   ).unwrap();
   let WireGateAdmission::New(intent)=gate.admit([9;32],&request).unwrap()
    else{panic!("first admission");};
   let intent=intent.mark_dispatched().unwrap();
   let reply=intent.complete(&response(900)).unwrap();
   match gate.admit([9;32],&request).unwrap(){
    WireGateAdmission::Committed(bytes)=>assert_eq!(bytes,reply),
    _=>panic!("committed response not replayed"),
   }
   reply
  };
  let gate=DurableWireGate::new(
   Arc::new(DurableInbox::open(&path).unwrap()),actor
  ).unwrap();
  let WireGateAdmission::Committed(replayed)=gate.admit([9;32],&request).unwrap()
   else{panic!("restart should replay committed bytes");};
  assert_eq!(replayed,exact);
  assert_eq!(ucell_wire::response::decode(&replayed).unwrap(),response(900));
  drop(gate);
  std::fs::remove_file(&path).unwrap();
 }
 #[test]
 fn prepared_request_survives_crash_without_claiming_effect_was_dispatched(){
  let nonce=SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
  let path=std::env::temp_dir().join(format!(
   "ucell-wire-prepared-{}-{nonce}.journal",std::process::id()
  ));
  let actor=ActorKey{durable_id:800,incarnation:3};
  let wire=packet(715);
  {
   let gate=DurableWireGate::new(
    Arc::new(DurableInbox::open(&path).unwrap()),actor
   ).unwrap();
   assert!(matches!(gate.admit([2;32],&wire).unwrap(),WireGateAdmission::New(_)));
  }
  let gate=DurableWireGate::new(
   Arc::new(DurableInbox::open(&path).unwrap()),actor
  ).unwrap();
  let WireGateAdmission::Prepared(intent)=gate.admit([2;32],&wire).unwrap()
   else{panic!("prepared state lost");};
  let dispatch=intent.mark_dispatched().unwrap();
  assert!(matches!(gate.admit([2;32],&wire).unwrap(),
   WireGateAdmission::Uncertain));
  drop(dispatch);
  drop(gate);
  std::fs::remove_file(path).unwrap();
 }
 #[test]
 fn intent_logged_is_uncertain_and_conflicting_replay_is_rejected(){
  let nonce=SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
  let path=std::env::temp_dir().join(format!(
   "ucell-wire-uncertain-{}-{nonce}.journal",std::process::id()
  ));
  let actor=ActorKey{durable_id:300,incarnation:5};
  let gate=DurableWireGate::new(
   Arc::new(DurableInbox::open(&path).unwrap()),actor
  ).unwrap();
  let wire=packet(301);
  let WireGateAdmission::New(intent)=gate.admit([4;32],&wire).unwrap()
   else{panic!("new")};
  let dispatched=intent.mark_dispatched().unwrap();
  assert!(matches!(gate.admit([4;32],&wire).unwrap(),
   WireGateAdmission::Uncertain));
  assert_eq!(gate.pending_reconciliation(),
   vec![RequestKey{actor,request_id:301}]);
  let changed=WireEnvelope{handler_id:6,..wire.clone()};
  assert!(matches!(gate.admit([4;32],&changed),
   Err(WireGateError::Journal(ucell_inbox::Error::Conflict))));
  assert!(matches!(gate.admit([5;32],&wire),
   Err(WireGateError::Journal(ucell_inbox::Error::Conflict))));
  drop(dispatched);
  drop(gate);
  std::fs::remove_file(&path).unwrap();
 }
 #[test]
 fn cannot_finish_wrong_request_or_actor_identity(){
  let nonce=SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
  let path=std::env::temp_dir().join(format!(
   "ucell-wire-mismatch-{}-{nonce}.journal",std::process::id()
  ));
  let actor=ActorKey{durable_id:501,incarnation:1};
  let gate=DurableWireGate::new(
   Arc::new(DurableInbox::open(&path).unwrap()),actor
  ).unwrap();
  let WireGateAdmission::New(intent)=gate.admit([2;32],&packet(20)).unwrap()
   else{panic!("new")};
  let dispatched=intent.mark_dispatched().unwrap();
  assert!(matches!(dispatched.complete(&response(21)),
   Err(WireGateError::WrongResponse)));
  assert!(matches!(gate.admit([2;32],&packet(20)).unwrap(),
   WireGateAdmission::Uncertain));
  assert!(matches!(gate.admit([0;32],&packet(19)),
   Err(WireGateError::InvalidIdentity)));
  drop(gate);
  std::fs::remove_file(&path).unwrap();
 }
}
