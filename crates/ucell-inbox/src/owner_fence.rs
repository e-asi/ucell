//! Independent owner epoch/lease verification for durable Actor journals.
//! A local PID, file lock, Actor incarnation, or unchecked timestamp is
//! NOT a distributed fence. Provider-side Effects must carry this owner
//! epoch and be rejected by the provider after leadership is revoked.
use super::{ActorKey,Error};
use std::sync::Arc;

/// A fenced owner for one stable durable Actor. Owner epochs never
/// decrease; a new owner must use a larger epoch, even if the Actor
/// identity and source code version remain unchanged.
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct OwnerEpoch{
 pub actor:ActorKey,
 pub epoch:u64,
 /// Unique nonzero nonce bound by the external ownership authority.
 pub token:u128,
}
impl OwnerEpoch{
 pub fn validate(self)->Result<(),Error>{
  if self.actor.durable_id==0||self.actor.incarnation==0||
     self.epoch==0||self.token==0{return Err(Error::Fenced);}
  Ok(())
 }
}

/// Implement with a linearizable external leader/epoch authority
/// (consensus, transactional compare-and-swap, etc). NEVER implement
/// by trusting a self-contained timestamp or a file in the journal dir.
pub trait OwnerEpochAuthority:Send+Sync{
 fn verify_current(&self,owner:OwnerEpoch)->Result<(),Error>;
}

/// A fail-closed owner binding. The inbox serializes verification
/// against each local journal mutation, but an external provider must
/// ALSO reject obsolete epochs: there is no atomic transaction across
/// a filesystem fsync and a remote side effect.
pub struct OwnerFence{
 pub owner:OwnerEpoch,
 pub authority:Arc<dyn OwnerEpochAuthority>,
}
impl OwnerFence{
 pub fn new(owner:OwnerEpoch,authority:Arc<dyn OwnerEpochAuthority>)
 ->Result<Self,Error>{
  owner.validate()?;
  authority.verify_current(owner)?;
  Ok(Self{owner,authority})
 }
 pub fn verify(&self)->Result<(),Error>{
  self.owner.validate()?;
  self.authority.verify_current(self.owner)
 }
}
