//! Bounded event-driven wake registry for cooperative Actor continuations.
//!
//! Registers generation-tagged I/O operations, RPC requests and timers.
//! Waits retain their original CodeImage without occupying a scheduler
//! worker. A terminal event schedules the associated task only once.
//! This is a host scheduling bridge, not native I/O submission or a
//! complete .cer await lowering path.
use std::cmp::Reverse;
use std::collections::{BinaryHeap,HashMap};
use std::sync::{Arc,Mutex,MutexGuard};
use std::time::Instant;
use ucell_code_lifetime::CodeImage;
use ucell_io::{IoResult,OpToken};
use ucell_scheduler::{Runnable,SchedulerHandle};

const MAX_CAPACITY:usize=65_536;
const MAX_RPC_BYTES:usize=1024*1024;
fn lock<T>(m:&Mutex<T>)->MutexGuard<'_,T>{
 m.lock().unwrap_or_else(|e|e.into_inner())
}
#[derive(Clone,Copy,Debug,PartialEq,Eq,Hash,PartialOrd,Ord)]
pub struct WaitTicket(pub u64);
#[derive(Clone,Copy,Debug,PartialEq,Eq,Hash)]
pub enum WaitSource{Io(OpToken),Rpc(u128),Timer(u64)}
#[derive(Clone,Debug,PartialEq,Eq)]
pub enum WaitEvent{Io(IoResult),Rpc(Vec<u8>),Timer,Deadline,Cancelled}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum WaitError{
 InvalidCapacity,Full,Closed,DuplicateSource,UnknownSource,
 UnknownTicket,AlreadySignalled,PayloadTooLarge,SequenceExhausted,
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Wake{Scheduled,Deferred}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct WaitStats{
 pub registered:usize,pub pending:usize,pub ready:usize,
 pub deadline_entries:usize,pub closed:bool,
}
pub struct WaitDelivery{
 pub ticket:WaitTicket,pub source:WaitSource,pub event:WaitEvent,
 /// Carry the original code pin through event consumption.
 pub code:Arc<CodeImage>,
}
enum Phase{Pending,Ready{event:WaitEvent,notified:bool}}
struct Registration{
 source:WaitSource,code:Arc<CodeImage>,
 runnable:Arc<dyn Runnable>,deadline:Option<Instant>,phase:Phase,
}
struct State{
 next:u64,
 entries:HashMap<WaitTicket,Registration>,
 sources:HashMap<WaitSource,WaitTicket>,
 deadlines:BinaryHeap<Reverse<(Instant,WaitTicket)>>,
 closed:bool,
}
pub struct WaitRegistry{
 scheduler:SchedulerHandle,capacity:usize,state:Mutex<State>,
}
impl WaitRegistry{
 pub fn new(scheduler:SchedulerHandle,capacity:usize)->Result<Self,WaitError>{
  if capacity==0||capacity>MAX_CAPACITY{return Err(WaitError::InvalidCapacity);}
  Ok(Self{scheduler,capacity,state:Mutex::new(State{
   next:1,entries:HashMap::new(),sources:HashMap::new(),
   deadlines:BinaryHeap::new(),closed:false,
  })})
 }
 pub fn register(
  &self,source:WaitSource,code:Arc<CodeImage>,
  runnable:Arc<dyn Runnable>,deadline:Option<Instant>
 )->Result<WaitTicket,WaitError>{
  let mut s=lock(&self.state);
  if s.closed{return Err(WaitError::Closed);}
  if s.sources.contains_key(&source){return Err(WaitError::DuplicateSource);}
  if s.entries.len()>=self.capacity{return Err(WaitError::Full);}
  let ticket=WaitTicket(s.next);
  s.next=s.next.checked_add(1).ok_or(WaitError::SequenceExhausted)?;
  s.sources.insert(source,ticket);
  s.entries.insert(ticket,Registration{
   source,code,runnable,deadline,phase:Phase::Pending,
  });
  if let Some(at)=deadline{s.deadlines.push(Reverse((at,ticket)));}
  if s.deadlines.len()>self.capacity.saturating_mul(4){
   s.deadlines=s.entries.iter().filter_map(|(ticket,entry)|
    if matches!(entry.phase,Phase::Pending){
     entry.deadline.map(|at|Reverse((at,*ticket)))
    }else{None}
   ).collect();
  }
  Ok(ticket)
 }
 fn ticket_for(&self,source:WaitSource)->Result<WaitTicket,WaitError>{
  lock(&self.state).sources.get(&source).copied()
   .ok_or(WaitError::UnknownSource)
 }
 /// Reserve a notification under the index lock but enqueue outside it.
 /// Failure retains the ready event and makes retry_wake available.
 fn schedule(&self,ticket:WaitTicket)->Result<Wake,WaitError>{
  let task={
   let mut s=lock(&self.state);
   let e=s.entries.get_mut(&ticket).ok_or(WaitError::UnknownTicket)?;
   match &mut e.phase{
    Phase::Pending=>return Err(WaitError::AlreadySignalled),
    Phase::Ready{notified:true,..}=>return Err(WaitError::AlreadySignalled),
    Phase::Ready{notified,..}=>{
     *notified=true;Arc::clone(&e.runnable)
    }
   }
  };
  if self.scheduler.enqueue(task){return Ok(Wake::Scheduled);}
  let mut s=lock(&self.state);
  if let Some(e)=s.entries.get_mut(&ticket){
   if let Phase::Ready{notified,..}=&mut e.phase{
    *notified=false;
   }
  }
  Ok(Wake::Deferred)
 }
 fn signal(&self,ticket:WaitTicket,event:WaitEvent)->Result<Wake,WaitError>{
  {
   let mut s=lock(&self.state);
   let e=s.entries.get_mut(&ticket).ok_or(WaitError::UnknownTicket)?;
   if !matches!(e.phase,Phase::Pending){
    return Err(WaitError::AlreadySignalled);
   }
   e.phase=Phase::Ready{event,notified:false};
  }
  self.schedule(ticket)
 }
 pub fn complete_io(&self,op:OpToken,result:IoResult)->Result<Wake,WaitError>{
  self.signal(self.ticket_for(WaitSource::Io(op))?,WaitEvent::Io(result))
 }
 pub fn complete_rpc(&self,id:u128,data:Vec<u8>)->Result<Wake,WaitError>{
  if data.len()>MAX_RPC_BYTES{return Err(WaitError::PayloadTooLarge);}
  self.signal(self.ticket_for(WaitSource::Rpc(id))?,WaitEvent::Rpc(data))
 }
 pub fn fire_timer(&self,id:u64)->Result<Wake,WaitError>{
  self.signal(self.ticket_for(WaitSource::Timer(id))?,WaitEvent::Timer)
 }
 /// First signal wins, including cancellation and I/O completion.
 /// Cancelling a registry wait does not release in-flight kernel I/O.
 pub fn cancel(&self,ticket:WaitTicket)->Result<Wake,WaitError>{
  self.signal(ticket,WaitEvent::Cancelled)
 }
 pub fn retry_wake(&self,ticket:WaitTicket)->Result<Wake,WaitError>{
  self.schedule(ticket)
 }
 /// Expire at most limit due registrations in one bounded sweep.
 /// A stale entry from a previously completed wait is ignored.
 pub fn expire_due(&self,now:Instant,limit:usize)->usize{
  if limit==0{return 0;}
  let due={
   let mut s=lock(&self.state);
   let mut ids=Vec::new();
   while ids.len()<limit{
    let Some(Reverse((at,ticket)))=s.deadlines.peek().copied() else{break};
    if at>now{break;}
    s.deadlines.pop();
    if matches!(s.entries.get(&ticket),
     Some(Registration{deadline:Some(deadline),phase:Phase::Pending,..})
       if *deadline==at){
     ids.push(ticket);
    }
   }
   ids
  };
  let mut notified=0;
  for ticket in due{
   if self.signal(ticket,WaitEvent::Deadline).is_ok(){notified+=1;}
  }
  notified
 }
 /// Remove a signalled wait and transfer its CodeImage pin to caller.
 /// The task itself must independently hold any native code pin it uses.
 pub fn take_ready(&self,ticket:WaitTicket)->Option<WaitDelivery>{
  let entry={
   let mut s=lock(&self.state);
   if !matches!(s.entries.get(&ticket)?.phase,Phase::Ready{..}){
    return None;
   }
   let entry=s.entries.remove(&ticket)?;
   s.sources.remove(&entry.source);
   entry
  };
  let Registration{source,code,phase,..}=entry;
  let Phase::Ready{event,..}=phase else{unreachable!()};
  Some(WaitDelivery{ticket,source,event,code})
 }
 /// Notify pending waits of shutdown without erasing completed events.
 pub fn close(&self)->usize{
  let ids={
   let mut s=lock(&self.state);
   if s.closed{return 0;}
   s.closed=true;
   s.entries.iter().filter_map(|(id,e)|
    matches!(e.phase,Phase::Pending).then_some(*id)
   ).collect::<Vec<_>>()
  };
  let mut notified=0;
  for id in ids{
   if self.cancel(id).is_ok(){notified+=1;}
  }
  notified
 }
 pub fn stats(&self)->WaitStats{
  let s=lock(&self.state);
  let pending=s.entries.values().filter(|e|
   matches!(e.phase,Phase::Pending)
  ).count();
  WaitStats{
   registered:s.entries.len(),pending,ready:s.entries.len()-pending,
   deadline_entries:s.deadlines.len(),closed:s.closed,
  }
 }
}
