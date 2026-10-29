//! Per-request reply capability: no raw socket pointer crosses Actor turns.
use ucell_wire::WireEnvelope;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8,Ordering};
use ucell_schema::Value;
use crate::wire_replies::{self,WireReply,ReplyStatus};
use crate::read_reactor::{ReadHandle,ReadError,SendReceipt};

#[derive(Debug)]
pub enum ReplyError{
 Uncorrelated,AlreadySent,Encode(wire_replies::Error),Transport(ReadError),
}
#[derive(Clone)]
pub struct WireReplyPort{
 handle:ReadHandle,connection:u64,
 actor_type_id:u128,schema_version:u32,request_id:u128,
 sent:Arc<AtomicU8>,
}
impl std::fmt::Debug for WireReplyPort{
 fn fmt(&self,f:&mut std::fmt::Formatter<'_>)->std::fmt::Result{
  f.debug_struct("WireReplyPort").field("connection",&self.connection)
   .field("request_id",&self.request_id).finish()
 }
}
impl WireReplyPort{
 pub(crate) fn for_request(handle:ReadHandle,connection:u64,wire:&WireEnvelope)->Self{
  Self{handle,connection,actor_type_id:wire.actor_type_id,
   schema_version:wire.schema_version,request_id:wire.request_id,
   sent:Arc::new(AtomicU8::new(0))}
 }
 pub fn connection(&self)->u64{self.connection}
 pub fn request_id(&self)->u128{self.request_id}
 /// Enqueue a reply; success means admission, NOT remote delivery.
 pub fn send(&self,status:ReplyStatus,body:Value)->Result<SendReceipt,ReplyError>{
  if self.request_id==0{return Err(ReplyError::Uncorrelated);}
  // A reply capability may be cloned for async work. Exactly ONE
  // successful command admission is permitted across all clones.
  if self.sent.compare_exchange(0,1,Ordering::AcqRel,Ordering::Acquire).is_err(){
   return Err(ReplyError::AlreadySent);
  }
  let reply=WireReply{
   actor_type_id:self.actor_type_id,schema_version:self.schema_version,
   request_id:self.request_id,status,body,
  };
  let result=wire_replies::encode(&reply).map_err(ReplyError::Encode)
   .and_then(|bytes|self.handle.send(self.connection,bytes)
    .map_err(ReplyError::Transport));
  match result{
   Ok(receipt)=>{
    self.sent.store(2,Ordering::Release);
    Ok(receipt)
   }
   Err(error)=>{
    // A rejected admission never transfers bytes to the Reactor;
    // allow a later retry without emitting two replies.
    self.sent.store(0,Ordering::Release);
    Err(error)
   }
  }
 }
}
/// A versioned request plus its immutable originating TCP reply capability.
#[derive(Clone,Debug)]
pub struct RoutedWire{
 pub connection:u64,
 pub envelope:WireEnvelope,
 pub reply_port:WireReplyPort,
}
impl RoutedWire{
 pub fn reply(&self,status:ReplyStatus,body:Value)->Result<SendReceipt,ReplyError>{
  self.reply_port.send(status,body)
 }
}
