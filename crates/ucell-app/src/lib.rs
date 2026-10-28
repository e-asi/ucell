//! Integrated version-bound Actor handlers with atomic boundary migration.
//! Rust business handlers are used until the native guest ABI is finalized.
use std::panic::{catch_unwind,AssertUnwindSafe};
use std::collections::{HashMap,VecDeque};
use sha2::{Digest,Sha256};
use std::sync::{mpsc,Arc,Mutex,MutexGuard};
use std::time::Duration;
use ucell_code_lifetime::CodeImage;
use ucell_runtime::{ActorContext,ActorDecision,ActorId,ActorRef,Runtime,RuntimeError,SendError};
use ucell_schema::{decode,encode,Error as SchemaError,Schema,Value};
use ucell_wire::{WireEnvelope,WireRegistry,Error as WireError};

fn lock<T>(m:&Mutex<T>)->MutexGuard<'_,T>{
 m.lock().unwrap_or_else(|e|e.into_inner())
}
#[derive(Debug,Clone,PartialEq,Eq)]
pub enum GuestError{Rejected,Panicked,Schema(SchemaError),Wire(WireError),Version,Migration,ReplayConflict,ReplayResultUnavailable}
impl From<SchemaError> for GuestError{
 fn from(e:SchemaError)->Self{Self::Schema(e)}
}
pub type GuestHandler=
 dyn Fn(ActorId,&mut Value,&Value)->Result<Value,GuestError>+Send+Sync+'static;
