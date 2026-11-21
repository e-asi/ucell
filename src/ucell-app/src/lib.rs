//! Integrated version-bound Actor handlers with atomic boundary migration.
//! Rust business handlers are used until the native guest ABI is finalized.
use std::panic::{catch_unwind,AssertUnwindSafe};
use std::any::Any;
use std::collections::{HashMap,VecDeque};
use sha2::{Digest,Sha256};
use std::sync::{mpsc,Arc,Mutex,MutexGuard};
use std::time::{Duration,Instant};
use ucell_code_lifetime::CodeImage;
use ucell_runtime::{ActorContext,ActorDecision,ActorId,ActorRef,Runtime,RuntimeError,SendError};
use ucell_runtime::{ActorPauseBatch,PauseBatchError};
use ucell_schema::{decode,encode,Error as SchemaError,Schema,Value};
use ucell_wire::{WireEnvelope,WireRegistry,Error as WireError};

fn lock<T>(m:&Mutex<T>)->MutexGuard<'_,T>{
 m.lock().unwrap_or_else(|e|e.into_inner())
}
#[derive(Debug,Clone,PartialEq,Eq)]
pub enum GuestError{Rejected,Panicked,Schema(SchemaError),Wire(WireError),Version,Migration,ReplayConflict,ReplayResultUnavailable,StateConflict,RevisionExhausted}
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
 execution_schema:u32,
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
 fn lookup(&self,id:u128,fingerprint:&[u8;32])
  ->Option<Result<(u32,Value),GuestError>>{
  self.entries.get(&id).map(|entry|{
   if &entry.fingerprint!=fingerprint{return Err(GuestError::ReplayConflict);}
   entry.response.clone().map(|value|(entry.execution_schema,value))
    .ok_or(GuestError::ReplayResultUnavailable)
  })
 }
 fn remember(&mut self,id:u128,fingerprint:[u8;32],result:&Value,
  encoded_size:usize,execution_schema:u32){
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
   fingerprint,execution_schema,
   response:cacheable.then(||result.clone()),size:cost,
  });
 }
}
/// Owned state snapshot and optimistic commit fence for async Actor work.
/// No Actor-local references, raw native pointers or mutable state borrows
/// cross an await boundary. The resume turn MUST commit using the same
/// Actor mailbox rather than writing the old snapshot unconditionally.
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct StateTicket{
 pub release_id:[u8;32],
 pub actor_type_id:u128,
 pub schema_version:u32,
 pub revision:u64,
 pub snapshot:Vec<u8>,
}
struct CellState{
 program:Arc<GuestProgram>,
 value:Value,
 revision:u64,
 replay:ReplayWindow,
 routing_epoch:Arc<()>,
}
#[derive(Default)]
struct MigrationActivity{reserved:bool,commits:usize}
pub struct ProgramCell{inner:Mutex<CellState>,activity:Mutex<MigrationActivity>}
impl ProgramCell{
 pub fn new(program:Arc<GuestProgram>,value:Value)->Result<Self,GuestError>{
  let value=program.schema.materialize(&value)?;
  Ok(Self{
   inner:Mutex::new(CellState{program,value,revision:1,replay:ReplayWindow::new(),routing_epoch:Arc::new(())}),
   activity:Mutex::new(MigrationActivity::default()),
  })
 }
 pub fn version(&self)->u64{lock(&self.inner).program.code.version}
 pub fn snapshot(&self)->Result<Vec<u8>,GuestError>{
  Ok(encode(&lock(&self.inner).value)?)
 }
 pub fn snapshot_ticket(&self)->Result<StateTicket,GuestError>{
  let cell=lock(&self.inner);
  Self::ticket(&cell)
 }
 fn ticket(cell:&CellState)->Result<StateTicket,GuestError>{
  Ok(StateTicket{
   release_id:cell.program.code.release_id,
   actor_type_id:cell.program.schema.type_id,
   schema_version:cell.program.schema.version,
   revision:cell.revision,
   snapshot:encode(&cell.value)?,
  })
 }
 /// Compare-and-swap against BOTH original code identity and state
 /// revision, on the same lock used for guest handler/migration turns.
 /// This is invoked from the Actor's mailbox Commit command.
 fn commit_ticket(&self,ticket:&StateTicket,new_value:&Value)->Result<u64,GuestError>{
  let mut cell=lock(&self.inner);
  if cell.revision!=ticket.revision||
   cell.program.code.release_id!=ticket.release_id||
   cell.program.schema.type_id!=ticket.actor_type_id||
   cell.program.schema.version!=ticket.schema_version{
   return Err(GuestError::StateConflict);
  }
  // Ensure ticket bytes describe the exact original snapshot, not just a
  // guessed revision. Corrupt or forged tickets cannot overwrite state.
  if encode(&cell.value)?!=ticket.snapshot{
   return Err(GuestError::StateConflict);
  }
  let revision=cell.revision.checked_add(1).ok_or(GuestError::RevisionExhausted)?;
  let candidate=cell.program.schema.materialize(new_value)?;
  cell.value=candidate;
  cell.revision=revision;
  Ok(revision)
 }
 /// Convenience wrapper used by tests only: drop the schema version.
 #[cfg(test)]
 fn dispatch(&self,actor:ActorId,inbound:&Inbound)->Result<Value,GuestError>{
  self.dispatch_with_version(actor,inbound).map(|(_,value)|value)
 }
 /// Capture the execution schema version inside the SAME state mutex
 /// as dispatch, so a concurrent migration cannot relabel a result.
 fn dispatch_with_version(
  &self,actor:ActorId,inbound:&Inbound
 )->Result<(u32,Value),GuestError>{
  if let Inbound::Commit(ticket,value,_lease)=inbound{
   return self.commit_ticket(ticket,value).map(|v|(0,Value::U64(v)));
  }
  let mut cell=lock(&self.inner);
  let execution_version=cell.program.schema.version;
  // A route selected by the Host must not be silently reinterpreted
  // after a competing migration installs a new Actor CodeImage.
  if let Inbound::ReleaseBoundRaw(expected,_)=inbound{
   if cell.program.code.release_id!=*expected{
    return Err(GuestError::Version);
   }
  }
  if let Inbound::RoutedRaw(epoch,_)=inbound{
   if !Arc::ptr_eq(epoch,&cell.routing_epoch){return Err(GuestError::Version);}
  }
  // Snapshot version and adapt the incoming message *under the very same*
  // exclusive cell lock that guards migrations and native handler execution.
  // A send racing with an upgrade is interpreted by the actual execution
  // version, never by the version observed by the sender.
  let fingerprint=match inbound{
   Inbound::Raw(_)|Inbound::Commit(..)|Inbound::ReleaseBoundRaw(..)|Inbound::RoutedRaw(..)=>None,
   Inbound::Snapshot(..)=>unreachable!("Actor worker intercepts snapshot"),
   Inbound::Wire(wire,_) if wire.request_id==0=>None,
   Inbound::Wire(wire,_)=>{
    // Hash the complete canonical request (including Actor type, handler ID
    // and argument bytes), so reusing a request ID for a DIFFERENT request
    // fails instead of replaying an unrelated cached response.
    let bytes=ucell_wire::encode(wire).map_err(GuestError::Wire)?;
    let fingerprint:[u8;32]=Sha256::digest(&bytes).into();
    if let Some(cached)=cell.replay.lookup(wire.request_id,&fingerprint){
     // Replayed results keep the execution version at the ORIGINAL
     // commit. A current V2 Actor can replay a V1 cached result without
     // spuriously adapting that already-V1 result as if it were V2.
     return cached;
    }
    Some((wire.request_id,fingerprint))
   }
  };
  let message=match inbound{
   Inbound::Raw(value)|Inbound::ReleaseBoundRaw(_,value)|Inbound::RoutedRaw(_,value)=>value.clone(),
   Inbound::Commit(..)=>unreachable!("handled under the Actor lock"),
   Inbound::Snapshot(..)=>unreachable!("Actor worker intercepts snapshot"),
   Inbound::Wire(wire,registry)=>registry.adapt_to_guest(
    wire,cell.program.schema.version,cell.program.schema.type_id
   ).map_err(GuestError::Wire)?,
  };
  // Replay of an already committed request must still be available
  // even if no additional state revisions can be allocated.
  let next_revision=cell.revision.checked_add(1).ok_or(GuestError::RevisionExhausted)?;
  // Strong CodeImage pin covers the entire native handler or closure call.
  let program=Arc::clone(&cell.program);
  let _code_guard=Arc::clone(&program.code);
  let mut shadow=cell.value.clone();
  // A Rust panic can carry an arbitrary user-defined Drop payload.
  // Dropping it under the ProgramCell mutex can reenter snapshot(),
  // migrate(), loader callbacks or CodeImage retirement and deadlock.
  // Retain this exact GuestProgram/CodeImage while destroying the
  // payload, but release the Actor state mutex first.
  let response=match catch_unwind(AssertUnwindSafe(||
   (program.handler)(actor,&mut shadow,&message)
  )){
   Ok(result)=>result?,
   Err(payload)=>{
    drop(cell);
    drop(payload);
    return Err(GuestError::Panicked);
   }
  };
  let committed=program.schema.materialize(&shadow)?;
  // A response too large for the bounded cache receives a tombstone. This
  // protects from a repeated side effect, but a duplicate cannot receive
  // its original large reply and gets ReplayResultUnavailable instead.
  let encoded_response=if fingerprint.is_some(){
   Some(encode(&response)?.len())
  }else{None};
  cell.value=committed;
  cell.revision=next_revision;
  if let (Some((id,digest)),Some(size))=(fingerprint,encoded_response){
   cell.replay.remember(id,digest,&response,size,execution_version);
  }
  Ok((execution_version,response))
 }
 /// Migration acquires the SAME exclusive boundary as message execution.
 /// Never migrate a suspended continuation; there are none in this backend.
 pub fn migrate<F>(&self,target:Arc<GuestProgram>,adapter:F)->Result<(),GuestError>
 where F:FnOnce(&Value)->Result<Value,GuestError>{
  let mut cell=lock(&self.inner);
  if cell.program.code.version==target.code.version{return Ok(());}
  let revision=cell.revision.checked_add(1).ok_or(GuestError::RevisionExhausted)?;
  if cell.program.schema.type_id!=target.schema.type_id||
   target.schema.version<cell.program.schema.version{
   return Err(GuestError::Version);
  }
  let snapshot=decode(&encode(&cell.value)?)?;
  // The adapter may panic with an arbitrary native-owned payload.
  // Release the migration lock before invoking its Drop glue.
  let candidate=match catch_unwind(AssertUnwindSafe(||adapter(&snapshot))){
   Ok(result)=>result?,
   Err(payload)=>{
    drop(cell);
    drop(payload);
    return Err(GuestError::Panicked);
   }
  };
  let candidate=target.schema.materialize(&candidate)?;
  // Both the state and handler/code snapshot become visible together.
  let old=std::mem::replace(&mut cell.program,target);
  cell.routing_epoch=Arc::new(());
  cell.value=candidate;
  cell.revision=revision;
  drop(cell);
  // The old native CodeImage's final destructor may call into the loader.
  // Never run that drop glue while holding the Actor state/migration lock.
  drop(old);
  Ok(())
 }
 pub fn migrate_additive(&self,target:Arc<GuestProgram>)->Result<(),GuestError>{
  let mut cell=lock(&self.inner);
  if cell.program.code.version==target.code.version{return Ok(());}
  let revision=cell.revision.checked_add(1).ok_or(GuestError::RevisionExhausted)?;
  if target.schema.type_id!=cell.program.schema.type_id||
   target.schema.version<cell.program.schema.version{
   return Err(GuestError::Version);
  }
  let next=cell.program.schema.adapt(&target.schema,&cell.value)?;
  target.schema.validate(&next)?;
  let old=std::mem::replace(&mut cell.program,target);
  cell.routing_epoch=Arc::new(());
  cell.value=next;cell.revision=revision;
  drop(cell);
  drop(old);
  Ok(())
 }
}
enum Inbound{
 Raw(Value),
 /// Only execute if the Actor still uses the release selected by
 /// the Host's signed routing directory when the mailbox turn runs.
 ReleaseBoundRaw([u8;32],Value),
 RoutedRaw(Arc<()>,Value),
 Wire(WireEnvelope,Arc<WireRegistry>),
 Commit(StateTicket,Value,Option<Arc<AsyncCommitLease>>),
 /// A queued state snapshot is ordered with regular Actor messages.
 /// Only the Actor worker receives this command, outside guest dispatch.
 Snapshot(Option<Arc<()>>,mpsc::SyncSender<Result<GuestActorSnapshot,GuestError>>),
}
/// Result of a dispatch that also yields the schema version it ran under.
type VersionedReply=Result<(u32,Value),GuestError>;
/// Reply delivered only after the state turn committed, carrying the
/// execution schema version so a concurrent migration cannot relabel it.
type VersionedCallback=Box<dyn FnOnce(VersionedReply)+Send+'static>;
enum ReplySink{
 Channel(mpsc::SyncSender<Result<Value,GuestError>>),
 Callback(Box<dyn FnOnce(Result<Value,GuestError>)+Send+'static>),
 VersionedCallback(VersionedCallback),
}
impl ReplySink{
 fn deliver(self,result:Result<Value,GuestError>){
  match self{
   Self::Channel(sender)=>{let _=sender.send(result);},
   Self::Callback(callback)=>{
    // A user-provided mapper must not unwind through the internal
    // state-adapter Actor and corrupt the Actor's scheduling contract.
    let _=catch_unwind(AssertUnwindSafe(||callback(result)));
   }
   Self::VersionedCallback(_)=>{
    unreachable!("versioned callback requires schema-aware dispatch")
   }
  }
 }
}
struct Envelope{
 message:Inbound,
 reply:Option<ReplySink>,
}
fn raw_error(error:SendError<Envelope>)->SendError<Value>{
 let message=match error{
  SendError::Full(env)=>return SendError::Full(match env.message{
   Inbound::Raw(value)=>value,_=>unreachable!("raw sender envelope")
  }),
  SendError::Closed(env)=>return SendError::Closed(match env.message{
   Inbound::Raw(value)=>value,_=>unreachable!("raw sender envelope")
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
/// One-shot result of a mailbox-serialized state CAS. Submitting a commit
/// never blocks an Actor worker; poll completion from a separate event
/// source or resume the awaiting task when the receipt becomes ready.
/// Host-only, nonblocking one-shot reply to an Actor mailbox
/// snapshot turn. The state and release identity are sampled in the
/// SAME mailbox order as ordinary messages and CAS commits.
/// Nonblocking confirmation of a release-bound synchronous
/// message. A migration between routing and execution returns
/// GuestError::Version instead of running the wrong Handler.
pub struct BoundCallReceipt{
 receiver:mpsc::Receiver<Result<Value,GuestError>>,
}
impl BoundCallReceipt{
 pub fn try_result(&self)->Result<Option<Value>,CallError>{
  match self.receiver.try_recv(){
   Ok(value)=>value.map(Some).map_err(CallError::Guest),
   Err(mpsc::TryRecvError::Empty)=>Ok(None),
   Err(mpsc::TryRecvError::Disconnected)=>Err(CallError::Closed),
  }
 }
 pub fn wait(self,timeout:Duration)->Result<Value,CallError>{
  match self.receiver.recv_timeout(timeout){
   Ok(value)=>value.map_err(CallError::Guest),
   Err(mpsc::RecvTimeoutError::Timeout)=>Err(CallError::Timeout),
   Err(mpsc::RecvTimeoutError::Disconnected)=>Err(CallError::Closed),
  }
 }
}
pub struct SnapshotReceipt{
 receiver:mpsc::Receiver<Result<GuestActorSnapshot,GuestError>>,
}
impl SnapshotReceipt{
 pub fn try_result(&self)->Result<Option<StateTicket>,CallError>{
  self.try_pinned_result().map(|snapshot|snapshot.map(|s|s.ticket))
 }
 pub fn try_pinned_result(&self)->Result<Option<GuestActorSnapshot>,CallError>{
  match self.receiver.try_recv(){
   Ok(result)=>result.map(Some).map_err(CallError::Guest),
   Err(mpsc::TryRecvError::Empty)=>Ok(None),
   Err(mpsc::TryRecvError::Disconnected)=>Err(CallError::Closed),
  }
 }
 /// Blocking convenience for external Host threads only.
 pub fn wait(self,timeout:Duration)->Result<StateTicket,CallError>{
  match self.receiver.recv_timeout(timeout){
   Ok(result)=>result.map(|snapshot|snapshot.ticket).map_err(CallError::Guest),
   Err(mpsc::RecvTimeoutError::Timeout)=>Err(CallError::Timeout),
   Err(mpsc::RecvTimeoutError::Disconnected)=>Err(CallError::Closed),
  }
 }
}
pub struct CommitReceipt{
 receiver:mpsc::Receiver<Result<Value,GuestError>>,
}
impl CommitReceipt{
 fn decode(outcome:Result<Value,GuestError>)->Result<u64,CallError>{
  match outcome{
   Ok(Value::U64(revision))=>Ok(revision),
   Ok(_)=>Err(CallError::Guest(GuestError::Rejected)),
   Err(error)=>Err(CallError::Guest(error)),
  }
 }
 pub fn try_result(&self)->Result<Option<u64>,CallError>{
  match self.receiver.try_recv(){
   Ok(outcome)=>Self::decode(outcome).map(Some),
   Err(mpsc::TryRecvError::Empty)=>Ok(None),
   Err(mpsc::TryRecvError::Disconnected)=>Err(CallError::Closed),
  }
 }
 /// Do not call this blocking method from an Actor scheduler worker.
 /// Timeout is ambiguous: the Commit may already be queued or committed.
 pub fn wait(self,timeout:Duration)->Result<u64,CallError>{
  match self.receiver.recv_timeout(timeout){
   Ok(outcome)=>Self::decode(outcome),
   Err(mpsc::RecvTimeoutError::Timeout)=>Err(CallError::Timeout),
   Err(mpsc::RecvTimeoutError::Disconnected)=>Err(CallError::Closed),
  }
 }
}
impl VersionedActorRef{
 pub fn id(&self)->ActorId{self.address.id()}
 pub fn pause_requested(&self)->bool{self.address.status().pause_requested}
 /// Read mailbox termination state without waiting on an Actor turn
 /// or taking the state migration lock. Host Effect workers use this
 /// before starting a queued external request on behalf of the Actor.
 pub fn is_closed(&self)->bool{self.address.status().closed}
 /// Detachable Actor-exit notification, invoked after mailbox drain.
 /// The type-erased subscription can be owned by a child continuation
 /// and dropped when that child terminates; it does not leak watchers
 /// on a long-lived parent Actor.
 pub fn watch_exit_callback<F>(&self,callback:F)
  ->Result<Box<dyn Any+Send>,ucell_runtime::MonitorError>
 where F:FnOnce(ucell_runtime::ActorExit)+Send+'static{
  self.address.watch_exit_callback(callback)
   .map(|watch|Box::new(watch) as Box<dyn Any+Send>)
 }
 pub fn version(&self)->u64{self.cell.version()}
 pub fn snapshot(&self)->Result<Vec<u8>,GuestError>{self.cell.snapshot()}
 pub fn snapshot_ticket(&self)->Result<StateTicket,GuestError>{
  self.cell.snapshot_ticket()
 }
 /// Enqueue a release-bound synchronous call. The release check and
 /// native execution occur together under ProgramCell's migration
 /// mutex when this exact mailbox turn is reached.
 pub fn submit_release_bound(
  &self,expected:[u8;32],message:Value
 )->Result<BoundCallReceipt,CallError>{
  self.submit_call(Inbound::ReleaseBoundRaw(expected,message))
 }
 fn routing_epoch(&self,expected:[u8;32])->Result<Arc<()>,CallError>{
  let cell=lock(&self.cell.inner);
  if cell.program.code.release_id!=expected{return Err(CallError::Guest(GuestError::Version));}
  Ok(Arc::clone(&cell.routing_epoch))
 }
 pub fn submit_routed_call(&self,expected:[u8;32],message:Value)->Result<BoundCallReceipt,CallError>{
  self.submit_call(Inbound::RoutedRaw(self.routing_epoch(expected)?,message))
 }
 fn submit_call(&self,message:Inbound)->Result<BoundCallReceipt,CallError>{
  let (tx,rx)=mpsc::sync_channel(1);
  self.address.try_send(Envelope{
   message,
   reply:Some(ReplySink::Channel(tx)),
  }).map_err(Self::admission_error)?;
  Ok(BoundCallReceipt{receiver:rx})
 }
 /// Enqueue a state snapshot as an Actor mailbox turn, preserving
 /// ordering relative to both synchronous messages and CAS commits.
 /// This is required to route async methods without sampling state
 /// ahead of an earlier enqueued message. No guest code executes.
 pub fn submit_snapshot(&self)->Result<SnapshotReceipt,CallError>{
  self.enqueue_snapshot(None)
 }
 pub fn submit_routed_snapshot(&self,expected:[u8;32])->Result<SnapshotReceipt,CallError>{
  self.enqueue_snapshot(Some(self.routing_epoch(expected)?))
 }
 /// Refresh a previously admitted route whose stateful Handler has yet
 /// to start. The mailbox rechecks the compatibility epoch.
 pub fn refresh_routed_snapshot(&self,previous:&GuestActorSnapshot)->Result<SnapshotReceipt,CallError>{
  let cell=lock(&self.cell.inner);
  if !Arc::ptr_eq(&cell.routing_epoch,&previous.routing_epoch){
   return Err(CallError::Guest(GuestError::Version));
  }
  let epoch=Arc::clone(&cell.routing_epoch);
  drop(cell);
  self.enqueue_snapshot(Some(epoch))
 }
 fn enqueue_snapshot(&self,epoch:Option<Arc<()>>)->Result<SnapshotReceipt,CallError>{
  let (tx,rx)=mpsc::sync_channel(1);
  self.address.try_send(Envelope{
   message:Inbound::Snapshot(epoch,tx),reply:None
  }).map_err(Self::admission_error)?;
  Ok(SnapshotReceipt{receiver:rx})
 }
 /// Applies an async result only if no message handler or hot migration
 /// changed state since the ticket. The commit turn participates in the
 /// Actor mailbox order. Blocking call: external threads only.
 pub fn submit_ticket(
  &self,ticket:StateTicket,candidate:Value
 )->Result<CommitReceipt,CallError>{
  self.submit_ticket_with_lease(ticket,candidate,None)
 }
 pub fn submit_ticket_with_lease(&self,ticket:StateTicket,candidate:Value,
  lease:Option<Arc<AsyncCommitLease>>,
 )->Result<CommitReceipt,CallError>{
  let (tx,rx)=mpsc::sync_channel(1);
  self.address.try_send(Envelope{
   message:Inbound::Commit(ticket,candidate,lease),reply:Some(ReplySink::Channel(tx))
  }).map_err(Self::admission_error)?;
  Ok(CommitReceipt{receiver:rx})
 }
 pub fn commit_ticket(
  &self,ticket:StateTicket,candidate:Value,timeout:Duration
 )->Result<u64,CallError>{
  self.submit_ticket(ticket,candidate)?.wait(timeout)
 }
 pub fn send(&self,message:Value)->Result<(),SendError<Value>>{
  self.address.try_send(Envelope{message:Inbound::Raw(message),reply:None})
   .map_err(raw_error)
 }
 /// Send a versioned envelope without blocking the caller. If the
 /// Actor mailbox is full/closed, return the ORIGINAL envelope to the
 /// network ingress so it can retry without dropping or re-decoding bytes.
 pub fn try_send_wire(
  &self,message:WireEnvelope,registry:Arc<WireRegistry>
 )->Result<(),SendError<WireEnvelope>>{
  self.address.try_send(Envelope{
   message:Inbound::Wire(message,registry),reply:None
  }).map_err(|error|match error{
   SendError::Full(env)=>{
    let Inbound::Wire(message,_)=env.message else{unreachable!()};
    SendError::Full(message)
   }
   SendError::Closed(env)=>{
    let Inbound::Wire(message,_)=env.message else{unreachable!()};
    SendError::Closed(message)
   }
   SendError::RuntimeStopped(env)=>{
    let Inbound::Wire(message,_)=env.message else{unreachable!()};
    SendError::RuntimeStopped(message)
   }
  })
 }
 /// Nonblocking versioned Actor invocation with an owned one-shot
 /// completion mapper. Unlike call_wire, this never blocks a caller's
 /// Actor scheduler worker. The callback runs AFTER the Actor's
 /// execution turn dispatch has released the state migration mutex.
 ///
 /// On mailbox Full/Closed, the original envelope is returned intact.
 pub fn try_send_wire_with_callback<F>(
  &self,message:WireEnvelope,registry:Arc<WireRegistry>,callback:F
 )->Result<(),SendError<WireEnvelope>>
 where F:FnOnce(Result<Value,GuestError>)+Send+'static{
  self.address.try_send(Envelope{
   message:Inbound::Wire(message,registry),
   reply:Some(ReplySink::Callback(Box::new(callback)))
  }).map_err(|error|match error{
   SendError::Full(envelope)=>{
    let Inbound::Wire(wire,_)=envelope.message else{unreachable!()};
    SendError::Full(wire)
   }
   SendError::Closed(envelope)=>{
    let Inbound::Wire(wire,_)=envelope.message else{unreachable!()};
    SendError::Closed(wire)
   }
   SendError::RuntimeStopped(envelope)=>{
    let Inbound::Wire(wire,_)=envelope.message else{unreachable!()};
    SendError::RuntimeStopped(wire)
   }
  })
 }
 /// The completion receives the ACTUAL execution schema version,
 /// captured under the same mutex as the handler and state mutation.
 /// This is required when adapting newer Actor results for old clients:
 /// never silently label a V2 result as a V1 response.
 pub fn try_send_wire_with_versioned_callback<F>(
  &self,message:WireEnvelope,registry:Arc<WireRegistry>,callback:F
 )->Result<(),SendError<WireEnvelope>>
 where F:FnOnce(Result<(u32,Value),GuestError>)+Send+'static{
  self.address.try_send(Envelope{
   message:Inbound::Wire(message,registry),
   reply:Some(ReplySink::VersionedCallback(Box::new(callback)))
  }).map_err(|error|match error{
   SendError::Full(env)=>{
    let Inbound::Wire(wire,_)=env.message else{unreachable!()};
    SendError::Full(wire)
   }
   SendError::Closed(env)=>{
    let Inbound::Wire(wire,_)=env.message else{unreachable!()};
    SendError::Closed(wire)
   }
   SendError::RuntimeStopped(env)=>{
    let Inbound::Wire(wire,_)=env.message else{unreachable!()};
    SendError::RuntimeStopped(wire)
   }
  })
 }
 /// Versioned messages are adapted only when their Actor's turn begins,
 /// under the same mutex as state migration.
 pub fn send_wire(
  &self,message:WireEnvelope,registry:Arc<WireRegistry>
 )->Result<(),CallError>{
  self.try_send_wire(message,registry).map_err(|error|match error{
   SendError::Full(_)=>CallError::Full,
   SendError::Closed(_)=>CallError::Closed,
   SendError::RuntimeStopped(_)=>CallError::Stopped,
  })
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
   message:Inbound::Wire(message,registry),reply:Some(ReplySink::Channel(tx))
  }).map_err(Self::admission_error)?;
  rx.recv_timeout(timeout).map_err(|_|CallError::Timeout)?
   .map_err(CallError::Guest)
 }
 /// Synchronous caller, intended for external threads / blocking pools only.
 /// Do not block an Actor worker waiting for another Actor response.
 pub fn call(&self,message:Value,timeout:Duration)->Result<Value,CallError>{
  let (tx,rx)=mpsc::sync_channel(1);
  self.address.try_send(Envelope{message:Inbound::Raw(message),reply:Some(ReplySink::Channel(tx))})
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
 /// Register an active post-await commit before starting native work.
 /// A group waiting to migrate leaves existing commit mailboxes open.
 pub fn try_begin_async_commit(&self,ticket:&StateTicket)->Result<Option<AsyncCommitLease>,GuestError>{
  let mut activity=lock(&self.cell.activity);
  if activity.reserved{return Ok(None);}
  let cell=lock(&self.cell.inner);
  if cell.program.code.release_id!=ticket.release_id{return Err(GuestError::StateConflict);}
  activity.commits=activity.commits.checked_add(1).ok_or(GuestError::RevisionExhausted)?;
  Ok(Some(AsyncCommitLease(Arc::clone(&self.cell))))
 }
}
pub struct AsyncCommitLease(Arc<ProgramCell>);
impl Drop for AsyncCommitLease{
 fn drop(&mut self){lock(&self.0.activity).commits-=1;}
}
pub struct GuestActorSnapshot{
 pub ticket:StateTicket,
 pub program:Arc<GuestProgram>,
 routing_epoch:Arc<()>,
}
impl GuestActorSnapshot{
 fn capture(cell:&CellState)->Result<Self,GuestError>{
  Ok(Self{
   ticket:ProgramCell::ticket(cell)?,program:Arc::clone(&cell.program),
   routing_epoch:Arc::clone(&cell.routing_epoch),
  })
 }
}
#[derive(Debug,Clone,PartialEq,Eq)]
pub enum GuestBatchError{Empty,Busy,TimedOut,Pause(PauseBatchError),Guest(GuestError)}
impl From<GuestError> for GuestBatchError{
 fn from(error:GuestError)->Self{Self::Guest(error)}
}
/// Reserves async commit admission, then pauses the existing mailboxes at
/// their next boundary. Dropping a batch reopens those same mailboxes.
pub struct GuestActorBatch<'a>{
 actors:Vec<&'a VersionedActorRef>,
 reserved:usize,
 pauses:Option<ActorPauseBatch<Envelope>>,
}
impl<'a> GuestActorBatch<'a>{
 pub fn acquire(actors:&[&'a VersionedActorRef],deadline:Instant)->Result<Self,GuestBatchError>{
  if actors.is_empty(){return Err(GuestBatchError::Empty);}
  let mut batch=Self{actors:actors.to_vec(),reserved:0,pauses:None};
  for actor in &batch.actors{
   let mut activity=lock(&actor.cell.activity);
   if activity.reserved{return Err(GuestBatchError::Busy);}
   activity.reserved=true;
   batch.reserved+=1;
  }
  while batch.actors.iter().any(|actor|lock(&actor.cell.activity).commits!=0){
   if Instant::now()>=deadline{return Err(GuestBatchError::TimedOut);}
   std::thread::sleep(Duration::from_millis(1));
  }
  let addresses=batch.actors.iter().map(|actor|&actor.address).collect::<Vec<_>>();
  batch.pauses=Some(ActorPauseBatch::acquire_at_boundaries(&addresses).map_err(GuestBatchError::Pause)?);
  while !batch.quiescent(){
   if Instant::now()>=deadline{return Err(GuestBatchError::TimedOut);}
   if batch.actors.iter().any(|actor|actor.is_closed()){return Err(GuestBatchError::Busy);}
   std::thread::sleep(Duration::from_millis(1));
  }
  Ok(batch)
 }
 fn quiescent(&self)->bool{self.pauses.as_ref().is_some_and(ActorPauseBatch::all_quiescent)}
 pub fn snapshots(&self)->Result<Vec<GuestActorSnapshot>,GuestBatchError>{
  if !self.quiescent(){return Err(GuestBatchError::Busy);}
  self.actors.iter().map(|actor|GuestActorSnapshot::capture(&lock(&actor.cell.inner)).map_err(Into::into)).collect()
 }
 /// Caller verifies that the target preserves admitted Handler contracts.
 /// Lock the entire group in a stable order, validate every CAS before
 /// swapping any binding, and keep the mailbox and replay window intact.
 pub fn commit_compatible(&self,target:&Arc<GuestProgram>,snapshots:&[GuestActorSnapshot],
  candidates:Vec<Value>,deadline:Instant,
 )->Result<(),GuestBatchError>{
  if self.actors.len()!=snapshots.len()||snapshots.len()!=candidates.len(){return Err(GuestError::StateConflict.into());}
  for candidate in &candidates{target.schema.validate(candidate).map_err(GuestError::Schema)?;}
  let mut order=(0..self.actors.len()).collect::<Vec<_>>();
  order.sort_by_key(|index|Arc::as_ptr(&self.actors[*index].cell));
  let mut cells=order.into_iter().map(|index|(index,lock(&self.actors[index].cell.inner)))
   .collect::<Vec<_>>();
  for (index,cell) in &cells{
   let old=&snapshots[*index];
   if !Arc::ptr_eq(&old.program,&cell.program)||old.ticket.revision!=cell.revision
      ||encode(&cell.value).map_err(GuestError::Schema)?!=old.ticket.snapshot{
    return Err(GuestError::StateConflict.into());
   }
   if target.schema.type_id!=cell.program.schema.type_id||target.schema.version<=cell.program.schema.version
      ||target.code.version<=cell.program.code.version{
    return Err(GuestError::Version.into());
   }
   cell.revision.checked_add(1).ok_or(GuestError::RevisionExhausted)?;
  }
  if !self.quiescent(){return Err(GuestBatchError::Busy);}
  if Instant::now()>=deadline{return Err(GuestBatchError::TimedOut);}
  let mut candidates=candidates.into_iter().map(Some).collect::<Vec<_>>();
  for (index,cell) in &mut cells{
   // snapshots retains the old GuestProgram until after the locks release.
   cell.program=Arc::clone(target);
   cell.value=candidates[*index].take().expect("one candidate per Actor");
   cell.revision+=1;
  }
  Ok(())
 }
 pub fn resume(mut self)->Result<usize,GuestBatchError>{
  let result=self.pauses.take().expect("acquired batch").cancel().map_err(GuestBatchError::Pause);
  self.release_reservations();
  result
 }
 fn release_reservations(&mut self){
  for actor in &self.actors[..self.reserved]{lock(&actor.cell.activity).reserved=false;}
  self.reserved=0;
 }
}
impl Drop for GuestActorBatch<'_>{
 fn drop(&mut self){
  if let Some(pauses)=self.pauses.take(){let _=pauses.cancel();}
  self.release_reservations();
 }
}
pub fn spawn(
 runtime:&Runtime,capacity:usize,program:Arc<GuestProgram>,initial:Value,
)->Result<VersionedActorRef,SpawnError>{
 let cell=Arc::new(ProgramCell::new(program,initial).map_err(SpawnError::Guest)?);
 let handler_cell=Arc::clone(&cell);
 let address=runtime.spawn(capacity,move |envelope:Envelope,_context:&ActorContext|{
  let Envelope{message,reply}=envelope;
  let message=match message{
   Inbound::Snapshot(epoch,sender)=>{
    // Snapshot command is mailbox-ordered but never mutates state.
    // Both state bytes and CodeImage identity are captured together.
    let result={
     let cell=lock(&handler_cell.inner);
     if epoch.as_ref().is_some_and(|epoch|!Arc::ptr_eq(epoch,&cell.routing_epoch)){
      Err(GuestError::Version)
     }else{GuestActorSnapshot::capture(&cell)}
    };
    let _=sender.send(result);
    return ActorDecision::Continue;
   }
   other=>other
  };
  let outcome=handler_cell.dispatch_with_version(_context.id,&message);
  if let Some(reply)=reply{
   match reply{
    ReplySink::VersionedCallback(callback)=>{
     // Execute the response callback outside the state lock, carrying
     // the actual committed program version captured INSIDE it.
     let _=catch_unwind(AssertUnwindSafe(||callback(outcome)));
    }
    other=>other.deliver(outcome.map(|(_,value)|value)),
   }
  }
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
 fn repeated_wire_after_v1_to_v2_migration_reuses_original_result_and_state(){
  fn versioned(version:u32)->Arc<GuestProgram>{
   let mut fields=vec![Field{
    id:1,name:"counter".into(),kind:Kind::I64,default:None
   }];
   if version==2{
    fields.push(Field{
     id:2,name:"new".into(),kind:Kind::Bool,
     default:Some(Value::Bool(true))
    });
   }
   Arc::new(GuestProgram::new(
    Arc::new(CodeImage::new(
     version as u64,[version as u8;32],version,()
    )),
    Schema{type_id:100,version,fields},
    |_actor,state,message|{
     let Value::Record(args)=message else{return Err(GuestError::Rejected)};
     let Some(Value::I64(delta))=args.get(&1) else{
      return Err(GuestError::Rejected);
     };
     let Value::Record(fields)=state else{return Err(GuestError::Rejected)};
     let Some(Value::I64(counter))=fields.get_mut(&1) else{
      return Err(GuestError::Rejected);
     };
     *counter=counter.checked_add(*delta).ok_or(GuestError::Rejected)?;
     Ok(Value::I64(*counter))
    }
   ).unwrap())
  }
  let runtime=Runtime::new(2,8).unwrap();
  let actor=spawn(&runtime,8,versioned(1),
   Value::Record(BTreeMap::from([(1,Value::I64(0))]))
  ).unwrap();
  let registry=Arc::new(WireRegistry::new());
  registry.register(100,17,Schema{
   type_id:100,version:1,
   fields:vec![Field{
    id:1,name:"delta".into(),kind:Kind::I64,default:None
   }]
  }).unwrap();
  registry.register(100,17,Schema{
   type_id:100,version:2,
   fields:vec![
    Field{id:1,name:"delta".into(),kind:Kind::I64,default:None},
    Field{id:2,name:"flag".into(),kind:Kind::Bool,
     default:Some(Value::Bool(false))}
   ]
  }).unwrap();
  let request=WireEnvelope{
   actor_type_id:100,schema_version:1,handler_id:17,
   request_id:0x1234_0000_0000_0001,
   arguments:Value::Record(BTreeMap::from([(1,Value::I64(5))]))
  };
  let inbound=Inbound::Wire(request,registry);
  let first=actor.cell.dispatch_with_version(actor.address.id(),&inbound).unwrap();
  assert_eq!(first,(1,Value::I64(5)));
  actor.migrate_additive(versioned(2)).unwrap();
  let replay=actor.cell.dispatch_with_version(actor.address.id(),&inbound).unwrap();
  assert_eq!(replay,first);
  let state=decode(&actor.snapshot().unwrap()).unwrap();
  assert_eq!(state,Value::Record(BTreeMap::from([
   (1,Value::I64(5)),(2,Value::Bool(true))
  ])));
 }
 #[test]
 fn cached_replay_preserves_original_schema_identity_across_migration(){
  let mut replay=ReplayWindow::new();
  let digest=[7u8;32];
  replay.remember(12345,digest,&Value::I64(31),9,1);
  assert_eq!(replay.lookup(12345,&digest),
   Some(Ok((1,Value::I64(31)))));
  assert_eq!(replay.lookup(12345,&[8u8;32]),
   Some(Err(GuestError::ReplayConflict)));
 }
 #[test]
 fn actual_schema_version_is_captured_at_handler_dispatch(){
  let runtime=Runtime::new(2,8).unwrap();
  let actor=spawn(&runtime,8,program(1),
   Value::Record(BTreeMap::from([(1,Value::I64(0))]))).unwrap();
  let result=actor.cell.dispatch_with_version(
   actor.address.id(),&Inbound::Raw(Value::I64(2))
  ).unwrap();
  assert_eq!(result,(1,Value::I64(2)));
  actor.migrate_additive(program(2)).unwrap();
  let next=actor.cell.dispatch_with_version(
   actor.address.id(),&Inbound::Raw(Value::I64(3))
  ).unwrap();
  assert_eq!(next,(2,Value::I64(5)));
 }
 #[test]
 fn versioned_wire_callback_gets_guest_result_without_blocking_caller(){
  use std::sync::mpsc;
  let runtime=Runtime::new(2,8).unwrap();
  let program=Arc::new(GuestProgram::new(
   Arc::new(CodeImage::new(1,[1u8;32],1,())),schema(1),
   |_id,state,args|{
    let Value::Record(args)=args else{return Err(GuestError::Rejected)};
    if args.get(&0)!=Some(&Value::U64(1)){
     return Err(GuestError::Rejected);
    }
    let Some(Value::I64(delta))=args.get(&1) else{
     return Err(GuestError::Rejected);
    };
    let Value::Record(record)=state else{return Err(GuestError::Rejected)};
    let Some(Value::I64(counter))=record.get_mut(&1) else{
     return Err(GuestError::Rejected);
    };
    *counter=counter.checked_add(*delta).ok_or(GuestError::Rejected)?;
    Ok(Value::I64(*counter))
   }
  ).unwrap());
  let actor=spawn(&runtime,8,program,
   Value::Record(BTreeMap::from([(1,Value::I64(0))]))).unwrap();
  let registry=Arc::new(WireRegistry::new());
  registry.register(100,1,Schema{
   type_id:100,version:1,
   fields:vec![Field{id:1,name:"delta".into(),kind:Kind::I64,default:None}]
  }).unwrap();
  let (tx,rx)=mpsc::sync_channel(1);
  let wire=WireEnvelope{
   actor_type_id:100,schema_version:1,handler_id:1,request_id:1,
   arguments:Value::Record(BTreeMap::from([(1,Value::I64(7))]))
  };
  actor.try_send_wire_with_callback(wire,registry,move|result|{
   tx.send(result).unwrap();
  }).unwrap();
  assert_eq!(rx.recv_timeout(Duration::from_secs(2)).unwrap(),Ok(Value::I64(7)));
 }
 #[test]
 fn wire_admission_returns_original_message_after_runtime_shutdown(){
  let mut runtime=Runtime::new(1,8).unwrap();
  let actor=spawn(&runtime,8,program(1),
   Value::Record(BTreeMap::from([(1,Value::I64(0))]))).unwrap();
  let registry=Arc::new(WireRegistry::new());
  let wire=WireEnvelope{actor_type_id:100,schema_version:1,
   handler_id:1,request_id:7,
   arguments:Value::Record(BTreeMap::from([(1,Value::I64(123))]))};
  runtime.shutdown();
  assert_eq!(actor.try_send_wire(wire.clone(),registry),
   Err(SendError::RuntimeStopped(wire)));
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
 fn release_bound_sync_call_is_mailbox_ordered_and_never_crosses_upgrade(){
  let runtime=Runtime::new(1,8).unwrap();
  let actor=spawn(&runtime,32,program(1),
   Value::Record(BTreeMap::from([(1,Value::I64(0))]))).unwrap();
  let release=actor.snapshot_ticket().unwrap().release_id;
  let call=actor.submit_release_bound(release,Value::I64(3)).unwrap();
  assert_eq!(call.wait(Duration::from_secs(2)),Ok(Value::I64(3)));
  actor.migrate_additive(program(2)).unwrap();
  let old_call=actor.submit_release_bound(release,Value::I64(99)).unwrap();
  assert_eq!(old_call.wait(Duration::from_secs(2)),
   Err(CallError::Guest(GuestError::Version)));
  assert_eq!(actor.call(Value::I64(1),Duration::from_secs(2)),Ok(Value::I64(4)));
 }
 #[test]
 fn parent_closed_check_reflects_actor_mailbox_termination_immediately(){
  let runtime=Runtime::new(1,8).unwrap();
  let actor=spawn(&runtime,8,program(1),
   Value::Record(BTreeMap::from([(1,Value::I64(0))]))).unwrap();
  assert!(!actor.is_closed());
  assert!(actor.address.close());
  assert!(actor.is_closed());
  assert!(actor.submit_snapshot().is_err());
 }
 #[test]
 fn mailbox_snapshot_command_follows_prior_messages_and_precedes_later_messages(){
  let runtime=Runtime::new(1,8).unwrap();
  let actor=spawn(&runtime,32,program(1),
   Value::Record(BTreeMap::from([(1,Value::I64(0))]))).unwrap();
  actor.send(Value::I64(2)).unwrap();
  let ticket=actor.submit_snapshot().unwrap();
  actor.send(Value::I64(3)).unwrap();
  let snapshot=ticket.wait(Duration::from_secs(2)).unwrap();
  assert_eq!(decode(&snapshot.snapshot).unwrap(),
   Value::Record(BTreeMap::from([(1,Value::I64(2))])));
  assert_eq!(snapshot.revision,2);
  assert_eq!(actor.call(Value::I64(0),Duration::from_secs(2)),Ok(Value::I64(5)));
 }
 #[test]
 fn async_state_ticket_rejects_stale_message_and_upgrade_commits(){
  let runtime=Runtime::new(2,8).unwrap();
  let actor=spawn(&runtime,32,program(1),
   Value::Record(BTreeMap::from([(1,Value::I64(10))]))).unwrap();
  let ticket=actor.snapshot_ticket().unwrap();
  assert_eq!(decode(&ticket.snapshot).unwrap(),
   Value::Record(BTreeMap::from([(1,Value::I64(10))])));
  actor.call(Value::I64(1),Duration::from_secs(2)).unwrap();
  let stale=Value::Record(BTreeMap::from([(1,Value::I64(999))]));
  assert_eq!(actor.commit_ticket(ticket,stale,Duration::from_secs(2)),
   Err(CallError::Guest(GuestError::StateConflict)));
  let ticket=actor.snapshot_ticket().unwrap();
  actor.migrate_additive(program(2)).unwrap();
  let stale=Value::Record(BTreeMap::from([(1,Value::I64(999))]));
  assert_eq!(actor.commit_ticket(ticket,stale,Duration::from_secs(2)),
   Err(CallError::Guest(GuestError::StateConflict)));
  assert_eq!(actor.call(Value::I64(2),Duration::from_secs(2)),Ok(Value::I64(13)));
 }
 #[test]
 fn nonblocking_state_commit_receipt_can_be_polled(){
  let runtime=Runtime::new(2,8).unwrap();
  let actor=spawn(&runtime,32,program(1),
   Value::Record(BTreeMap::from([(1,Value::I64(0))]))).unwrap();
  let snapshot=actor.snapshot_ticket().unwrap();
  let next=Value::Record(BTreeMap::from([(1,Value::I64(11))]));
  let receipt=actor.submit_ticket(snapshot.clone(),next).unwrap();
  let mut completed=receipt.try_result().unwrap();
  if completed.is_none(){completed=Some(receipt.wait(Duration::from_secs(2)).unwrap());}
  assert_eq!(completed,Some(snapshot.revision+1));
  assert_eq!(actor.call(Value::I64(1),Duration::from_secs(2)),
   Ok(Value::I64(12)));
 }
 #[test]
 fn async_state_ticket_commits_once_in_the_actor_mailbox(){
  let runtime=Runtime::new(2,8).unwrap();
  let actor=spawn(&runtime,32,program(1),
   Value::Record(BTreeMap::from([(1,Value::I64(0))]))).unwrap();
  let ticket=actor.snapshot_ticket().unwrap();
  let new=Value::Record(BTreeMap::from([(1,Value::I64(44))]));
  assert_eq!(actor.commit_ticket(ticket.clone(),new.clone(),Duration::from_secs(2)),
   Ok(ticket.revision+1));
  assert_eq!(actor.commit_ticket(ticket,new,Duration::from_secs(2)),
   Err(CallError::Guest(GuestError::StateConflict)));
  assert_eq!(actor.call(Value::I64(1),Duration::from_secs(2)),Ok(Value::I64(45)));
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

 #[test]
 fn native_handler_panic_payload_reenters_snapshot_without_deadlock(){
  use std::sync::Weak;
  struct Reenter(Weak<ProgramCell>);
  impl Drop for Reenter{
   fn drop(&mut self){
    if let Some(cell)=self.0.upgrade(){
     assert!(cell.snapshot().is_ok());
    }
   }
  }
  let schema=Schema{type_id:801,version:1,fields:vec![
   Field{id:1,name:"count".into(),kind:Kind::I64,default:None}
  ]};
  let actor=ActorId{slot:1,generation:1};
  let cell_slot=Arc::new(Mutex::new(Weak::<ProgramCell>::new()));
  let link=Arc::clone(&cell_slot);
  let program=Arc::new(GuestProgram::new(
   Arc::new(CodeImage::new(1,[90;32],1,())),
   schema,
   move|_,_,_|->Result<Value,GuestError>{
    std::panic::panic_any(Reenter(lock(&link).clone()))
   }
  ).unwrap());
  let cell=Arc::new(ProgramCell::new(
   program,Value::Record(std::collections::BTreeMap::from([
    (1,Value::I64(1))
   ]))
  ).unwrap());
  *lock(&cell_slot)=Arc::downgrade(&cell);
  assert_eq!(cell.dispatch(actor,&Inbound::Raw(Value::Null)),Err(GuestError::Panicked));
  assert_eq!(cell.version(),1);
  assert!(cell.snapshot().is_ok());
 }
 #[test]
 fn migration_panic_payload_reenters_old_cell_without_deadlock(){
  use std::sync::Weak;
  struct Reenter(Weak<ProgramCell>);
  impl Drop for Reenter{
   fn drop(&mut self){
    if let Some(cell)=self.0.upgrade(){
     assert_eq!(cell.version(),1);
     assert!(cell.snapshot().is_ok());
    }
   }
  }
  let schema=Schema{type_id:802,version:1,fields:vec![
   Field{id:1,name:"count".into(),kind:Kind::I64,default:None}
  ]};
  let next=Schema{type_id:802,version:2,fields:vec![
   Field{id:1,name:"count".into(),kind:Kind::I64,default:None}
  ]};
  let program=Arc::new(GuestProgram::new(
   Arc::new(CodeImage::new(1,[91;32],1,())),schema,
   |_,_,_|Ok(Value::Null)
  ).unwrap());
  let target=Arc::new(GuestProgram::new(
   Arc::new(CodeImage::new(2,[92;32],2,())),next,
   |_,_,_|Ok(Value::Null)
  ).unwrap());
  let cell=Arc::new(ProgramCell::new(
   program,Value::Record(std::collections::BTreeMap::from([
    (1,Value::I64(5))
   ]))
  ).unwrap());
  let weak=Arc::downgrade(&cell);
  let result=cell.migrate(target,move|_|->Result<Value,GuestError>{
   std::panic::panic_any(Reenter(weak.clone()))
  });
  assert_eq!(result,Err(GuestError::Panicked));
  assert_eq!(cell.version(),1);
 }
}
