//! Canonical, complete-state offline journal checkpoint v1.
//!
//! This does NOT grant filesystem anti-rollback. An independent trusted
//! authority must pin source_sequence AND source_tip, and the process
//! holding the old journal must exit before the destination is activated.
//! The original append-only log is NEVER renamed, truncated or deleted.
use std::collections::HashMap;
use sha2::{Digest,Sha256};
use super::{
 ActorKey,RequestKey,Entry,Error,Phase,JournalState,
 MAX_LOG,MAX_PAYLOAD,
};

const MAGIC:&[u8;8]=b"UCELSNAP";
const DOMAIN:&[u8]=b"UCELL-ACTOR-CHECKPOINT-v1\0";
const HEADER_NO_HASH:usize=8+8+32+4+4;
const HEADER:usize=HEADER_NO_HASH+32;
const RECORD:usize=16+8+16+32+32+1+4+4;
/// Enforce canonical data even when the original journal historically
/// accepted merely decodable schema bytes. Ambiguous representations
/// must never enter the compacted replay/duplicate evidence store.
fn canonical(input:&[u8],require_record:bool)->bool{
 if input.len()>MAX_PAYLOAD{return false;}
 let Ok(value)=ucell_schema::decode(input) else{return false;};
 if require_record&&!matches!(&value,ucell_schema::Value::Record(_)){
  return false;
 }
 matches!(ucell_schema::encode(&value),Ok(bytes) if bytes.as_slice()==input)
}