pub struct GuestProgram{
 pub code:Arc<CodeImage>,
 pub schema:Schema,
 handler:Arc<GuestHandler>,
}
impl GuestProgram{
 pub fn new<F>(code:Arc<CodeImage>,schema:Schema,handler:F)->Result<Self,GuestError>
 where F:Fn(ActorId,&mut Value,&Value)->Result<Value,GuestError>+Send+Sync+'static{
  if code.state_schema!=schema.version{return Err(GuestError::Version);}
  Ok(Self{code,schema,handler:Arc::new(handler)})
 }
}
/// Bounded, per-Actor idempotency window, shared across code versions.
/// Not a durable replay store and not a network authentication mechanism.
const REPLAY_LIMIT:usize=1024;
const REPLAY_BYTES:usize=4*1024*1024;
const MAX_CACHED_REPLY:usize=128*1024;
struct CachedReply{
 fingerprint:[u8;32],
 response:Option<Value>,
 size:usize,
}
struct ReplayWindow{
 entries:HashMap<u128,CachedReply>,
 order:VecDeque<u128>,
 bytes:usize,
}
impl ReplayWindow{
 fn new()->Self{
  Self{entries:HashMap::new(),order:VecDeque::new(),bytes:0}
 }
 fn lookup(&self,id:u128,fingerprint:&[u8;32])->Option<Result<Value,GuestError>>{
  self.entries.get(&id).map(|entry|{
   if &entry.fingerprint!=fingerprint{return Err(GuestError::ReplayConflict);}
   entry.response.clone().ok_or(GuestError::ReplayResultUnavailable)
  })
 }
 fn remember(&mut self,id:u128,fingerprint:[u8;32],result:&Value,encoded_size:usize){
  if id==0{return;} // Fire-and-forget messages are deliberately not deduplicated.
  let cacheable=encoded_size<=MAX_CACHED_REPLY;
  let cost=if cacheable{encoded_size}else{0};
  while self.entries.len()>=REPLAY_LIMIT||
    self.bytes.checked_add(cost).is_none_or(|n|n>REPLAY_BYTES){
   let Some(oldest)=self.order.pop_front() else{break;};
   if let Some(removed)=self.entries.remove(&oldest){
    self.bytes-=removed.size;
   }
  }
  self.bytes+=cost;
  self.order.push_back(id);
  self.entries.insert(id,CachedReply{
   fingerprint,response:cacheable.then(||result.clone()),size:cost,
  });
 }
}
struct CellState{
 program:Arc<GuestProgram>,
 value:Value,
 replay:ReplayWindow,
}
pub struct ProgramCell{inner:Mutex<CellState>}
impl ProgramCell{
 pub fn new(program:Arc<GuestProgram>,value:Value)->Result<Self,GuestError>{
  let value=program.schema.materialize(&value)?;
  Ok(Self{inner:Mutex::new(CellState{program,value,replay:ReplayWindow::new()})})
 }
 pub fn version(&self)->u64{lock(&self.inner).program.code.version}
 pub fn snapshot(&self)->Result<Vec<u8>,GuestError>{
  Ok(encode(&lock(&self.inner).value)?)
 }
 fn dispatch(&self,actor:ActorId,inbound:&Inbound)->Result<Value,GuestError>{
  let mut cell=lock(&self.inner);
  // Snapshot version and adapt the incoming message *under the very same*
  // exclusive cell lock that guards migrations and native handler execution.
  // A send racing with an upgrade is interpreted by the actual execution
  // version, never by the version observed by the sender.
  let fingerprint=match inbound{
   Inbound::Raw(_)=>None,
   Inbound::Wire(wire,_) if wire.request_id==0=>None,
   Inbound::Wire(wire,_)=>{
    // Hash the complete canonical request (including Actor type, handler ID
    // and argument bytes), so reusing a request ID for a DIFFERENT request
    // fails instead of replaying an unrelated cached response.
    let bytes=ucell_wire::encode(wire).map_err(GuestError::Wire)?;
    let fingerprint:[u8;32]=Sha256::digest(&bytes).into();
    if let Some(cached)=cell.replay.lookup(wire.request_id,&fingerprint){
     return cached;
    }
    Some((wire.request_id,fingerprint))
   }
  };
  let message=match inbound{
   Inbound::Raw(value)=>value.clone(),
   Inbound::Wire(wire,registry)=>registry.adapt_to_guest(
    wire,cell.program.schema.version,cell.program.schema.type_id
   ).map_err(GuestError::Wire)?,
  };
  // Strong CodeImage pin covers the entire native handler or closure call.
  let program=Arc::clone(&cell.program);
  let _code_guard=Arc::clone(&program.code);
  let mut shadow=cell.value.clone();
  let response=catch_unwind(AssertUnwindSafe(||(program.handler)(actor,&mut shadow,&message)))
   .map_err(|_|GuestError::Panicked)??;
  let committed=program.schema.materialize(&shadow)?;
  // A response too large for the bounded cache receives a tombstone. This
  // protects from a repeated side effect, but a duplicate cannot receive
  // its original large reply and gets ReplayResultUnavailable instead.
  let encoded_response=if fingerprint.is_some(){
   Some(encode(&response)?.len())
  }else{None};
  cell.value=committed;
  if let (Some((id,digest)),Some(size))=(fingerprint,encoded_response){
   cell.replay.remember(id,digest,&response,size);
  }
  Ok(response)
 }
 /// Migration acquires the SAME exclusive boundary as message execution.
 /// Never migrate a suspended continuation; there are none in this backend.
 pub fn migrate<F>(&self,target:Arc<GuestProgram>,adapter:F)->Result<(),GuestError>
 where F:FnOnce(&Value)->Result<Value,GuestError>{
  let mut cell=lock(&self.inner);
  if cell.program.code.version==target.code.version{return Ok(());}
  if cell.program.schema.type_id!=target.schema.type_id||
   target.schema.version<cell.program.schema.version{
   return Err(GuestError::Version);
  }
  let snapshot=decode(&encode(&cell.value)?)?;
  let candidate=catch_unwind(AssertUnwindSafe(||adapter(&snapshot)))
   .map_err(|_|GuestError::Panicked)??;
  let candidate=target.schema.materialize(&candidate)?;
  // Both the state and handler/code snapshot become visible together.
  let old=std::mem::replace(&mut cell.program,target);
  cell.value=candidate;
  drop(old);
  Ok(())
 }
 pub fn migrate_additive(&self,target:Arc<GuestProgram>)->Result<(),GuestError>{
  let mut cell=lock(&self.inner);
  if cell.program.code.version==target.code.version{return Ok(());}
  if target.schema.version<cell.program.schema.version{
   return Err(GuestError::Version);
  }
  let next=cell.program.schema.adapt(&target.schema,&cell.value)?;
  target.schema.validate(&next)?;
  let old=std::mem::replace(&mut cell.program,target);
  cell.value=next;drop(old);Ok(())
 }
}
enum Inbound{
 Raw(Value),
 Wire(WireEnvelope,Arc<WireRegistry>),
}
struct Envelope{
 message:Inbound,
 reply:Option<mpsc::SyncSender<Result<Value,GuestError>>>,
}
fn raw_error(error:SendError<Envelope>)->SendError<Value>{
 let message=match error{
  SendError::Full(env)=>return SendError::Full(match env.message{
   Inbound::Raw(value)=>value,Inbound::Wire(..)=>unreachable!("raw sender envelope")
  }),
  SendError::Closed(env)=>return SendError::Closed(match env.message{
   Inbound::Raw(value)=>value,Inbound::Wire(..)=>unreachable!("raw sender envelope")
  }),
  SendError::RuntimeStopped(env)=>env.message,
 };
 let Inbound::Raw(value)=message else{unreachable!("raw sender envelope");};
 SendError::RuntimeStopped(value)
}
pub struct VersionedActorRef{
 address:ActorRef<Envelope>,
 cell:Arc<ProgramCell>,
}
impl Clone for VersionedActorRef{
 fn clone(&self)->Self{Self{address:self.address.clone(),cell:Arc::clone(&self.cell)}}
}
#[derive(Debug,Clone,PartialEq,Eq)]
pub enum CallError{Full,Closed,Stopped,Timeout,Guest(GuestError)}
impl VersionedActorRef{
 pub fn id(&self)->ActorId{self.address.id()}
 pub fn version(&self)->u64{self.cell.version()}
 pub fn snapshot(&self)->Result<Vec<u8>,GuestError>{self.cell.snapshot()}
 pub fn send(&self,message:Value)->Result<(),SendError<Value>>{
  self.address.try_send(Envelope{message:Inbound::Raw(message),reply:None})
   .map_err(raw_error)
 }
 /// Versioned messages are adapted only when their Actor's turn begins,
 /// under the same mutex as state migration.
 pub fn send_wire(
  &self,message:WireEnvelope,registry:Arc<WireRegistry>
 )->Result<(),CallError>{
  self.address.try_send(Envelope{
   message:Inbound::Wire(message,registry),reply:None
  }).map_err(Self::admission_error)
 }
 fn admission_error(error:SendError<Envelope>)->CallError{
  match error{
   SendError::Full(_)=>CallError::Full,
   SendError::Closed(_)=>CallError::Closed,
   SendError::RuntimeStopped(_)=>CallError::Stopped,
  }
 }
 pub fn call_wire(
  &self,message:WireEnvelope,registry:Arc<WireRegistry>,timeout:Duration
 )->Result<Value,CallError>{
  let (tx,rx)=mpsc::sync_channel(1);
  self.address.try_send(Envelope{
   message:Inbound::Wire(message,registry),reply:Some(tx)
  }).map_err(Self::admission_error)?;
  rx.recv_timeout(timeout).map_err(|_|CallError::Timeout)?
   .map_err(CallError::Guest)
 }
 /// Synchronous caller, intended for external threads / blocking pools only.
 /// Do not block an Actor worker waiting for another Actor response.
 pub fn call(&self,message:Value,timeout:Duration)->Result<Value,CallError>{
  let (tx,rx)=mpsc::sync_channel(1);
  self.address.try_send(Envelope{message:Inbound::Raw(message),reply:Some(tx)})
   .map_err(|err|match err{
    SendError::Full(_)=>CallError::Full,
    SendError::Closed(_)=>CallError::Closed,
    SendError::RuntimeStopped(_)=>CallError::Stopped,
   })?;
  rx.recv_timeout(timeout).map_err(|_|CallError::Timeout)?
   .map_err(CallError::Guest)
 }
 pub fn migrate<F>(&self,program:Arc<GuestProgram>,converter:F)->Result<(),GuestError>
 where F:FnOnce(&Value)->Result<Value,GuestError>{
  self.cell.migrate(program,converter)
 }
 pub fn migrate_additive(&self,program:Arc<GuestProgram>)->Result<(),GuestError>{
  self.cell.migrate_additive(program)
 }
}
pub fn spawn(
 runtime:&Runtime,capacity:usize,program:Arc<GuestProgram>,initial:Value,
)->Result<VersionedActorRef,SpawnError>{
 let cell=Arc::new(ProgramCell::new(program,initial).map_err(SpawnError::Guest)?);
 let handler_cell=Arc::clone(&cell);
 let address=runtime.spawn(capacity,move |envelope:Envelope,_context:&ActorContext|{
  let result=handler_cell.dispatch(_context.id,&envelope.message);
  if let Some(reply)=envelope.reply{let _=reply.send(result);}
  ActorDecision::Continue
 }).map_err(SpawnError::Runtime)?;
 Ok(VersionedActorRef{address,cell})
}
#[derive(Debug)]
pub enum SpawnError{Runtime(RuntimeError),Guest(GuestError)}
#[cfg(test)]
mod tests{
 use super::*;
 use std::collections::BTreeMap;
 use ucell_schema::{Field,Kind};
 fn schema(version:u32)->Schema{
  let mut fields=vec![Field{id:1,name:"counter".into(),kind:Kind::I64,default:None}];
  if version==2{fields.push(Field{id:2,name:"energy".into(),
   kind:Kind::U64,default:Some(Value::U64(100))});}
  Schema{type_id:100,version,fields}
 }
 fn program(v:u32)->Arc<GuestProgram>{
  Arc::new(GuestProgram::new(Arc::new(CodeImage::new(
   v as u64,[v as u8;32],v,())),schema(v),|_actor,state,message|{
   let Value::Record(fields)=state else{return Err(GuestError::Rejected);};
   let Value::I64(delta)=message else{return Err(GuestError::Rejected);};
   let Some(Value::I64(counter))=fields.get_mut(&1) else{return Err(GuestError::Rejected);};
   *counter=counter.checked_add(*delta).ok_or(GuestError::Rejected)?;
   Ok(Value::I64(*counter))
  }).unwrap())
 }
 #[test]
 fn wire_message_adapts_after_migration_in_execution_context(){
  use ucell_schema::{Field,Kind};
  let runtime=Runtime::new(2,8).unwrap();
  let handler=|version:u32|{
   Arc::new(GuestProgram::new(Arc::new(CodeImage::new(
    version as u64,[version as u8;32],version,())),schema(version),
    |_actor,state,message|{
     let Value::Record(args)=message else{return Err(GuestError::Rejected);};
     if args.get(&0)!=Some(&Value::U64(1)){return Err(GuestError::Rejected);}
     let Some(Value::I64(amount))=args.get(&1) else{return Err(GuestError::Rejected);};
     let Value::Record(fields)=state else{return Err(GuestError::Rejected);};
     let Some(Value::I64(counter))=fields.get_mut(&1) else{return Err(GuestError::Rejected);};
     *counter=counter.checked_add(*amount).ok_or(GuestError::Rejected)?;
     Ok(Value::I64(*counter))
    }).unwrap())
  };
  let actor=spawn(&runtime,16,handler(1),
   Value::Record(BTreeMap::from([(1,Value::I64(0))]))).unwrap();
  let wire_registry=Arc::new(WireRegistry::new());
  wire_registry.register(100,1,Schema{type_id:100,version:1,fields:vec![
   Field{id:1,name:"amount".into(),kind:Kind::I64,default:None}
  ]}).unwrap();
  wire_registry.register(100,1,Schema{type_id:100,version:2,fields:vec![
   Field{id:1,name:"amount".into(),kind:Kind::I64,default:None},
   Field{id:2,name:"notify".into(),kind:Kind::Bool,default:Some(Value::Bool(false))}
  ]}).unwrap();
  let old=wire_registry.prepare(100,1,1,9,
   Value::Record(BTreeMap::from([(1,Value::I64(4))]))).unwrap();
  assert_eq!(actor.call_wire(old.clone(),wire_registry.clone(),Duration::from_secs(2)),
   Ok(Value::I64(4)));
  // A duplicate request in the same Actor must return the cached response,
  // not repeat the deposit, including across a hot migration boundary.
  assert_eq!(actor.call_wire(old.clone(),wire_registry.clone(),Duration::from_secs(2)),
   Ok(Value::I64(4)));
  actor.migrate_additive(handler(2)).unwrap();
  assert_eq!(actor.call_wire(old.clone(),wire_registry.clone(),Duration::from_secs(2)),
   Ok(Value::I64(4)));
  let conflicting=WireEnvelope{arguments:Value::Record(
   BTreeMap::from([(1,Value::I64(999))])),..old.clone()};
  assert_eq!(actor.call_wire(conflicting,wire_registry.clone(),Duration::from_secs(2)),
   Err(CallError::Guest(GuestError::ReplayConflict)));
  let fresh=WireEnvelope{request_id:10,..old};
  assert_eq!(actor.call_wire(fresh,wire_registry,Duration::from_secs(2)),
   Ok(Value::I64(8)));
 }
 #[test]
 fn message_boundary_migration(){
  let runtime=Runtime::new(2,8).unwrap();
  let actor=spawn(&runtime,32,program(1),
   Value::Record(BTreeMap::from([(1,Value::I64(0))]))).unwrap();
  assert_eq!(actor.call(Value::I64(7),Duration::from_secs(2)).unwrap(),Value::I64(7));
  actor.migrate_additive(program(2)).unwrap();
  assert_eq!(actor.call(Value::I64(3),Duration::from_secs(2)).unwrap(),Value::I64(10));
  let Value::Record(state)=decode(&actor.snapshot().unwrap()).unwrap() else{panic!();};
  assert_eq!(state.get(&2),Some(&Value::U64(100)));
 }
}
