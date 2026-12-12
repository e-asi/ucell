//! Length-prefixed streaming transport for versioned cel-wire envelopes.
//! TCP is a byte stream; every frame must be validated before Actor dispatch.
//! The prefix is 4-byte little-endian LENGTH OF WIRE ENVELOPE, excluding
//! this prefix. The interior wire format is exactly cel-wire v1.
use cel_wire::{self,WireEnvelope};

pub const PREFIX_LEN:usize=4;
const MAX_BATCH_OUTPUT:usize=4096;
pub const MAX_FEED_CHUNK:usize=64*1024;
#[derive(Debug,Clone,PartialEq,Eq)]
pub enum Error{
 ZeroLength,LengthOverflow,TooLarge,InputChunkTooLarge,InvalidWire(cel_wire::Error),
 Poisoned,TooManyFrames,
}
pub fn encode(envelope:&WireEnvelope)->Result<Vec<u8>,Error>{
 let wire=cel_wire::encode(envelope).map_err(Error::InvalidWire)?;
 if wire.is_empty(){return Err(Error::ZeroLength);}
 if wire.len()>cel_wire::MAX_FRAME{return Err(Error::TooLarge);}
 let len=u32::try_from(wire.len()).map_err(|_|Error::LengthOverflow)?;
 let mut out=Vec::with_capacity(PREFIX_LEN+wire.len());
 out.extend_from_slice(&len.to_le_bytes());
 out.extend_from_slice(&wire);
 Ok(out)
}
/// One stateful TCP decoder per physical connection. The decoder retains at
/// most one incomplete envelope; its memory is limited to MAX_FRAME bytes.
pub struct WireDecoder{
 prefix:[u8;PREFIX_LEN],
 prefix_used:usize,
 expected:Option<usize>,
 bytes:Vec<u8>,
 poisoned:bool,
}
impl WireDecoder{
 pub fn new()->Self{Self{
  prefix:[0;PREFIX_LEN],prefix_used:0,expected:None,
  bytes:Vec::new(),poisoned:false
 }}
 pub fn is_poisoned(&self)->bool{self.poisoned}
 pub fn is_idle(&self)->bool{
  self.prefix_used==0&&self.expected.is_none()&&self.bytes.is_empty()
 }
 pub fn buffered_bytes(&self)->usize{self.prefix_used+self.bytes.len()}
 /// Append bytes to the current incomplete frame and emit canonical,
 /// fully validated WireEnvelopes, in exact arrival order.
 ///
 /// Parsing is fail-closed: a malformed frame poisons this decoder.
 /// The caller must drop the connection, not skip a malformed frame and
 /// resume parsing at an unauthenticated byte offset.
 pub fn feed(&mut self,input:&[u8])->Result<Vec<WireEnvelope>,Error>{
  self.feed_with(input,|message,_|message)
 }
 /// The canonical byte length is obtained from the verified TCP
 /// frame rather than re-encoding a large request inside WireIngress
 /// on every queue/backpressure retry. cel_wire::decode rejects
 /// noncanonical payloads before returning an envelope.
 pub fn feed_sized(&mut self,input:&[u8])
 ->Result<Vec<(WireEnvelope,usize)>,Error>{
  self.feed_with(input,|message,size|(message,size))
 }
 /// Preserve one output allocation for BOTH legacy and sized decoder
 /// variants. The conversion closure is monomorphized by the compiler.
 fn feed_with<T>(
  &mut self,input:&[u8],f:impl FnMut(WireEnvelope,usize)->T
 )->Result<Vec<T>,Error>{
  if self.poisoned{return Err(Error::Poisoned);}
  if input.len()>MAX_FEED_CHUNK{
   self.poisoned=true;self.bytes.clear();self.expected=None;self.prefix_used=0;
   return Err(Error::InputChunkTooLarge);
  }
  match self.feed_internal(input,f){
   Ok(value)=>Ok(value),
   Err(error)=>{
    self.poisoned=true;
    self.prefix_used=0;
    self.expected=None;
    self.bytes.clear();
    Err(error)
   }
  }
 }
 fn feed_internal<T>(
  &mut self,mut input:&[u8],mut f:impl FnMut(WireEnvelope,usize)->T
 )->Result<Vec<T>,Error>{
  let mut messages=Vec::new();
  while !input.is_empty(){
   if self.expected.is_none(){
    let n=(PREFIX_LEN-self.prefix_used).min(input.len());
    self.prefix[self.prefix_used..self.prefix_used+n]
     .copy_from_slice(&input[..n]);
    self.prefix_used+=n;
    input=&input[n..];
    if self.prefix_used<PREFIX_LEN{break;}
    let len=u32::from_le_bytes(self.prefix) as usize;
    if len==0{return Err(Error::ZeroLength);}
    if len>cel_wire::MAX_FRAME{return Err(Error::TooLarge);}
    self.expected=Some(len);
    self.bytes.clear();
    self.prefix_used=0;
   }
   let expected=self.expected.expect("length checked");
   let take=(expected-self.bytes.len()).min(input.len());
   self.bytes.extend_from_slice(&input[..take]);
   input=&input[take..];
   if self.bytes.len()==expected{
    if messages.len()>=MAX_BATCH_OUTPUT{
     return Err(Error::TooManyFrames);
    }
    let wire=cel_wire::decode(&self.bytes).map_err(Error::InvalidWire)?;
    messages.push(f(wire,expected));
    self.expected=None;
    self.bytes.clear();
   }
  }
  Ok(messages)
 }
}
impl Default for WireDecoder{fn default()->Self{Self::new()}}
#[cfg(test)]
mod tests{
 use super::*;
 use std::collections::BTreeMap;
 use cel_schema::Value;
 fn message(id:u128)->WireEnvelope{
  WireEnvelope{actor_type_id:42,schema_version:1,handler_id:7,
   request_id:id,arguments:Value::Record(BTreeMap::from([
    (1,Value::I64(999)),(2,Value::Bool(true))
   ]))}
 }
 #[test]
 fn every_possible_split_of_wire_prefix_and_payload(){
  let original=message(111);
  let bytes=encode(&original).unwrap();
  for split in 0..=bytes.len(){
   let mut decoder=WireDecoder::new();
   let mut messages=decoder.feed(&bytes[..split]).unwrap();
   messages.extend(decoder.feed(&bytes[split..]).unwrap());
   assert_eq!(messages,vec![original.clone()]);
   assert!(decoder.is_idle());
   assert!(!decoder.is_poisoned());
  }
 }
 #[test]
 fn sized_decoder_uses_verified_canonical_wire_size_without_reencoding(){
  let a=message(55);
  let bytes=encode(&a).unwrap();
  let mut decoder=WireDecoder::new();
  let split=bytes.len()/2;
  assert!(decoder.feed_sized(&bytes[..split]).unwrap().is_empty());
  let result=decoder.feed_sized(&bytes[split..]).unwrap();
  assert_eq!(result,vec![(a,bytes.len()-PREFIX_LEN)]);
 }
 #[test]
 fn coalesced_packets_preserve_frame_order(){
  let messages=[message(1),message(2),message(3)];
  let packet=messages.iter().flat_map(|m|encode(m).unwrap()).collect::<Vec<_>>();
  let mut decoder=WireDecoder::new();
  assert_eq!(decoder.feed(&packet).unwrap(),messages);
  assert!(decoder.is_idle());
 }
 #[test]
 fn oversize_prefix_poisoning_and_no_partial_message_escape(){
  let mut decoder=WireDecoder::new();
  assert_eq!(decoder.feed(&u32::MAX.to_le_bytes()),Err(Error::TooLarge));
  assert!(decoder.is_poisoned());
  assert_eq!(decoder.feed(&encode(&message(1)).unwrap()),Err(Error::Poisoned));
 }
 #[test]
 fn a_corrupted_wire_checksum_is_never_dispatched(){
  let mut bytes=encode(&message(11)).unwrap();
  *bytes.last_mut().unwrap()^=1;
  let mut decoder=WireDecoder::new();
  assert!(matches!(decoder.feed(&bytes),Err(Error::InvalidWire(_))));
  assert!(decoder.is_poisoned());
 }

 #[test]
 fn truncated_and_zero_length_frames_never_panic(){
  let mut decoder=WireDecoder::new();
  assert!(decoder.feed(&[]).unwrap().is_empty());
  assert!(decoder.feed(&[1,0]).unwrap().is_empty());
  let mut zero_len=WireDecoder::new();
  assert!(zero_len.feed(&0u32.to_le_bytes()).is_err());
 }
}
