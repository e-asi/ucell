//! Incremental TCP decoder for canonical UCELRESP frames. This is the
//! companion to WireReplyPort::send_canonical_packet, NOT the older
//! UCELRPLY decoder and never a UCELWIRE invocation parser.
//! Corrupt or oversized framing poisons the connection permanently.
use ucell_wire::{WireResponse,ResponseError,MAX_FRAME};

const PREFIX:usize=4;
const MAX_CHUNK:usize=64*1024;
const MAX_BATCH:usize=4096;

#[derive(Debug,Clone,PartialEq,Eq)]
pub enum Error{
 InvalidLength,TooLarge,TooManyFrames,Poisoned,
 Response(ResponseError),
}
/// Holds at most one incomplete canonical response, bounded by MAX_FRAME.
/// Each TCP connection must have its own decoder instance.
pub struct CanonicalReplyDecoder{
 prefix:[u8;PREFIX],
 prefix_used:usize,
 expected:Option<usize>,
 frame:Vec<u8>,
 poisoned:bool,
}
impl Default for CanonicalReplyDecoder{
 fn default()->Self{Self::new()}
}
impl CanonicalReplyDecoder{
 pub fn new()->Self{
  Self{prefix:[0;PREFIX],prefix_used:0,expected:None,
   frame:Vec::new(),poisoned:false}
 }
 pub fn is_idle(&self)->bool{
  self.prefix_used==0&&self.expected.is_none()&&self.frame.is_empty()
 }
 pub fn is_poisoned(&self)->bool{self.poisoned}
 pub fn buffered_bytes(&self)->usize{self.prefix_used+self.frame.len()}
 pub fn feed(&mut self,bytes:&[u8])->Result<Vec<WireResponse>,Error>{
  if self.poisoned{return Err(Error::Poisoned);}
  if bytes.len()>MAX_CHUNK{
   self.poison();
   return Err(Error::TooLarge);
  }
  match self.consume(bytes){
   Ok(replies)=>Ok(replies),
   Err(error)=>{self.poison();Err(error)}
  }
 }
 fn poison(&mut self){
  self.poisoned=true;
  self.expected=None;
  self.prefix_used=0;
  self.frame.clear();
 }
 fn consume(&mut self,mut bytes:&[u8])->Result<Vec<WireResponse>,Error>{
  let mut completed=Vec::new();
  while !bytes.is_empty(){
   if self.expected.is_none(){
    let take=(PREFIX-self.prefix_used).min(bytes.len());
    self.prefix[self.prefix_used..self.prefix_used+take]
     .copy_from_slice(&bytes[..take]);
    self.prefix_used+=take;
    bytes=&bytes[take..];
    if self.prefix_used<PREFIX{break;}
    let size=u32::from_le_bytes(self.prefix) as usize;
    if size==0{return Err(Error::InvalidLength);}
    if size>MAX_FRAME{return Err(Error::TooLarge);}
    self.expected=Some(size);
    self.prefix_used=0;
   }
   let expected=self.expected.expect("validated canonical frame size");
   let take=(expected-self.frame.len()).min(bytes.len());
   self.frame.extend_from_slice(&bytes[..take]);
   bytes=&bytes[take..];
   if self.frame.len()==expected{
    if completed.len()==MAX_BATCH{return Err(Error::TooManyFrames);}
    completed.push(ucell_wire::response::decode(&self.frame)
     .map_err(Error::Response)?);
    self.frame.clear();
    self.expected=None;
   }
  }
  Ok(completed)
 }
}
#[cfg(test)]
mod tests{
 use super::*;
 use ucell_schema::Value;
 use ucell_wire::ResponseStatus;
 fn reply(id:u128)->WireResponse{
  WireResponse{
   actor_type_id:77,client_schema_version:1,
   handler_id:9,request_id:id,
   status:ResponseStatus::Ok,value:Value::U64(123)
  }
 }
 fn framed(response:&WireResponse)->Vec<u8>{
  let packet=ucell_wire::response::encode(response).unwrap();
  let mut bytes=(packet.len() as u32).to_le_bytes().to_vec();
  bytes.extend_from_slice(&packet);bytes
 }
 #[test]
 fn canonical_reply_decodes_at_every_tcp_split(){
  let expected=reply(500);
  let packet=framed(&expected);
  for at in 0..=packet.len(){
   let mut decoder=CanonicalReplyDecoder::new();
   let mut got=decoder.feed(&packet[..at]).unwrap();
   got.extend(decoder.feed(&packet[at..]).unwrap());
   assert_eq!(got,vec![expected.clone()]);
   assert!(decoder.is_idle());
  }
 }
 #[test]
 fn coalesced_frames_retire_exact_request_ids(){
  let mut bytes=framed(&reply(1));
  bytes.extend_from_slice(&framed(&reply(2)));
  let mut decoder=CanonicalReplyDecoder::new();
  assert_eq!(decoder.feed(&bytes).unwrap(),vec![reply(1),reply(2)]);
  assert!(decoder.is_idle());
 }
 #[test]
 fn corrupt_body_and_length_poison_instead_of_resynchronizing(){
  let mut packet=framed(&reply(10));
  *packet.last_mut().unwrap()^=1;
  let mut decoder=CanonicalReplyDecoder::new();
  assert!(matches!(decoder.feed(&packet),
   Err(Error::Response(ResponseError::Checksum))));
  assert!(decoder.is_poisoned());
  assert_eq!(decoder.feed(&framed(&reply(11))),Err(Error::Poisoned));
  let mut invalid=CanonicalReplyDecoder::new();
  assert_eq!(invalid.feed(&u32::MAX.to_le_bytes()),Err(Error::TooLarge));
  assert!(invalid.is_poisoned());
 }
}
