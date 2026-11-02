//! One dedicated Host CONTROL-PLANE thread for bounded blocking
//! authority polls. This isolates lease health/renew SQL from Actor
//! scheduler hot paths; it does NOT make journal fsync, signed Actor
//! admission or provider SQL Effect processing nonblocking.
//!
//! Exactly ONE worker per control-plane object, not per Actor.
//! Bounded channels and coalescing avoid unbounded memory growth.
//! Local lease deadlines make a stalled worker fail CLOSED.
use std::io;
use std::sync::{Arc,Mutex};
use std::sync::atomic::{AtomicBool,Ordering};
use std::sync::mpsc::{self,SyncSender,Receiver,TrySendError,TryRecvError};
use std::thread::{self,JoinHandle};
use crate::{
 LeasePollEvent,RenewableOwner,SharedLeaseScheduler
};

enum Command{Poll(usize)}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum ControlPlaneError{Stopped}
/// Shared Actor lease control worker. The Host owns this object;
/// dropping it invalidates all registered local lease capabilities.
pub struct LeaseControlPlane<A:RenewableOwner+'static>{
 scheduler:Arc<SharedLeaseScheduler<A>>,
 commands:Option<SyncSender<Command>>,
 reports:Mutex<Receiver<Vec<LeasePollEvent>>>,
 running:Arc<AtomicBool>,
 worker:Option<JoinHandle<()>>,
}
impl<A:RenewableOwner+'static> LeaseControlPlane<A>{
 pub fn start(
  scheduler:Arc<SharedLeaseScheduler<A>>
 )->io::Result<Self>{
  let (commands,receiver)=mpsc::sync_channel::<Command>(1);
  let (report_sender,reports)=mpsc::sync_channel::<Vec<LeasePollEvent>>(2);
  let running=Arc::new(AtomicBool::new(true));
  let control=Arc::clone(&scheduler);
  let alive=Arc::clone(&running);
  let worker=thread::Builder::new()
   .name("ucell-owner-control".into())
   .spawn(move||{
    while alive.load(Ordering::Acquire){
     let Ok(Command::Poll(max_checks))=receiver.recv() else{break;};
     if !alive.load(Ordering::Acquire){break;}
     let events=control.poll(max_checks);
     // Never stall renewals on an unconsumed telemetry queue.
     let _=report_sender.try_send(events);
    }
    alive.store(false,Ordering::Release);
   })?;
  Ok(Self{
   scheduler,commands:Some(commands),reports:Mutex::new(reports),
   running,worker:Some(worker)
  })
 }
 pub fn scheduler(&self)->&Arc<SharedLeaseScheduler<A>>{
  &self.scheduler
 }
 pub fn is_running(&self)->bool{
  self.running.load(Ordering::Acquire)
 }
 /// Nonblocking request: if one poll is already queued or running,
 /// coalesce instead of allocating another potentially stale task.
 /// No SQL is executed here; all actual authority work is on the
 /// dedicated control thread.
 pub fn request_poll(&self,max_checks:usize)->Result<(),ControlPlaneError>{
  if !self.is_running(){return Err(ControlPlaneError::Stopped);}
  if max_checks==0{return Ok(());}
  let Some(sender)=self.commands.as_ref() else{
   return Err(ControlPlaneError::Stopped);
  };
  match sender.try_send(Command::Poll(max_checks)){
   Ok(())|Err(TrySendError::Full(_))=>Ok(()),
   Err(TrySendError::Disconnected(_))=>Err(ControlPlaneError::Stopped)
  }
 }
 /// Drain only already produced telemetry; zero waits on PostgreSQL.
 pub fn take_events(&self,max_batches:usize)->Vec<LeasePollEvent>{
  let guard=self.reports.lock().unwrap_or_else(|e|e.into_inner());
  let mut result=Vec::new();
  for _ in 0..max_batches{
   match guard.try_recv(){
    Ok(mut batch)=>result.append(&mut batch),
    Err(TryRecvError::Empty|TryRecvError::Disconnected)=>break,
   }
  }
  result
 }
 /// Immediate local fencing; never block Host shutdown waiting for
 /// an unavailable database. The worker exits after its current
 /// blocking operation returns; configure finite PostgreSQL I/O
 /// timeouts at the Client/transport layer.
 pub fn shutdown(&mut self){
  self.running.store(false,Ordering::Release);
  self.scheduler.shutdown();
  // Close the ONLY command sender so the receiver exits even when
  // shutdown() is called explicitly without dropping this object.
  self.commands.take();
  // Dropping JoinHandle detaches a possibly stalled DB operation,
  // whose registered Actor leases have ALREADY been sealed.
  self.worker.take();
 }
}
impl<A:RenewableOwner+'static> Drop for LeaseControlPlane<A>{
 fn drop(&mut self){self.shutdown();}
}
#[cfg(test)]
mod tests{
 use super::*;
 use std::sync::atomic::{AtomicU64,Ordering};
 use std::time::{Duration,Instant};
 use crate::LeaseSupervisor;
 use ucell_inbox::{ActorKey,Error,OwnerEpoch,OwnerEpochAuthority};
 struct Mock{checks:AtomicU64}
 impl OwnerEpochAuthority for Mock{
  fn verify_current(&self,_:OwnerEpoch)->Result<(),Error>{
   self.checks.fetch_add(1,Ordering::SeqCst);
   Ok(())
  }
 }
 impl RenewableOwner for Mock{
  fn renew_owner(&self,_:OwnerEpoch,_:Duration)->Result<(),Error>{
   self.checks.fetch_add(1,Ordering::SeqCst);
   Ok(())
  }
 }
 #[test]
 fn dedicated_worker_polls_registered_owner_and_shutdown_seals(){
  let authority=Arc::new(Mock{checks:AtomicU64::new(0)});
  let scheduler=Arc::new(SharedLeaseScheduler::new(
   authority.clone(),2
  ).unwrap());
  let owner=OwnerEpoch{actor:ActorKey{
   durable_id:1,incarnation:1
  },epoch:1,token:11};
  let lease=Arc::new(LeaseSupervisor::new(
   authority,owner,
   Duration::from_secs(6),Duration::from_secs(1)
  ).unwrap());
  scheduler.register(lease.clone()).unwrap();
  let mut control=LeaseControlPlane::start(scheduler.clone()).unwrap();
  assert!(control.request_poll(2).is_ok());
  let deadline=Instant::now()+Duration::from_secs(2);
  while control.take_events(4).is_empty(){
   assert!(Instant::now()<deadline);
   thread::yield_now();
  }
  control.shutdown();
  assert!(lease.is_fenced());
  assert!(control.request_poll(1).is_err());
 }
 #[test]
 fn dropped_worker_never_outlives_locally_authorized_leases(){
  let authority=Arc::new(Mock{checks:AtomicU64::new(0)});
  let scheduler=Arc::new(SharedLeaseScheduler::new(
   authority.clone(),1
  ).unwrap());
  let owner=OwnerEpoch{actor:ActorKey{
   durable_id:2,incarnation:1
  },epoch:1,token:12};
  let lease=Arc::new(LeaseSupervisor::new(
   authority,owner,
   Duration::from_secs(6),Duration::from_secs(1)
  ).unwrap());
  scheduler.register(lease.clone()).unwrap();
  let control=LeaseControlPlane::start(scheduler).unwrap();
  drop(control);
  assert!(lease.check_local().is_err());
 }
}
