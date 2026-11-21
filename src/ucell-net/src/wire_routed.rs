//! Per-request reply capability: no raw socket pointer crosses Actor turns.
use ucell_wire::{WireEnvelope,WireResponse};
use std::sync::Arc;
use std::sync::atomic::{AtomicU8,Ordering};
use ucell_schema::Value;
use crate::wire_replies::{self,WireReply,ReplyStatus};
use crate::read_reactor::{ReadHandle,ReadError,SendReceipt};

#[derive(Debug)]
pub enum ReplyError{
 Uncorrelated,AlreadySent,Encode(wire_replies::Error),
 Canonical(ucell_wire::ResponseError),Transport(ReadError),
}
#[derive(Clone)]
pub struct WireReplyPort{
 handle:ReadHandle,connection:u64,
 actor_type_id:u128,schema_version:u32,handler_id:u32,request_id:u128,
 sent:Arc<AtomicU8>,
}
impl std::fmt::Debug for WireReplyPort{
 fn fmt(&self,f:&mut std::fmt::Formatter<'_>)->std::fmt::Result{
  f.debug_struct("WireReplyPort").field("connection",&self.connection)
   .field("request_id",&self.request_id).finish()
 }
}
/// TCP length prefix includes only the UCELRESP body, not itself.
fn frame_canonical_packet(
 packet:Vec<u8>,actor_type_id:u128,schema_version:u32,
 handler_id:u32,request_id:u128
)->Result<Vec<u8>,ReplyError>{
 if request_id==0{return Err(ReplyError::Uncorrelated);}
 let response=ucell_wire::response::decode(&packet)
  .map_err(ReplyError::Canonical)?;
 if response.actor_type_id!=actor_type_id||
    response.client_schema_version!=schema_version||
    response.handler_id!=handler_id||
    response.request_id!=request_id{
  return Err(ReplyError::Uncorrelated);
 }
 let len=u32::try_from(packet.len()).map_err(|_|ReplyError::Canonical(
  ucell_wire::ResponseError::TooLarge
 ))?;
 let mut framed=Vec::with_capacity(4+packet.len());
 framed.extend_from_slice(&len.to_le_bytes());
 framed.extend_from_slice(&packet);
 Ok(framed)
}
impl WireReplyPort{
 pub(crate) fn for_request(handle:ReadHandle,connection:u64,wire:&WireEnvelope)->Self{
  Self{handle,connection,actor_type_id:wire.actor_type_id,
   schema_version:wire.schema_version,handler_id:wire.handler_id,
   request_id:wire.request_id,
   sent:Arc::new(AtomicU8::new(0))}
 }
 pub fn connection(&self)->u64{self.connection}
 pub fn request_id(&self)->u128{self.request_id}
 /// Submit already-validated framed bytes through the bounded Mio
 /// reactor. Exactly ONE successfully accepted write per capability
 /// across all its clones, regardless of reply format.
 fn enqueue(&self,bytes:Vec<u8>)->Result<SendReceipt,ReplyError>{
  if self.request_id==0{return Err(ReplyError::Uncorrelated);}
  if self.sent.compare_exchange(0,1,Ordering::AcqRel,Ordering::Acquire).is_err(){
   return Err(ReplyError::AlreadySent);
  }
  let result=self.handle.send(self.connection,bytes).map_err(ReplyError::Transport);
  match result{
   Ok(receipt)=>{
    self.sent.store(2,Ordering::Release);
    Ok(receipt)
   }
   Err(error)=>{
    // No command was admitted; the same original bytes may retry.
    self.sent.store(0,Ordering::Release);
    Err(error)
   }
  }
 }
 /// Legacy UCELRPLY path. Success means Mio outbound queue admission,
 /// NOT that the peer acknowledged receipt.
 pub fn send(&self,status:ReplyStatus,body:Value)->Result<SendReceipt,ReplyError>{
  if self.request_id==0{return Err(ReplyError::Uncorrelated);}
  let reply=WireReply{
   actor_type_id:self.actor_type_id,schema_version:self.schema_version,
   request_id:self.request_id,status,body,
  };
  let bytes=wire_replies::encode(&reply).map_err(ReplyError::Encode)?;
  self.enqueue(bytes)
 }
 /// Host sends the exact canonical UCELRESP packet returned by a
 /// fsync-committed DurableActorRoutePump response or a durable replay.
 /// Never re-encode an earlier committed response under a new format.
 /// Validates all ORIGINAL request metadata before taking the write slot.
 /// Wire SHA256 is an integrity checksum, NOT client authentication.
 pub fn send_canonical_packet(&self,packet:Vec<u8>)
 ->Result<SendReceipt,ReplyError>{
  let bytes=frame_canonical_packet(
   packet,self.actor_type_id,self.schema_version,
   self.handler_id,self.request_id
  )?;
  self.enqueue(bytes)
 }
 /// For non-durable callers only: build a fresh canonical response
 /// then route it through the same correlation and capacity fences.
 pub fn send_canonical(&self,response:&WireResponse)
 ->Result<SendReceipt,ReplyError>{
  let bytes=ucell_wire::response::encode(response)
   .map_err(ReplyError::Canonical)?;
  self.send_canonical_packet(bytes)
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
 /// Returns a receipt for a single accepted same-connection TCP write;
 /// the caller may NOT infer remote delivery or provider transaction.
 pub fn reply_canonical_packet(&self,packet:Vec<u8>)
 ->Result<SendReceipt,ReplyError>{
  self.reply_port.send_canonical_packet(packet)
 }
}
#[cfg(test)]
mod tests{
 use super::*;
 use ucell_wire::ResponseStatus;
 use ucell_schema::Value;
 fn response()->WireResponse{
  WireResponse{actor_type_id:901,client_schema_version:2,
   handler_id:17,request_id:123456789,
   status:ResponseStatus::Ok,value:Value::U64(99)}
 }
 #[test]
 fn canonical_transport_preserves_committed_bytes_and_request_identity(){
  let original=response();
  let packet=ucell_wire::response::encode(&original).unwrap();
  let framed=frame_canonical_packet(packet.clone(),901,2,17,123456789).unwrap();
  assert_eq!(u32::from_le_bytes(framed[..4].try_into().unwrap()) as usize,
   packet.len());
  assert_eq!(&framed[4..],packet.as_slice());
  assert_eq!(ucell_wire::response::decode(&framed[4..]).unwrap(),original);
  assert!(matches!(
   frame_canonical_packet(packet.clone(),901,2,18,123456789),
   Err(ReplyError::Uncorrelated)
  ));
  assert!(matches!(
   frame_canonical_packet(packet.clone(),901,2,17,123456790),
   Err(ReplyError::Uncorrelated)
  ));
  let mut corrupt=packet;*corrupt.last_mut().unwrap()^=1;
  assert!(matches!(
   frame_canonical_packet(corrupt,901,2,17,123456789),
   Err(ReplyError::Canonical(ucell_wire::ResponseError::Checksum))
  ));
 }
}
