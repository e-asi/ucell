//! Explicit remote Actor exports and nonblocking local mailbox admission.
//! Transport handshakes and schema checks are distinct contracts. Admission
//! is not an execution acknowledgement, an RPC reply, or a retry promise.
use std::collections::HashMap;
use std::sync::{Arc,Mutex,MutexGuard};
use std::sync::atomic::{AtomicU64,Ordering};
use ucell_runtime::{ActorRef,SendError};
use ucell_wire::{WireEnvelope,WireRegistry};
use crate::{Message,RemoteActor};
use crate::node::NodeIdentity;

fn lock<T>(mutex:&Mutex<T>)->MutexGuard<'_,T>{
 mutex.lock().unwrap_or_else(|error|error.into_inner())
}
#[derive(Clone,Debug,PartialEq,Eq)]
pub enum Error{
 InvalidIdentity,InvalidRoute,Capacity,ExportCounterExhausted,UnknownActor,
 WrongPeer,WrongNode,StaleRoute,WrongEnvelope,Wire(ucell_wire::Error),
 MailboxFull,MailboxClosed,RuntimeStopped,
}
#[derive(Debug)]
pub struct RejectedMessage{pub reason:Error,pub message:Message}
/// Wrap canonical, typed wire bytes in the explicit remote Actor route.
/// Obtaining the route and authorizing the peer remain separate steps.
pub fn wire_message(local:&NodeIdentity,destination:RemoteActor,
 envelope:&WireEnvelope)->Result<Message,Error>{
 local.validate().map_err(|_|Error::InvalidIdentity)?;
 if destination.owner==local.id||destination.generation==0||destination.owner_epoch==0||
   envelope.actor_type_id==0{return Err(Error::InvalidRoute);}
 Ok(Message{origin:local.id,destination,type_id:envelope.actor_type_id,
  wire_version:envelope.schema_version,request_id:envelope.request_id,flags:0,
  payload:ucell_wire::encode(envelope).map_err(Error::Wire)?})
}
struct Export{
 address:RemoteActor,
 actor_type_id:u128,
 mailbox:ActorRef<WireEnvelope>,
 registry:Arc<WireRegistry>,
}
struct Route{admission:Mutex<Option<Export>>}
// A remote export uses its own address, separate from a local Runtime slot.
// Different Runtime instances may allocate the same local ActorId. Never
// recycle an export slot, even across routers or after explicit unexport.
static NEXT_EXPORT_SLOT:AtomicU64=AtomicU64::new(1);
/// Exports only explicitly registered Actor endpoints. Its bounded table is
/// node-local, not a global registration service or a consensus directory.
pub struct RemoteMailboxRouter{
 local:NodeIdentity,
 capacity:usize,
 routes:Mutex<HashMap<u64,Arc<Route>>>,
}
impl RemoteMailboxRouter{
 pub fn new(local:NodeIdentity,capacity:usize)->Result<Self,Error>{
  local.validate().map_err(|_|Error::InvalidIdentity)?;
  if capacity==0||capacity>65_536{return Err(Error::Capacity);}
  Ok(Self{local,capacity,routes:Mutex::new(HashMap::new())})
 }
 pub fn local(&self)->&NodeIdentity{&self.local}
 /// Use a fresh node identity for every VM boot. Exporting an Actor grants
 /// a remote mailbox address, not permission to invoke arbitrary code.
 /// Every export receives a new address, including repeated exports of the
 /// same Actor. Its slot is independent of the Runtime-local ActorId slot.
 pub fn export(&self,mailbox:ActorRef<WireEnvelope>,actor_type_id:u128,
  owner_epoch:u64,registry:Arc<WireRegistry>)->Result<RemoteActor,Error>{
  let id=mailbox.id();
  if actor_type_id==0||owner_epoch==0||id.generation==0{return Err(Error::InvalidRoute);}
  let mut routes=lock(&self.routes);
  if routes.len()>=self.capacity{return Err(Error::Capacity);}
  let slot=NEXT_EXPORT_SLOT.fetch_update(Ordering::Relaxed,Ordering::Relaxed,|value|value.checked_add(1))
   .map_err(|_|Error::ExportCounterExhausted)?;
  let address=RemoteActor{slot,generation:id.generation,owner:self.local.id,owner_epoch};
  routes.insert(slot,Arc::new(Route{admission:Mutex::new(Some(Export{
   address,actor_type_id,mailbox,registry,
  }))}));
  Ok(address)
 }
 /// Linearizes with mailbox admission. Calls already queued are not
 /// recalled; this closes only future admissions through this export.
 pub fn unexport(&self,address:RemoteActor)->Result<(),Error>{
  let mut routes=lock(&self.routes);
  let route=routes.get(&address.slot).cloned().ok_or(Error::UnknownActor)?;
  let mut admission=lock(&route.admission);
  if admission.as_ref().is_none_or(|export|export.address!=address){return Err(Error::StaleRoute);}
  let removed=admission.take();routes.remove(&address.slot);
  drop(admission);drop(routes);drop(removed);Ok(())
 }
 pub fn len(&self)->usize{lock(&self.routes).len()}
 pub fn is_empty(&self)->bool{self.len()==0}
 /// Call only with the peer identity of the established connection.
 /// LocalDev connections supply a declaration, not cryptographic proof.
 /// Every rejection returns the complete original frame to the caller.
 #[allow(clippy::result_large_err)] // Preserve message ownership without allocating on backpressure.
 pub fn try_deliver(&self,peer:&NodeIdentity,message:Message)->Result<(),RejectedMessage>{
  let result=(||{
   peer.validate().map_err(|_|Error::InvalidIdentity)?;
   if message.origin!=peer.id||peer.id==self.local.id{return Err(Error::WrongPeer);}
   if message.flags!=0{return Err(Error::WrongEnvelope);}
   if message.destination.owner!=self.local.id{return Err(Error::WrongNode);}
   let route=lock(&self.routes).get(&message.destination.slot).cloned().ok_or(Error::UnknownActor)?;
   // One gate orders unexport and actual enqueue. No network I/O or
   // application Handler execution occurs while this guard is held.
   let admission=lock(&route.admission);
   let export=admission.as_ref().ok_or(Error::StaleRoute)?;
   if message.destination!=export.address{return Err(Error::StaleRoute);}
   if message.type_id!=export.actor_type_id{return Err(Error::WrongEnvelope);}
   let envelope=ucell_wire::decode(&message.payload).map_err(Error::Wire)?;
   if envelope.actor_type_id!=message.type_id||envelope.schema_version!=message.wire_version||
     envelope.request_id!=message.request_id{return Err(Error::WrongEnvelope);}
   let envelope=export.registry.prepare(envelope.actor_type_id,envelope.schema_version,
    envelope.handler_id,envelope.request_id,envelope.arguments).map_err(Error::Wire)?;
   export.mailbox.try_send(envelope).map_err(|error|match error{
    SendError::Full(_)=>Error::MailboxFull,
    SendError::Closed(_)=>Error::MailboxClosed,
    SendError::RuntimeStopped(_)=>Error::RuntimeStopped,
   })
  })();
  result.map_err(|reason|RejectedMessage{reason,message})
 }
}
