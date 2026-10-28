//! Versioned distributed Actor frame and epoch fencing primitives.
//! No transparent exactly-once or authenticated transport is provided;
//! TLS, membership, retries and a consensus-backed directory are separate.
use std::collections::HashMap;
use std::sync::{Mutex,MutexGuard};
use sha2::{Digest,Sha256};
const MAGIC:&[u8;8]=b"UCELLNET";
const MAX_PAYLOAD:usize=16*1024*1024;
const PREFIX:usize=8+2+2+16+16+8+8+8+16+4+16+4;
const HEADER:usize=PREFIX+32;
#[derive(Debug,Copy,Clone,PartialEq,Eq,Hash)]
pub struct NodeId(pub [u8;16]);
#[derive(Debug,Copy,Clone,PartialEq,Eq,Hash)]
pub struct RemoteActor{
 pub slot:u64,pub generation:u64,pub owner:NodeId,pub owner_epoch:u64,
}
#[derive(Debug,Clone,PartialEq,Eq)]
pub struct Message{
 pub origin:NodeId,pub destination:RemoteActor,
 pub type_id:u128,pub wire_version:u32,pub request_id:u128,
 pub flags:u16,pub payload:Vec<u8>,
}
#[derive(Debug,Copy,Clone,PartialEq,Eq)]
pub enum Error{Truncated,Version,Flags,Limit,Integrity,Trailing,StaleOwner,Generation}
fn read<'a>(data:&'a [u8],pos:&mut usize,n:usize)->Result<&'a [u8],Error>{
 let end=pos.checked_add(n).ok_or(Error::Limit)?;
 let result=data.get(*pos..end).ok_or(Error::Truncated)?;
 *pos=end;Ok(result)
}
fn sha(data:&[u8])->[u8;32]{Sha256::digest(data).into()}
pub fn encode(msg:&Message)->Result<Vec<u8>,Error>{
 if msg.payload.len()>MAX_PAYLOAD{return Err(Error::Limit);}
 if msg.flags!=0{return Err(Error::Flags);}
 let mut result=Vec::with_capacity(HEADER+msg.payload.len());
 result.extend_from_slice(MAGIC);
 result.extend_from_slice(&1u16.to_le_bytes());
 result.extend_from_slice(&msg.flags.to_le_bytes());
 result.extend_from_slice(&msg.origin.0);
 result.extend_from_slice(&msg.destination.owner.0);
 result.extend_from_slice(&msg.destination.slot.to_le_bytes());
 result.extend_from_slice(&msg.destination.generation.to_le_bytes());
 result.extend_from_slice(&msg.destination.owner_epoch.to_le_bytes());
 result.extend_from_slice(&msg.type_id.to_le_bytes());
 result.extend_from_slice(&msg.wire_version.to_le_bytes());
 result.extend_from_slice(&msg.request_id.to_le_bytes());
 result.extend_from_slice(&(msg.payload.len() as u32).to_le_bytes());
 debug_assert_eq!(result.len(),PREFIX);
 let mut digest=Sha256::new();digest.update(&result);digest.update(&msg.payload);
 let sum:[u8;32]=digest.finalize().into();
 result.extend_from_slice(&sum);
 result.extend_from_slice(&msg.payload);
 Ok(result)
}
pub fn decode(data:&[u8])->Result<Message,Error>{
 if data.len()<HEADER{return Err(Error::Truncated);}
 if data.len()>HEADER+MAX_PAYLOAD{return Err(Error::Limit);}
 let mut p=0;
 if read(data,&mut p,8)?!=MAGIC{return Err(Error::Version);}
 let version=u16::from_le_bytes(read(data,&mut p,2)?.try_into().unwrap());
 if version!=1{return Err(Error::Version);}
 let flags=u16::from_le_bytes(read(data,&mut p,2)?.try_into().unwrap());
 if flags!=0{return Err(Error::Flags);}
 let origin=NodeId(read(data,&mut p,16)?.try_into().unwrap());
 let owner=NodeId(read(data,&mut p,16)?.try_into().unwrap());
 let slot=u64::from_le_bytes(read(data,&mut p,8)?.try_into().unwrap());
 let generation=u64::from_le_bytes(read(data,&mut p,8)?.try_into().unwrap());
 let owner_epoch=u64::from_le_bytes(read(data,&mut p,8)?.try_into().unwrap());
 let type_id=u128::from_le_bytes(read(data,&mut p,16)?.try_into().unwrap());
 let wire_version=u32::from_le_bytes(read(data,&mut p,4)?.try_into().unwrap());
 let request_id=u128::from_le_bytes(read(data,&mut p,16)?.try_into().unwrap());
 let length=u32::from_le_bytes(read(data,&mut p,4)?.try_into().unwrap()) as usize;
 if length>MAX_PAYLOAD{return Err(Error::Limit);}
 let digest:[u8;32]=read(data,&mut p,32)?.try_into().unwrap();
 let payload=read(data,&mut p,length)?.to_vec();
 if p!=data.len(){return Err(Error::Trailing);}
 let mut hasher=Sha256::new();hasher.update(&data[..PREFIX]);hasher.update(&payload);
 if hasher.finalize().as_slice()!=digest{return Err(Error::Integrity);}
 Ok(Message{origin,destination:RemoteActor{slot,generation,owner,owner_epoch},
  type_id,wire_version,request_id,flags,payload})
}
fn lock<T>(m:&Mutex<T>)->MutexGuard<'_,T>{
 m.lock().unwrap_or_else(|p|p.into_inner())
}
/// A local routing cache. Epoch and generation alone are not a consensus
/// protocol: durable ownership changes need remote directory/storage fencing.
pub struct DirectoryCache{inner:Mutex<HashMap<u64,RemoteActor>>}
impl DirectoryCache{
 pub fn new()->Self{Self{inner:Mutex::new(HashMap::new())}}
 pub fn publish(&self,key:u64,binding:RemoteActor)->Result<(),Error>{
  let mut routes=lock(&self.inner);
  if let Some(previous)=routes.get(&key){
   if binding.owner_epoch<previous.owner_epoch{return Err(Error::StaleOwner);}
   if binding.owner_epoch==previous.owner_epoch&&binding.owner!=previous.owner{
    return Err(Error::StaleOwner);
   }
   if binding.owner_epoch==previous.owner_epoch&&binding.generation<previous.generation{
    return Err(Error::Generation);
   }
  }
  routes.insert(key,binding);Ok(())
 }
 pub fn resolve(&self,key:u64)->Option<RemoteActor>{lock(&self.inner).get(&key).copied()}
}
impl Default for DirectoryCache{fn default()->Self{Self::new()}}
#[cfg(test)]
mod tests{
 use super::*;
 #[test]
 fn frame_and_fencing(){
  let msg=Message{origin:NodeId([1;16]),
   destination:RemoteActor{slot:7,generation:2,owner:NodeId([2;16]),owner_epoch:3},
   type_id:13,wire_version:1,request_id:22,flags:0,payload:b"abc".to_vec()};
  let bytes=encode(&msg).unwrap();
  assert_eq!(decode(&bytes).unwrap(),msg);
  let mut broken=bytes;*broken.last_mut().unwrap()^=1;
  assert_eq!(decode(&broken),Err(Error::Integrity));
  let table=DirectoryCache::new();
  table.publish(1,msg.destination).unwrap();
  let older=RemoteActor{owner_epoch:2,..msg.destination};
  assert_eq!(table.publish(1,older),Err(Error::StaleOwner));
 }
}
