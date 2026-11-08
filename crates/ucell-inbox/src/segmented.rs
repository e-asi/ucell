//! Externally selected durable segments. No directory scan, mtime,
//! lexicographic filename guess or untrusted local 'current' symlink
//! may authorize an old journal after an online cutover.
use std::path::PathBuf;
use super::{Error,JournalHead,CheckpointAnchor,OwnerEpoch,OwnerEpochAuthority};

/// Authenticated control-plane record. The authority must persist the
/// directory/path, generation, checkpoint anchor and rollback floor as
/// ONE linearizable transaction while holding the owner epoch.
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct ActiveSegment{
 pub owner:OwnerEpoch,
 pub generation:u64,
 pub path:PathBuf,
 pub anchor:CheckpointAnchor,
 /// Independent floor advanced beyond the checkpoint baseline as
 /// prior successful appends are acknowledged. If stale, rollback
 /// of later appended records is NOT fully detected.
 pub min_sequence:u64,
 /// Optional exact head independently attested after last append.
 /// When set, recovery rejects same-sequence content substitutions.
 pub exact_head:Option<JournalHead>,
}
impl ActiveSegment{
 /// Only generation 1 may refer to the pre-checkpoint UCELINBX format.
 /// Its all-zero anchor is an explicit legacy/genesis marker, NOT a
 /// checkpoint authentication shortcut. It still requires an external
 /// ownership epoch and externally advanced rollback sequence floor.
 pub fn is_legacy_genesis(&self)->bool{
  self.generation==1&&self.anchor.source_sequence==0&&
   self.anchor.source_tip==[0;32]&&self.anchor.checkpoint_tip==[0;32]
 }
 pub fn validate(&self)->Result<(),Error>{
  self.owner.validate()?;
  if self.generation==0||self.path.as_os_str().is_empty()||
     self.min_sequence<self.anchor.source_sequence{
   return Err(Error::UnanchoredCheckpoint);
  }
  let blank=self.anchor.source_sequence==0&&
   self.anchor.source_tip==[0;32]&&self.anchor.checkpoint_tip==[0;32];
  if blank&&!self.is_legacy_genesis(){
   return Err(Error::UnanchoredCheckpoint);
  }
  if self.generation>1&&self.anchor.checkpoint_tip==[0;32]{
   return Err(Error::UnanchoredCheckpoint);
  }
  if self.exact_head.is_some_and(|head|
    head.sequence<self.min_sequence
  ){return Err(Error::Rollback);}
  Ok(())
 }
}
/// Implement using a separate authoritative, authenticated CAS/lease
/// service. An in-directory JSON manifest or newest filename is NOT
/// an implementation of this trait.
pub trait SegmentAuthority:OwnerEpochAuthority{
 fn current_segment(&self,owner:OwnerEpoch)->Result<ActiveSegment,Error>;
 /// Atomic compare-and-publish of the next segment, guarded by owner
 /// epoch AND old fsync-backed head. The proposed record MUST bind
 /// the checkpoint anchor and selected path; a failed/ambiguous reply
 /// must never be interpreted as a safe old-segment continuation.
 fn publish_rotation(
  &self,owner:OwnerEpoch,expected:JournalHead,
  proposed:&ActiveSegment
 )->Result<(),Error>;
 /// Independently publish the EXACT newly fsynced head before allowing
 /// the corresponding write to be acknowledged. This operation MUST
 /// be one durable, linearizable CAS of (owner token, generation,
 /// active segment path, expected exact head) -> updated exact head,
 /// advancing the rollback sequence floor in the SAME transaction.
 /// On an ambiguous commit result, the caller permanently poisons
 /// the local writer; the authority is then consulted during recovery.
 fn publish_head(
  &self,owner:OwnerEpoch,generation:u64,
  expected:JournalHead,updated:JournalHead
 )->Result<(),Error>;
 /// Operator-approved orphan reconciliation in ONE atomic CAS.
 /// Only call after independently verifying EVERY unanchored record,
 /// its full chain, owner epoch, active generation and exact prefix.
 /// Unlike publish_head this can advance >1 sequence in one commit.
 /// Implementations MUST fail closed if unsupported; on ambiguous
 /// replies the caller must inspect the external authority again.
 fn publish_reconciled_tail(
  &self,_owner:OwnerEpoch,_generation:u64,
  _expected:JournalHead,_updated:JournalHead,_records:usize
 )->Result<(),Error>{
  Err(Error::Unresolved)
 }
 /// One-shot CAS after a FULL two-pass, page-by-page operator review
 /// of a long orphan suffix. Never checkpoint or advance an
 /// intermediate head between approval pages. The caller holds the
 /// original OS file lock and revalidates the live owner/segment
 /// before invoking this. Unsupported backends fail closed.
 fn publish_reconciled_long_tail(
  &self,_owner:OwnerEpoch,_generation:u64,
  _expected:JournalHead,_updated:JournalHead,_records:u64
 )->Result<(),Error>{
  Err(Error::Unresolved)
 }
}
