//! Host-polled, fail-closed PostgreSQL Actor lease renewal supervision.
//!
//! One supervisor is bound to ONE owner epoch. A failed/ambiguous
//! renewal permanently revokes this in-process supervisor; the Host
//! must stop admission and recover under a freshly claimed epoch.
//!
//! This intentionally does NOT create one background thread per
//! Actor. A shared Host scheduler calls tick() with an appropriate
//! cadence, and monitors is_fenced(). No local timer can fence an
//! already-running external Effect: providers must validate epochs
//! at their own commit boundary.
use std::sync::{Arc,Mutex,MutexGuard};
use std::sync::atomic::{AtomicBool,Ordering};
use std::time::{Duration,Instant};
use ucell_inbox::{Error,OwnerEpoch,OwnerEpochAuthority};
use crate::PgAuthority;

pub trait RenewableOwner:OwnerEpochAuthority+Send+Sync{
 fn renew_owner(&self,owner:OwnerEpoch,ttl:Duration)->Result<(),Error>;
}
impl RenewableOwner for PgAuthority{
 fn renew_owner(&self,owner:OwnerEpoch,ttl:Duration)->Result<(),Error>{
  self.renew(owner,ttl)
 }
}
fn lock<T>(m:&Mutex<T>)->MutexGuard<'_,T>{
 m.lock().unwrap_or_else(|e|e.into_inner())
}
/// Intended for a bounded shared scheduler, not a separate actor thread.
pub struct LeaseSupervisor<A:RenewableOwner>{
 authority:Arc<A>,
 owner:OwnerEpoch,
 ttl:Duration,
 interval:Duration,
 next:Mutex<Instant>,
 /// Local conservative safety deadline, established from time BEFORE
 /// the SQL renewal request, not after its response. Never extended
 /// by read-only owner verification.
 safe_until:Mutex<Instant>,
 fenced:AtomicBool,
}
impl<A:RenewableOwner> LeaseSupervisor<A>{
 /// Require renewal at least 3 times within one lease period.
 /// The Host must tick frequently enough, with clock/window margin
 /// for network stalls. This is NOT a proof of hard realtime timing.
 pub fn new(
  authority:Arc<A>,owner:OwnerEpoch,
  ttl:Duration,interval:Duration
 )->Result<Self,Error>{
  owner.validate()?;
  // Do not accept sub-millisecond / near-zero leases: as_millis()
  // would round them to zero, silently defeating the 3-ticks rule.
  if ttl<Duration::from_secs(3)||ttl>Duration::from_secs(60)||
     interval<Duration::from_millis(100)||
     interval.as_millis().checked_mul(3).is_none_or(|value|
      value>ttl.as_millis()
     ){
   return Err(Error::Invalid);
  }
  // Initial owner SELECT alone cannot reveal its remaining lease
  // duration. RENEW first; a fresh full TTL must be confirmed before
  // creating a locally admissible capability.
  let started=Instant::now();
  authority.renew_owner(owner,ttl)?;
  let deadline=started.checked_add(ttl-interval)
   .ok_or(Error::Invalid)?;
  if Instant::now()>=deadline{return Err(Error::Fenced);}
  let next=started.checked_add(interval).ok_or(Error::Invalid)?;
  Ok(Self{
   authority,owner,ttl,interval,
   next:Mutex::new(next),safe_until:Mutex::new(deadline),
   fenced:AtomicBool::new(false)
  })
 }
 pub fn owner(&self)->OwnerEpoch{self.owner}
 /// Prevent a scheduler from accidentally renewing an owner via
 /// a different authority instance or database connection.
 pub fn uses_authority(&self,authority:&Arc<A>)->bool{
  Arc::ptr_eq(&self.authority,authority)
 }
 /// Permanent local revocation, used for retirement and shutdown.
 /// This does not claim a confirmed database lease release.
 pub fn revoke_local(&self){
  self.fenced.store(true,Ordering::Release);
 }
 pub fn is_fenced(&self)->bool{
  self.fenced.load(Ordering::Acquire)
 }
 /// Local ONLY check for Actor/Network scheduler hot paths. It does
 /// NOT invoke PostgreSQL; the async control plane must renew leases
 /// before the conservative deadline. A stalled worker, wallclock
 /// jump or lost reply can only make this fail closed, never revive.
 /// Provider-side epoch checks at commit remain mandatory.
 pub fn check_local(&self)->Result<(),Error>{
  if self.is_fenced(){return Err(Error::Fenced);}
  let deadline=*lock(&self.safe_until);
  if Instant::now()>=deadline{
   self.revoke_local();
   return Err(Error::Fenced);
  }
  if self.is_fenced(){return Err(Error::Fenced);}
  Ok(())
 }
 /// Invoke at every shared Host scheduler tick, even if no Actor
 /// messages arrive. Any failure (including timeout/DB partition)
 /// is treated as terminal because the renewal outcome is unknown.
 ///
 /// Returns true when a new lease was renewed; false if a fresh
 /// independent ownership check succeeded but renewal is not due.
 pub fn tick(&self)->Result<bool,Error>{
  let mut next=lock(&self.next);
  if self.is_fenced(){return Err(Error::Fenced);}
  // Claim the deadline BEFORE any possibly blocking DB round trip.
  // A renewal begun after the safe local expiry must never revive.
  self.check_local()?;
  let started=Instant::now();
  let result=if started>=*next{
   self.authority.renew_owner(self.owner,self.ttl).map(|_|true)
  }else{
   self.authority.verify_current(self.owner).map(|_|false)
  };
  match result{
   Ok(renewed)=>{
    if renewed{
     let Some(next_time)=started.checked_add(self.interval)
      else{
       self.revoke_local();
       return Err(Error::Fenced);
      };
     let Some(deadline)=started.checked_add(self.ttl-self.interval)
      else{
       self.revoke_local();
       return Err(Error::Fenced);
      };
     if Instant::now()>=deadline{
      self.revoke_local();
      return Err(Error::Fenced);
     }
     // Do not publish renewed local safety after a concurrent retire.
     if self.is_fenced(){return Err(Error::Fenced);}
     *lock(&self.safe_until)=deadline;
     *next=next_time;
    }
    // Concurrent Host health checks may already have fenced this
    // owner while the SQL renew call was in progress. Never report
    // a locally revoked owner as healthy after such a race.
    if self.is_fenced(){return Err(Error::Fenced);}
    Ok(renewed)
   }
   Err(error)=>{
    self.fenced.store(true,Ordering::Release);
    Err(error)
   }
  }
 }
 /// Never allow an already-failed lease monitor to be reused.
 /// Verification is independent of local elapsed-time estimates.
 pub fn verify_healthy(&self)->Result<(),Error>{
  self.check_local()?;
  if let Err(error)=self.authority.verify_current(self.owner){
   self.fenced.store(true,Ordering::Release);
   return Err(error);
  }
  // One-way local fencing must dominate an older concurrent
  // successful database read.
  self.check_local()
 }
}
#[cfg(test]
mod tests{
 use super::*;
 use std::sync::atomic::{AtomicU64,Ordering};
 use ucell_inbox::ActorKey;
 struct Mock{
  epoch:AtomicU64,
  renew_count:AtomicU64,
  fail:AtomicBool
 }
 impl OwnerEpochAuthority for Mock{
  fn verify_current(&self,owner:OwnerEpoch)->Result<(),Error>{
   if self.fail.load(Ordering::Acquire)||
      self.epoch.load(Ordering::Acquire)!=owner.epoch{
    return Err(Error::Fenced);
   }
   Ok(())
  }
 }
 impl RenewableOwner for Mock{
  fn renew_owner(&self,owner:OwnerEpoch,_:Duration)->Result<(),Error>{
   self.verify_current(owner)?;
   self.renew_count.fetch_add(1,Ordering::SeqCst);
   Ok(())
  }
 }
 #[test]
 fn renewal_failure_permanently_fences_local_supervisor(){
  let owner=OwnerEpoch{
   actor:ActorKey{durable_id:5,incarnation:2},
   epoch:8,token:123,
  };
  let authority=Arc::new(Mock{
   epoch:AtomicU64::new(8),
   renew_count:AtomicU64::new(0),
   fail:AtomicBool::new(false),
  });
  let monitor=LeaseSupervisor::new(
   authority.clone(),owner,
   Duration::from_secs(30),Duration::from_secs(5)
  ).unwrap();
  assert!(!monitor.tick().unwrap());
  authority.fail.store(true,Ordering::Release);
  assert!(matches!(monitor.tick(),Err(Error::Fenced)));
  authority.fail.store(false,Ordering::Release);
  assert!(monitor.is_fenced());
  assert!(matches!(monitor.tick(),Err(Error::Fenced)));
 }
 #[test]
 fn due_heartbeat_renews_exact_owner_and_stale_epoch_seals(){
  let owner=OwnerEpoch{
   actor:ActorKey{durable_id:6,incarnation:2},
   epoch:9,token:99,
  };
  let authority=Arc::new(Mock{
   epoch:AtomicU64::new(9),
   renew_count:AtomicU64::new(0),
   fail:AtomicBool::new(false)
  });
  let supervisor=LeaseSupervisor::new(
   authority.clone(),owner,
   Duration::from_secs(30),Duration::from_secs(5)
  ).unwrap();
  *lock(&supervisor.next)=Instant::now();
  assert!(supervisor.tick().unwrap());
  // Constructor renews first to establish an independently bounded
  // local deadline; this due tick is the second renewal.
  assert_eq!(authority.renew_count.load(Ordering::SeqCst),2);
  assert!(!supervisor.tick().unwrap());
  authority.epoch.store(10,Ordering::Release);
  assert!(matches!(
   supervisor.verify_healthy(),Err(Error::Fenced)
  ));
  assert!(supervisor.is_fenced());
 }
 #[test]
 fn local_deadline_fences_without_any_database_call(){
  let owner=OwnerEpoch{
   actor:ActorKey{durable_id:7,incarnation:2},
   epoch:11,token:171,
  };
  let authority=Arc::new(Mock{
   epoch:AtomicU64::new(11),
   renew_count:AtomicU64::new(0),
   fail:AtomicBool::new(false),
  });
  let monitor=LeaseSupervisor::new(
   authority.clone(),owner,
   Duration::from_secs(3),Duration::from_millis(100)
  ).unwrap();
  let before=authority.renew_count.load(Ordering::SeqCst);
  assert!(monitor.check_local().is_ok());
  // Source-only deterministic deadline expiry without sleeping.
  *lock(&monitor.safe_until)=Instant::now();
  assert!(matches!(monitor.check_local(),Err(Error::Fenced)));
  assert!(monitor.is_fenced());
  assert_eq!(authority.renew_count.load(Ordering::SeqCst),before);
  assert!(monitor.tick().is_err());
 }
 #[test]
 fn invalid_heartbeat_period_cannot_start(){
  let owner=OwnerEpoch{
   actor:ActorKey{durable_id:5,incarnation:2},
   epoch:8,token:123,
  };
  let authority=Arc::new(Mock{
   epoch:AtomicU64::new(8),
   renew_count:AtomicU64::new(0),
   fail:AtomicBool::new(false),
  });
  assert!(matches!(LeaseSupervisor::new(
   authority.clone(),owner,
   Duration::from_secs(12),Duration::from_secs(6)
  ),Err(Error::Invalid)));
  assert!(matches!(LeaseSupervisor::new(
   authority.clone(),owner,Duration::ZERO,Duration::from_secs(1)
  ),Err(Error::Invalid)));
  assert!(matches!(LeaseSupervisor::new(
   authority,owner,Duration::from_micros(5),
   Duration::from_nanos(1)
  ),Err(Error::Invalid)));
 }
}
