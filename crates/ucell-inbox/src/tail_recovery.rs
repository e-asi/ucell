//! Read-only forensic classification of a fsynced journal tail against
//! the independently attested EXACT head. Never infer a safe committed
//! state from local bytes alone. No truncation or re-execution here.
use super::{
 ActorKey,RequestKey,JournalHead,Error,Phase,ActiveSegment,
 MAX_LOG,MAX_PAYLOAD,MAGIC,FIXED,DIGEST,digest,checkpoint
};

const MAX_EXAMPLES:usize=64;
/// Never allocate unbounded operator approval data for a 64 MiB log.
pub const MAX_REVIEW_RECORDS:usize=256;
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum TailStatus{
 /// Full local log agrees with the independent exact head.
 Aligned,
 /// Local log has additional complete hash-chained transitions;
 /// NONE is authorized until an external CAS explicitly adopts it.
 UnanchoredTail,
 /// Independent authority attests a later sequence than this file.
 AuthorityAhead,
 /// The local hash at the independently attested sequence differs.
 /// Reject even if a later local record happens to hash correctly.
 Divergent,
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct TailTransition{
 pub sequence:u64,
 pub key:RequestKey,
 pub phase:Phase,
 /// Immutable original request binding, without exposing payloads.
 pub release_id:[u8;32],
 pub request_fingerprint:[u8;32],
 /// Original hash-chain tip for this exact record: auditors can
 /// correlate provider evidence without exposing request payloads.
 pub record_tip:[u8;32],
}
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct TailAudit{
 pub expected:JournalHead,
 pub local:JournalHead,
 pub status:TailStatus,
 pub unanchored_records:usize,
 /// Only the first bounded set of transitions, ordered by sequence.
 /// These are forensic evidence, NOT authorization to re-execute.
 pub examples:Vec<TailTransition>,
 /// Complete ordered list ONLY when `unanchored_records<=256`.
 /// Otherwise this is a prefix, and batch adoption MUST reject.
 pub review:Vec<TailTransition>,
}
impl TailAudit{
 pub fn review_complete(&self)->bool{
  self.status==TailStatus::UnanchoredTail&&
   self.unanchored_records>0&&
   self.unanchored_records<=MAX_REVIEW_RECORDS&&
   self.review.len()==self.unanchored_records
 }
}
fn scan<F>(
 bytes:&[u8],active:&ActiveSegment,mut on_transition:F
)->Result<TailAudit,Error>
where F:FnMut(TailTransition)->Result<(),Error>{
 active.validate()?;
 let expected=active.exact_head.ok_or(Error::UnanchoredCheckpoint)?;
 if bytes.len()>MAX_LOG{return Err(Error::Capacity);}
 let (mut position,mut sequence,mut tip)=if active.is_legacy_genesis(){
  if checkpoint::parse(bytes)?.is_some(){
   return Err(Error::UnanchoredCheckpoint);
  }
  (0usize,0u64,[0u8;32])
 }else{
  let snapshot=checkpoint::parse(bytes)?
   .ok_or(Error::UnanchoredCheckpoint)?;
  if snapshot.metadata.anchor()!=active.anchor{
   return Err(Error::Rollback);
  }
  (snapshot.bytes,active.anchor.source_sequence,
   active.anchor.checkpoint_tip)
 };
 let mut prefix=if sequence==expected.sequence{Some(tip)}else{None};
 let mut tail=Vec::new();
 let mut review=Vec::new();
 let mut remaining=0usize;
 while position<bytes.len(){
  let end_fixed=position.checked_add(FIXED).ok_or(Error::Corrupt)?;
  let header=bytes.get(position..end_fixed).ok_or(Error::Corrupt)?;
  if &header[..8]!=MAGIC{return Err(Error::Corrupt);}
  let seq=u64::from_le_bytes(header[8..16].try_into()
   .map_err(|_|Error::Corrupt)?);
  if seq!=sequence.checked_add(1).ok_or(Error::Corrupt)?{
   return Err(Error::Corrupt);
  }
  let actor=ActorKey{
   durable_id:u128::from_le_bytes(header[16..32].try_into()
    .map_err(|_|Error::Corrupt)?),
   incarnation:u64::from_le_bytes(header[32..40].try_into()
    .map_err(|_|Error::Corrupt)?),
  };
  let key=RequestKey{
   actor,request_id:u128::from_le_bytes(header[40..56].try_into()
    .map_err(|_|Error::Corrupt)?),
  };
  // An authority-selected segment belongs to ONE durable Actor.
  // A foreign-Actor record can hash correctly but is never allowed
  // to become evidence for this owner's journal or Effect ledger.
  if actor!=active.owner.actor{return Err(Error::Fenced);}
  if actor.durable_id==0||actor.incarnation==0||key.request_id==0{
   return Err(Error::Corrupt);
  }
  let phase=Phase::decode(header[120])?;
  let payload=u32::from_le_bytes(header[121..125].try_into()
   .map_err(|_|Error::Corrupt)?) as usize;
  if payload>MAX_PAYLOAD{return Err(Error::Corrupt);}
  let payload_end=end_fixed.checked_add(payload).ok_or(Error::Corrupt)?;
  let record_end=payload_end.checked_add(DIGEST).ok_or(Error::Corrupt)?;
  let body=bytes.get(position..payload_end).ok_or(Error::Corrupt)?;
  let found=bytes.get(payload_end..record_end).ok_or(Error::Corrupt)?;
  let next=digest(&tip,body);
  if found!=next.as_slice(){return Err(Error::Corrupt);}
  if seq==expected.sequence{prefix=Some(next);}
  if seq>expected.sequence{
   remaining=remaining.checked_add(1).ok_or(Error::Capacity)?;
   let transition=TailTransition{
    sequence:seq,key,phase,
    release_id:header[56..88].try_into().map_err(|_|Error::Corrupt)?,
    request_fingerprint:header[88..120].try_into().map_err(|_|Error::Corrupt)?,
    record_tip:next
   };
   if tail.len()<MAX_EXAMPLES{
    tail.push(transition);
   }
   if review.len()<MAX_REVIEW_RECORDS{
    review.push(transition);
   }
   on_transition(transition)?;
  }
  sequence=seq;tip=next;position=record_end;
 }
 let local=JournalHead{sequence,tip};
 let status=if sequence<expected.sequence{
  TailStatus::AuthorityAhead
 }else if prefix!=Some(expected.tip){
  TailStatus::Divergent
 }else if sequence==expected.sequence{
  TailStatus::Aligned
 }else{
  TailStatus::UnanchoredTail
 };
 Ok(TailAudit{
  expected,local,status,
  unanchored_records:remaining,examples:tail,review
 })
}

pub(super) fn audit(bytes:&[u8],active:&ActiveSegment)->Result<TailAudit,Error>{
 scan(bytes,active,|_|Ok(()))
}

/// Two-pass bounded-memory full review for long orphan suffixes.
///
/// PASS 1 authenticates the entire local hash chain, checkpoint and
/// independently pinned prefix BEFORE invoking any operator callback.
/// PASS 2 emits every transition in original order in bounded pages;
/// callers must approve ALL pages before publishing ONE external CAS.
///
/// The caller must hold the same exclusive OS file lock across both
/// passes, operator review and the final authoritative compare-and-swap.
/// Any reviewer error fails closed and leaves authority unchanged.
pub(super) fn review_paged<F>(
 bytes:&[u8],active:&ActiveSegment,page_size:usize,mut approve:F
)->Result<TailAudit,Error>
where F:FnMut(&[TailTransition])->Result<(),Error>{
 if page_size==0||page_size>MAX_REVIEW_RECORDS{
  return Err(Error::Invalid);
 }
 let report=audit(bytes,active)?;
 if report.status!=TailStatus::UnanchoredTail||
    report.unanchored_records<=MAX_REVIEW_RECORDS{
  return Err(Error::Unresolved);
 }
 let mut page=Vec::with_capacity(page_size);
 let mut approved=0usize;
 let second=scan(bytes,active,|record|{
  page.push(record);
  if page.len()==page_size{
   approve(&page)?;
   approved=approved.checked_add(page.len()).ok_or(Error::Capacity)?;
   page.clear();
  }
  Ok(())
 })?;
 if !page.is_empty(){
  approve(&page)?;
  approved=approved.checked_add(page.len()).ok_or(Error::Capacity)?;
 }
 if second!=report||approved!=report.unanchored_records{
  return Err(Error::Rollback);
 }
 Ok(report)
}
