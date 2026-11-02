//! Lease-gated Host control-loop integration for durable Actor TCP.
//!
//! The same registered LeaseSupervisor is checked BEFORE every Host
//! poll that could admit new requests. On lease loss, the listener
//! shuts down without admitting or retrying another Effect. Existing
//! IntentLogged requests remain uncertain until separate provider
//! evidence is available. This adapter does not authenticate TCP
//! peers or make a cross-storage ACID transaction.
use std::sync::Arc;
use ucell_inbox::Error as InboxError;
use ucell_postgres_authority::{
 LeaseSupervisor,PgAuthority,SharedLeaseScheduler,LeaseControlPlane
};
use ucell_release::{DurableTcpService,DurableTcpEvent};
use ucell_async_host::ReplyPort;
use ucell_async_vm::AwaitRequest;
use super::Error;

/// Durable TCP admission is disabled immediately when its registered
/// Actor owner loses the lease. An independent shared Host scheduler
/// must drive renewals even while this service has no incoming traffic.
pub struct FencedDurableTcpHost<'a,F>
where F:Fn(AwaitRequest,ReplyPort)+Send+Sync+'static{
 service:DurableTcpService<'a,F>,
 lease:Arc<LeaseSupervisor<PgAuthority>>,
 stopped:bool,
}
impl<'a,F> FencedDurableTcpHost<'a,F>
where F:Fn(AwaitRequest,ReplyPort)+Send+Sync+'static{
 pub fn new(
  mut service:DurableTcpService<'a,F>,
  lease:Arc<LeaseSupervisor<PgAuthority>>,
  scheduler:&SharedLeaseScheduler<PgAuthority>
 )->Result<Self,Error>{
  let owner=lease.owner();
  if service.bridge().pump().owner_epoch()!=Some(owner)||
     !scheduler.lease(owner.actor).is_some_and(|current|
      Arc::ptr_eq(&current,&lease)
     ){
   service.shutdown();
   return Err(Error::WrongOwner);
  }
  if let Err(error)=lease.verify_healthy(){
   service.shutdown();
   return Err(Error::Provider(error));
  }
  Ok(Self{service,lease,stopped:false})
 }
 pub fn is_stopped(&self)->bool{
  self.stopped||self.lease.is_fenced()
 }
 /// Bounded service turn: renew/verify up to max_lease_checks owners,
 /// then verify THIS service's owner is still registered/current,
 /// then process at most max_completions and max_admissions.
 ///
 /// A zero lease budget is permitted only because we independently
 /// verify this exact owner's authoritative epoch before admission.
 /// Do NOT call this from an Actor worker (PostgreSQL may block).
 pub fn poll(
  &mut self,scheduler:&SharedLeaseScheduler<PgAuthority>,
  max_lease_checks:usize,max_completions:usize,
  max_admissions:usize
 )->Result<Vec<DurableTcpEvent>,Error>{
  if self.stopped||self.lease.is_fenced(){
   self.shutdown();
   return Err(Error::Provider(InboxError::Fenced));
  }
  scheduler.poll(max_lease_checks);
  if !scheduler.lease(self.lease.owner().actor)
    .is_some_and(|current|Arc::ptr_eq(&current,&self.lease)){
   self.shutdown();
   return Err(Error::Provider(InboxError::Fenced));
  }
  if let Err(error)=self.lease.verify_healthy(){
   self.shutdown();
   return Err(Error::Provider(error));
  }
  let events=self.service.poll(max_completions,max_admissions);
  // Stop new turns on a mid-turn revocation. Returned already
  // committed responses still have their durable journal evidence;
  // remote Effects must enforce their own commit-time epoch CAS.
  if self.lease.is_fenced(){
   self.shutdown();
   return Err(Error::Provider(InboxError::Fenced));
  }
  Ok(events)
 }
 /// Lease-control-plane fast path: does NOT wait for PostgreSQL
 /// owner SELECT or lease renewal in the Actor/Network control loop.
 /// Work is queued to one dedicated Host control worker; this method
 /// checks the conservative local monotonic lease deadline and the
 /// EXACT registered handle. On worker failure, missed deadline, or
 /// local retirement, fail closed and stop further TCP admission.
 ///
 /// NOTE: DurableTcpService::poll itself still performs fsync,
 /// authoritative journal CAS and provider/native work as configured;
 /// this method makes only LEASE SUPERVISION nonblocking. Do not call
 /// synchronous journal mutation from time-critical Actor workers.
 pub fn poll_controlled(
  &mut self,plane:&LeaseControlPlane<PgAuthority>,
  max_lease_checks:usize,max_completions:usize,
  max_admissions:usize
 )->Result<Vec<DurableTcpEvent>,Error>{
  if self.is_stopped(){
   self.shutdown();
   return Err(Error::Provider(InboxError::Fenced));
  }
  if plane.request_poll(max_lease_checks).is_err(){
   self.shutdown();
   return Err(Error::Provider(InboxError::Fenced));
  }
  if !plane.scheduler().lease(self.lease.owner().actor)
    .is_some_and(|current|Arc::ptr_eq(&current,&self.lease)){
   self.shutdown();
   return Err(Error::Provider(InboxError::Fenced));
  }
  if let Err(error)=self.lease.check_local(){
   self.shutdown();
   return Err(Error::Provider(error));
  }
  let events=self.service.poll(max_completions,max_admissions);
  if let Err(error)=self.lease.check_local(){
   self.shutdown();
   return Err(Error::Provider(error));
  }
  Ok(events)
 }
 /// Stops new network intake and seals the in-process owner handle.
 /// This does NOT cancel in-flight Effect callbacks or settle
 /// uncertain durable requests.
 pub fn shutdown(&mut self){
  if !self.stopped{
   self.service.shutdown();
   self.lease.revoke_local();
   self.stopped=true;
  }
 }
}
impl<'a,F> Drop for FencedDurableTcpHost<'a,F>
where F:Fn(AwaitRequest,ReplyPort)+Send+Sync+'static{
 fn drop(&mut self){self.shutdown();}
}