/// Trusted independently stored activation fence. Saving only a copy
/// beside the new journal does NOT provide rollback or tamper security.
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct CheckpointAnchor{
 pub source_sequence:u64,
 pub source_tip:[u8;32],
 pub checkpoint_tip:[u8;32],
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct CheckpointMetadata{
 /// Last fsync-backed sequence from the original (uncompacted) log.
 pub source_sequence:u64,
 /// Last digest from its ORIGINAL hash chain, for external anchoring.
 pub source_tip:[u8;32],
 /// Digest of canonical checkpoint body; subsequent log transitions
 /// are chained from this digest, not the old source_tip.
 pub checkpoint_tip:[u8;32],
 pub entries:usize,
 pub bytes:usize,
}
impl CheckpointMetadata{
 pub fn anchor(self)->CheckpointAnchor{
  CheckpointAnchor{
   source_sequence:self.source_sequence,
   source_tip:self.source_tip,
   checkpoint_tip:self.checkpoint_tip,
  }
 }
}
pub(super) struct ParsedCheckpoint{
 pub entries:HashMap<RequestKey,Entry>,
 pub bytes:usize,
 pub metadata:CheckpointMetadata,
}
fn hash(header:&[u8],body:&[u8])->[u8;32]{
 let mut digest=Sha256::new();
 digest.update(DOMAIN);
 digest.update(header);
 digest.update(body);
 digest.finalize().into()
}
fn take<'a>(input:&'a [u8],at:&mut usize,n:usize)
 ->Result<&'a [u8],Error>{
 let end=at.checked_add(n).ok_or(Error::Corrupt)?;
 let range=input.get(*at..end).ok_or(Error::Corrupt)?;
 *at=end;
 Ok(range)
}
fn read_u32(input:&[u8],at:&mut usize)->Result<u32,Error>{
 Ok(u32::from_le_bytes(
  take(input,at,4)?.try_into().map_err(|_|Error::Corrupt)?
 ))
}
fn read_u64(input:&[u8],at:&mut usize)->Result<u64,Error>{
 Ok(u64::from_le_bytes(
  take(input,at,8)?.try_into().map_err(|_|Error::Corrupt)?
 ))
}
fn read_u128(input:&[u8],at:&mut usize)->Result<u128,Error>{
 Ok(u128::from_le_bytes(
  take(input,at,16)?.try_into().map_err(|_|Error::Corrupt)?
 ))
}
pub(super) fn parse(input:&[u8])->Result<Option<ParsedCheckpoint>,Error>{
 if input.get(..8)!=Some(MAGIC.as_slice()){return Ok(None);}
 if input.len()<HEADER{return Err(Error::Corrupt);}
 let mut at=8;
 let source_sequence=read_u64(input,&mut at)?;
 let source_tip:[u8;32]=take(input,&mut at,32)?
  .try_into().map_err(|_|Error::Corrupt)?;
 let count=read_u32(input,&mut at)? as usize;
 let payload_len=read_u32(input,&mut at)? as usize;
 if at!=HEADER_NO_HASH||payload_len>MAX_LOG.saturating_sub(HEADER)||
    count>payload_len/RECORD{return Err(Error::Corrupt);}
 let checkpoint_tip:[u8;32]=take(input,&mut at,32)?
  .try_into().map_err(|_|Error::Corrupt)?;
 let end=at.checked_add(payload_len).ok_or(Error::Corrupt)?;
 let payload=input.get(at..end).ok_or(Error::Corrupt)?;
 if hash(&input[..HEADER_NO_HASH],payload)!=checkpoint_tip{
  return Err(Error::Corrupt);
 }
 let mut entries=HashMap::new();
 let mut offset=0usize;
 let mut last_key:Option<(u128,u64,u128)>=None;
 for _ in 0..count{
  let key=RequestKey{
   actor:ActorKey{
    durable_id:read_u128(payload,&mut offset)?,
    incarnation:read_u64(payload,&mut offset)?
   },
   request_id:read_u128(payload,&mut offset)?,
  };
  let ordering=(key.actor.durable_id,key.actor.incarnation,key.request_id);
  if key.actor.durable_id==0||key.actor.incarnation==0||
     key.request_id==0||last_key.is_some_and(|previous|previous>=ordering){
   return Err(Error::Corrupt);
  }
  last_key=Some(ordering);
  let release_id:[u8;32]=take(payload,&mut offset,32)?
   .try_into().map_err(|_|Error::Corrupt)?;
  let fingerprint:[u8;32]=take(payload,&mut offset,32)?
   .try_into().map_err(|_|Error::Corrupt)?;
  let phase=Phase::decode(*take(payload,&mut offset,1)?
   .first().ok_or(Error::Corrupt)?)?;
  let frame_size=read_u32(payload,&mut offset)? as usize;
  let response_size=read_u32(payload,&mut offset)? as usize;
  if release_id==[0;32]||frame_size>MAX_PAYLOAD||
     response_size>MAX_PAYLOAD{return Err(Error::Corrupt);}
  let frame=take(payload,&mut offset,frame_size)?;
  if !canonical(frame,true){return Err(Error::Corrupt);}
  let response=match phase{
   Phase::Committed=>{
    let bytes=take(payload,&mut offset,response_size)?;
    if !canonical(bytes,false){return Err(Error::Corrupt);}
    Some(bytes.to_vec())
   }
   Phase::Prepared|Phase::IntentLogged=>{
    if response_size!=0{return Err(Error::Corrupt);}
    None
   }
  };
  entries.insert(key,Entry{
   release_id,request_fingerprint:fingerprint,phase,
   frame:frame.to_vec(),response,
  });
 }
 if offset!=payload_len||entries.len()!=count{return Err(Error::Corrupt);}
 let metadata=CheckpointMetadata{
  source_sequence,source_tip,checkpoint_tip,
  entries:count,bytes:end
 };
 Ok(Some(ParsedCheckpoint{entries,bytes:end,metadata}))
}
/// Size-only maintenance preflight, no allocation or writer sealing.
/// A full-state checkpoint can only remove obsolete transition records,
/// not unique request history. It may still exceed MAX_LOG.
pub(super) fn estimated_size(state:&JournalState)->Result<usize,Error>{
 let mut bytes=HEADER;
 for entry in state.entries.values(){
  let response=match entry.phase{
   Phase::Committed=>entry.response.as_ref().ok_or(Error::Invalid)?.len(),
   Phase::Prepared|Phase::IntentLogged=>{
    if entry.response.is_some(){return Err(Error::Invalid);}
    0
   }
  };
  bytes=bytes.checked_add(RECORD).and_then(|n|
   n.checked_add(entry.frame.len())
  ).and_then(|n|n.checked_add(response))
   .ok_or(Error::Capacity)?;
  if bytes>MAX_LOG{return Err(Error::Capacity);}
 }
 Ok(bytes)
}
/// Only called under DurableInbox's exclusive in-process mutex after
/// sealing the source. All entries remain, including prepared and
/// IntentLogged (which MUST still NOT be automatically rerun).
pub(super) fn encode(state:&JournalState)
 ->Result<(Vec<u8>,CheckpointMetadata),Error>{
 let mut ordered=state.entries.iter().collect::<Vec<_>>();
 ordered.sort_by_key(|(key,_)|(
  key.actor.durable_id,key.actor.incarnation,key.request_id
 ));
 let count=u32::try_from(ordered.len()).map_err(|_|Error::Capacity)?;
 let mut body=Vec::new();
 for (key,entry) in ordered{
  if key.actor.durable_id==0||key.actor.incarnation==0||
     key.request_id==0||entry.release_id==[0;32]||
     !canonical(&entry.frame,true){
   return Err(Error::Invalid);
  }
  let reply=match entry.phase{
   Phase::Committed=>{
    let data=entry.response.as_ref().ok_or(Error::Invalid)?;
    if !canonical(data,false){return Err(Error::Invalid);}
    data.as_slice()
   }
   Phase::Prepared|Phase::IntentLogged=>{
    if entry.response.is_some(){return Err(Error::Invalid);}
    &[][..]
   }
  };
  let frame_size=u32::try_from(entry.frame.len()).map_err(|_|Error::Capacity)?;
  let response_size=u32::try_from(reply.len()).map_err(|_|Error::Capacity)?;
  let required=RECORD.checked_add(entry.frame.len())
   .and_then(|n|n.checked_add(reply.len())).ok_or(Error::Capacity)?;
  if body.len().checked_add(required)
     .is_none_or(|n|n>MAX_LOG.saturating_sub(HEADER)){
   return Err(Error::Capacity);
  }
  body.extend_from_slice(&key.actor.durable_id.to_le_bytes());
  body.extend_from_slice(&key.actor.incarnation.to_le_bytes());
  body.extend_from_slice(&key.request_id.to_le_bytes());
  body.extend_from_slice(&entry.release_id);
  body.extend_from_slice(&entry.request_fingerprint);
  body.push(entry.phase as u8);
  body.extend_from_slice(&frame_size.to_le_bytes());
  body.extend_from_slice(&response_size.to_le_bytes());
  body.extend_from_slice(&entry.frame);
  body.extend_from_slice(reply);
 }
 let payload_len=u32::try_from(body.len()).map_err(|_|Error::Capacity)?;
 let mut bytes=Vec::with_capacity(HEADER+body.len());
 bytes.extend_from_slice(MAGIC);
 bytes.extend_from_slice(&state.sequence.to_le_bytes());
 bytes.extend_from_slice(&state.last_digest);
 bytes.extend_from_slice(&count.to_le_bytes());
 bytes.extend_from_slice(&payload_len.to_le_bytes());
 let checkpoint_tip=hash(&bytes,&body);
 bytes.extend_from_slice(&checkpoint_tip);
 bytes.extend_from_slice(&body);
 let metadata=CheckpointMetadata{
  source_sequence:state.sequence,source_tip:state.last_digest,
  checkpoint_tip,entries:state.entries.len(),bytes:bytes.len()
 };
 Ok((bytes,metadata))
}
