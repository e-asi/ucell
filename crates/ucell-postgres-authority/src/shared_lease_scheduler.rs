//! One bounded, fair, host-polled lease scheduler for many Actors.
//!
//! No background threads and no per-Actor task are created. The Host
//! must keep calling poll(max_checks) on its service scheduler; each
//! poll makes at most max_checks blocking authority calls. Database
//! calls occur WITHOUT holding the registry mutex.
//!
//! An owner that ever fails verification/renewal is permanently
//! sealed in the process until explicitly retired. A newer epoch
//! must use a new LeaseSupervisor; it cannot revive the old Arc.
use std::collections::{HashMap,VecDeque};
use std::sync::{Arc,Mutex,MutexGuard};
use ucell_inbox::{ActorKey,OwnerEpoch};
use crate::lease::{LeaseSupervisor,RenewableOwner};

fn lock<T>(m:&Mutex<T>)->MutexGuard<'_,T>{
 m.lock().unwrap_or_else(|p|p.into_inner())
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum LeasePollOutcome{Healthy,Renewed,Fenced}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct LeasePollEvent{
 pub owner:OwnerEpoch,
 pub outcome:LeasePollOutcome,
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum ScheduleError{
 Capacity,DuplicateActor,WrongAuthority,Fenced,InvalidLimit
}
struct Registry<A:RenewableOwner>{
 leases:HashMap<ActorKey,Arc<LeaseSupervisor<A>>>,
 ready:VecDeque<ActorKey>,
 in_flight:HashMap<ActorKey,OwnerEpoch>,
}
/// Round-robin, bounded in-memory supervisor registry for one
/// independently configured PostgreSQL authority instance.
/// A Host shutdown should retire all registered leases and stop
/// accepting work; it must NOT assume DROP releases database leases.
pub struct SharedLeaseScheduler<A:RenewableOwner>{
 authority:Arc<A>,
 max_actors:usize,
 inner:Mutex<Registry<A>>,
}
impl<A:RenewableOwner> SharedLeaseScheduler<A>{
 pub fn new(authority:Arc<A>,max_actors:usize)->Result<Self,ScheduleError>{
  if max_actors==0||max_actors>1_000_000{
   return Err(ScheduleError::InvalidLimit);
  }
  Ok(Self{
   authority,max_actors,
   inner:Mutex::new(Registry{
    leases:HashMap::new(),
    ready:VecDeque::new(),
    in_flight:HashMap::new(),
   })
  })
 }
 /// Return a cloned Actor lease handle but never hand out an
 /// unregistered or stale-epoch lease after explicit retirement.
 pub fn lease(&self,actor:ActorKey)->Option<Arc<LeaseSupervisor<A>>>{
  lock(&self.inner).leases.get(&actor).cloned()
 }
 pub fn active(&self)->usize{lock(&self.inner).leases.len()}
 /// Only register an ALREADY independently verified lease.
 /// Competing epochs for the same Actor identity are rejected;
 /// first retire the old one, thereby permanently sealing it.
 pub fn register(
  &self,lease:Arc<LeaseSupervisor<A>>
 )->Result<(),ScheduleError>{
  if !lease.uses_authority(&self.authority){
   return Err(ScheduleError::WrongAuthority);
  }
  // A timed-out lease may not yet have been explicitly polled;
  // registration must never revive it just because the flag was
  // not previously set.
  if lease.check_local().is_err(){return Err(ScheduleError::Fenced);}
  let mut state=lock(&self.inner);
  let actor=lease.owner().actor;
  if state.leases.contains_key(&actor){
   return Err(ScheduleError::DuplicateActor);
  }
  if state.leases.len()>=self.max_actors{
   return Err(ScheduleError::Capacity);
  }
  state.leases.insert(actor,lease);
  state.ready.push_back(actor);
  Ok(())
 }
 /// Explicitly revoke the old lease handle BEFORE a new epoch for
 /// this Actor is allowed to register. Retiring during a blocking
 /// authority operation is safe: the old Arc is permanently sealed.
 pub fn retire(&self,owner:OwnerEpoch)->bool{
  let mut state=lock(&self.inner);
  let Some(existing)=state.leases.get(&owner.actor) else{
   return false;
  };
  if existing.owner()!=owner{return false;}
  let removed=state.leases.remove(&owner.actor).expect("checked");
  removed.revoke_local();
  state.ready.retain(|actor|*actor!=owner.actor);
  state.in_flight.remove(&owner.actor);
  true
 }
 /// Each turn processes at most min(max_checks, active_count)
 /// distinct Actors in fair FIFO order. Database I/O never holds
 /// the registry mutex, but remains synchronous and may block the
 /// calling Host thread; use an independent service I/O executor
 /// if network latency can stall Actor schedulers.
 pub fn poll(&self,max_checks:usize)->Vec<LeasePollEvent>{
  if max_checks==0{return Vec::new();}
  let budget=max_checks.min(self.active());
  let mut events=Vec::with_capacity(budget);
  for _ in 0..budget{
   let selected={
    let mut state=lock(&self.inner);
    let mut candidate=None;
    while let Some(actor)=state.ready.pop_front(){
     if state.in_flight.contains(&actor){continue;}
     if let Some(lease)=state.leases.get(&actor).cloned(){
      state.in_flight.insert(actor,lease.owner());
      candidate=Some((actor,lease));
      break;
     }
    }
    candidate
   };
   let Some((actor,lease))=selected else{break;};
   let outcome=match lease.tick(){
    Ok(true)=>LeasePollOutcome::Renewed,
    Ok(false)=>LeasePollOutcome::Healthy,
    Err(_)=>LeasePollOutcome::Fenced,
   };
   let mut state=lock(&self.inner);
   // An old DB call may return after retire(old) and
   // register(new). Never clear the new epoch's in-flight marker.
   if state.in_flight.get(&actor)==Some(&lease.owner()){
    state.in_flight.remove(&actor);
   }
   if state.leases.get(&actor).is_some_and(|current|
    Arc::ptr_eq(current,&lease)
   ){
    state.ready.push_back(actor);
    events.push(LeasePollEvent{owner:lease.owner(),outcome});
   }
   // If retired concurrently, it stays revoked; never requeue.
  }
  events
 }
 /// Revoke all local handles on orderly Host shutdown. This does
 /// not assume that the database lease release has been confirmed.
 pub fn shutdown(&self){
  let mut state=lock(&self.inner);
  for lease in state.leases.values(){lease.revoke_local();}
  state.leases.clear();
  state.ready.clear();
  state.in_flight.clear();
 }
}
impl<A:RenewableOwner> Drop for SharedLeaseScheduler<A>{
 fn drop(&mut self){self.shutdown();}
}
#[cfg(test)]
mod tests{
 use super::*;
 use std::sync::atomic::{AtomicBool,AtomicU64,Ordering};
 use std::time::Duration;
 use ucell_inbox::{Error,OwnerEpochAuthority};
 struct MockAuthority{
  revoked:AtomicBool,renewals:AtomicU64,
 }
 impl OwnerEpochAuthority for MockAuthority{
  fn verify_current(&self,_:OwnerEpoch)->Result<(),Error>{
   if self.revoked.load(Ordering::SeqCst){
    Err(Error::Fenced)
   }else{Ok(())}
  }
 }
 impl RenewableOwner for MockAuthority{
  fn renew_owner(&self,owner:OwnerEpoch,_:Duration)->Result<(),Error>{
   self.verify_current(owner)?;
   self.renewals.fetch_add(1,Ordering::SeqCst);
   Ok(())
  }
 }
 fn owner(id:u128)->OwnerEpoch{
  OwnerEpoch{
   actor:ActorKey{durable_id:id,incarnation:1},
   epoch:1,token:10+id
  }
 }
 fn lease(
  authority:Arc<MockAuthority>,owner:OwnerEpoch
 )->Arc<LeaseSupervisor<MockAuthority>>{
  Arc::new(LeaseSupervisor::new(
   authority,owner,Duration::from_secs(30),
   Duration::from_secs(5)
  ).unwrap())
 }
 #[test]
 fn shared_round_robin_ticks_each_actor_without_per_actor_threads(){
  let authority=Arc::new(MockAuthority{
   revoked:AtomicBool::new(false),
   renewals:AtomicU64::new(0)
  });
  let scheduler=SharedLeaseScheduler::new(authority.clone(),3).unwrap();
  for id in 1..=3{scheduler.register(lease(authority.clone(),owner(id))).unwrap();}
  assert_eq!(scheduler.poll(1).len(),1);
  assert_eq!(scheduler.poll(1).len(),1);
  assert_eq!(scheduler.poll(1).len(),1);
  let current=scheduler.poll(3);
  assert_eq!(current.iter().map(|e|e.owner.actor.durable_id)
   .collect::<Vec<_>>(),vec![1,2,3]);
  assert!(current.iter().all(|e|e.outcome==LeasePollOutcome::Healthy));
 }
 #[test]
 fn retirement_seals_old_arc_and_allows_new_epoch(){
  let authority=Arc::new(MockAuthority{
   revoked:AtomicBool::new(false),renewals:AtomicU64::new(0)
  });
  let scheduler=SharedLeaseScheduler::new(authority.clone(),1).unwrap();
  let old=lease(authority.clone(),owner(1));
  scheduler.register(old.clone()).unwrap();
  assert_eq!(scheduler.register(old.clone()),Err(ScheduleError::DuplicateActor));
  assert!(scheduler.retire(owner(1)));
  assert!(old.is_fenced());
  assert!(old.verify_healthy().is_err());
  let newer=OwnerEpoch{epoch:2,token:999,..owner(1)};
  scheduler.register(lease(authority.clone(),newer)).unwrap();
  assert_eq!(scheduler.lease(owner(1).actor).unwrap().owner(),newer);
  scheduler.shutdown();
  assert_eq!(scheduler.active(),0);
 }
 #[test]
 fn capacity_and_cross_authority_registration_fail_closed(){
  let authority=Arc::new(MockAuthority{
   revoked:AtomicBool::new(false),renewals:AtomicU64::new(0)
  });
  let unrelated=Arc::new(MockAuthority{
   revoked:AtomicBool::new(false),renewals:AtomicU64::new(0)
  });
  let scheduler=SharedLeaseScheduler::new(authority.clone(),1).unwrap();
  let foreign=lease(unrelated,owner(1));
  assert_eq!(scheduler.register(foreign),
   Err(ScheduleError::WrongAuthority));
  let first=lease(authority.clone(),owner(1));
  scheduler.register(first.clone()).unwrap();
  assert_eq!(scheduler.register(lease(authority.clone(),owner(2))),
   Err(ScheduleError::Capacity));
  assert!(!scheduler.retire(owner(2)));
  assert!(!scheduler.retire(OwnerEpoch{
   epoch:2,..owner(1)
  }));
  assert_eq!(scheduler.active(),1);
  assert!(scheduler.retire(owner(1)));
  assert!(first.is_fenced());
  assert_eq!(scheduler.poll(100),Vec::new());
  assert_eq!(scheduler.active(),0);
 }
 #[test]
 fn owner_failure_is_terminal_and_invalid_registry_is_rejected(){
  let authority=Arc::new(MockAuthority{
   revoked:AtomicBool::new(false),renewals:AtomicU64::new(0)
  });
  assert!(matches!(
   SharedLeaseScheduler::new(authority.clone(),0),
   Err(ScheduleError::InvalidLimit)
  ));
  let scheduler=SharedLeaseScheduler::new(authority.clone(),2).unwrap();
  let previous=lease(authority.clone(),owner(2));
  scheduler.register(previous.clone()).unwrap();
  authority.revoked.store(true,Ordering::SeqCst);
  let result=scheduler.poll(1);
  assert_eq!(result[0].outcome,LeasePollOutcome::Fenced);
  assert!(previous.is_fenced());
  authority.revoked.store(false,Ordering::SeqCst);
  assert!(previous.tick().is_err());
 }
}
