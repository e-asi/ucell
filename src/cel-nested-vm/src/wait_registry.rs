//! Bounded event-driven wake registry for cooperative Actor continuations.
//!
//! Registers generation-tagged I/O operations, RPC requests and timers.
//! Waits retain their original CodeImage without occupying a scheduler
//! worker. A terminal event schedules the associated task only once.
//! This is a host scheduling bridge, not native I/O submission. Owned .cer
//! Actor integration is provided by scheduled_actor.
use std::collections::HashMap;
use std::num::NonZeroU64;
mod registrations;
use registrations::Registrations;
use crate::timing_wheel::{TimerHandle,TimingWheel};
use std::sync::{Arc,Mutex,MutexGuard};
use std::time::Instant;
use cel_code_lifetime::CodeImage;
use cel_io::{ConfirmedCompletion,IoResult,OpToken,OperationTable};
use cel_scheduler::{Runnable,SchedulerHandle};

const MAX_CAPACITY:usize=1_048_576;
const MAX_RPC_BYTES:usize=1024*1024;
const DEFAULT_READY_BYTES:usize=8*1024*1024;
const MAX_READY_BYTES:usize=64*1024*1024;
fn lock<T>(m:&Mutex<T>)->MutexGuard<'_,T>{
 m.lock().unwrap_or_else(|e|e.into_inner())
}
#[derive(Clone,Copy,Debug,PartialEq,Eq,Hash,PartialOrd,Ord)]
pub struct WaitTicket(pub u64);
#[derive(Clone,Copy,Debug,PartialEq,Eq,Hash)]
pub enum WaitSource{Io(OpToken),Rpc(u128),Timer(u64)}
#[derive(Clone,Debug,PartialEq,Eq)]
pub enum WaitEvent{Io(IoResult),Rpc(Vec<u8>),LocalReply(LocalReply),Packet4(Packet4Reply),Timer,Deadline,Cancelled,Failed(crate::Fault)}
/// Fixed-width replies produced by a local Actor in this VM.
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum LocalReply{Unit,I64(i64),U64(u64),Bool(bool)}
/// Local socket completions keep the allocations filled by the reactor.
#[derive(Clone,Debug,PartialEq,Eq)]
pub enum Packet4Reply{Frames(Option<Vec<Vec<u8>>>),Written(u64)}
impl Packet4Reply{
 fn retained_bytes(&self)->usize{
  match self{
   Self::Frames(Some(frames))=>frames.iter().fold(
    std::mem::size_of::<Self>()+frames.capacity()*std::mem::size_of::<Vec<u8>>(),
    |bytes,frame|bytes.saturating_add(frame.capacity()),
   ),
   _=>std::mem::size_of::<Self>(),
  }
 }
}
impl WaitEvent{
 fn reply_bytes(&self)->usize{
  match self{
   Self::Rpc(bytes)=>bytes.len(),
   Self::LocalReply(LocalReply::I64(_)|LocalReply::U64(_))=>8,
   Self::LocalReply(LocalReply::Bool(_))=>1,
   Self::Packet4(reply)=>reply.retained_bytes(),
   _=>0,
  }
 }
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum WaitError{
 InvalidCapacity,Full,Closed,DuplicateSource,UnknownSource,
 UnknownTicket,AlreadySignalled,PayloadTooLarge,SequenceExhausted,
 WrongImage,CallbackFailed,BufferFull,
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Wake{Scheduled,Deferred}
#[derive(Clone,Copy,Debug,Default,PartialEq,Eq)]
pub struct WaitStats{
 pub registered:usize,pub pending:usize,pub ready:usize,
 /// Number of armed deadlines and clock timers. Equal deadlines may share a heap head.
 pub deadline_entries:usize,pub closed:bool,
 pub reply_bytes:usize,pub reply_budget:usize,
}
pub struct WaitDelivery{
 pub ticket:WaitTicket,pub source:WaitSource,pub event:WaitEvent,
 /// Carry the original code pin through event consumption.
 pub code:Arc<CodeImage>,
}
pub(crate) struct ImageRebind<'a>{state:MutexGuard<'a,State>,updates:Vec<(WaitTicket,Arc<CodeImage>)>}
impl ImageRebind<'_>{pub(crate) fn apply(&mut self){for(ticket,image)in &self.updates{self.state.entries.get_mut(ticket).unwrap().code=Arc::clone(image);}}}
enum Phase{Pending,Ready{event:WaitEvent,notified:bool}}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
enum RpcEffectPhase{Unclaimed,Claimed,Submitting}
struct Registration{
 source:WaitSource,code:Arc<CodeImage>,
 runnable:Arc<dyn Runnable>,deadline:Option<Instant>,
 wheel_handle:Option<TimerHandle>,deadline_wins:bool,
 phase:Phase,
 rpc_effect:RpcEffectPhase,
}
// Timer IDs are u64. A separate index avoids widening every timer key to the
// alignment and size of the RPC variant (u128).
#[derive(Default)]
struct Sources {
 timers: HashMap<u64,WaitTicket>,
 other: HashMap<WaitSource,WaitTicket>,
}
impl Sources {
 fn get(&self, source: &WaitSource) -> Option<&WaitTicket> {
  match source { WaitSource::Timer(id) => self.timers.get(id), _ => self.other.get(source) }
 }
 fn insert(&mut self, source: WaitSource, ticket: WaitTicket) {
  match source { WaitSource::Timer(id) => self.timers.insert(id,ticket), _ => self.other.insert(source,ticket) };
 }
 fn remove(&mut self, source: &WaitSource) {
  fn remove<K: std::hash::Hash + Eq>(map: &mut HashMap<K,WaitTicket>, key: &K) {
   map.remove(key);
   if map.len() <= 1024 && map.capacity() >= 65_536 { map.shrink_to_fit(); }
  }
  match source { WaitSource::Timer(id) => remove(&mut self.timers,id), _ => remove(&mut self.other,source) }
 }
}
struct State{
 next:u64,
 entries:Registrations,
 sources:Sources,
 ready:usize,
 wheel:TimingWheel<NonZeroU64>,
 clock_armed_until:Option<Instant>,
 reply_bytes:usize,
 closed:bool,
}
#[derive(Default)]
pub(crate) struct Sweep {
 fired: Vec<NonZeroU64>,
 jobs: Vec<Arc<dyn Runnable>>,
}
impl State{
 fn compact_timers(&mut self) {
  self.wheel.compact_if_sparse(|id, handle| {
   self.entries.get_mut(&WaitTicket(id.get())).expect("live timer registration").wheel_handle=Some(handle);
  });
 }
 fn remove(&mut self, ticket: WaitTicket) -> Option<Registration> {
  let mut entry = self.entries.remove(ticket)?;
  Self::disarm_entry(&mut self.wheel,&mut entry);
  self.sources.remove(&entry.source);
  if let Phase::Ready{event,..}=&entry.phase {
   self.ready-=1;
   self.reply_bytes-=event.reply_bytes();
  }
  self.compact_timers();
  Some(entry)
 }
 #[inline]
 fn disarm_entry(wheel:&mut TimingWheel<NonZeroU64>,entry:&mut Registration){
  if let Some(h)=entry.wheel_handle.take(){wheel.remove(h);}
 }
 #[inline]
 fn mark_ready(&mut self,ticket:WaitTicket,event:WaitEvent){
  if let Some(entry)=self.entries.get_mut(&ticket){
   Self::disarm_entry(&mut self.wheel,entry);
   self.ready += 1;
   entry.phase=Phase::Ready{event,notified:false};
   self.compact_timers();
  }
 }
}
pub struct WaitRegistry{
 scheduler:SchedulerHandle,capacity:usize,
 reply_budget:usize,state:Mutex<State>,pub(crate) clock:Arc<crate::wait_timer::Clock>,
}
impl Drop for WaitRegistry { fn drop(&mut self) { self.clock.notify(false); } }
impl WaitRegistry{
 pub(crate) fn prepare_image_rebind(&self,updates:Vec<(WaitTicket,Arc<CodeImage>,Arc<CodeImage>)>)->Result<ImageRebind<'_>,WaitError>{
  let state=lock(&self.state);if state.closed{return Err(WaitError::Closed);}
  for(ticket,old,_)in &updates{let entry=state.entries.get(ticket).ok_or(WaitError::UnknownTicket)?;if matches!(entry.source,WaitSource::Io(_))||!Arc::ptr_eq(&entry.code,old){return Err(WaitError::WrongImage);}}
  Ok(ImageRebind{state,updates:updates.into_iter().map(|(ticket,_,next)|(ticket,next)).collect()})
 }
 pub fn new(scheduler:SchedulerHandle,capacity:usize)->Result<Self,WaitError>{
  Self::with_reply_budget(scheduler,capacity,DEFAULT_READY_BYTES)
 }
 /// The aggregate cap covers ALL retained RPC completions, not only
 /// individual payloads. A task that has not consumed its completion
 /// cannot grow an unbounded backlog of large immutable replies.
 pub fn with_reply_budget(
  scheduler:SchedulerHandle,capacity:usize,reply_budget:usize
 )->Result<Self,WaitError>{
  if capacity==0||capacity>MAX_CAPACITY||
     reply_budget==0||reply_budget>MAX_READY_BYTES{
   return Err(WaitError::InvalidCapacity);
  }
  Ok(Self{scheduler,capacity,reply_budget,clock:Arc::default(),state:Mutex::new(State{
   next:1,entries:Registrations::default(),sources:Sources::default(),ready:0,
   wheel:TimingWheel::new(),clock_armed_until:None,reply_bytes:0,closed:false,
  })})
 }
 /// Schedule the initial slice using the SAME scheduler as subsequent
 /// wakeups. The caller must provide its own single-admission token.
 pub fn enqueue_initial(&self,task:Arc<dyn Runnable>)->bool{
  self.scheduler.enqueue(task)
 }
 pub fn register(
  &self,source:WaitSource,code:Arc<CodeImage>,
  runnable:Arc<dyn Runnable>,deadline:Option<Instant>
 )->Result<WaitTicket,WaitError>{
  self.register_at(source,code,runnable,deadline,None)
 }
 fn register_at(
  &self,source:WaitSource,code:Arc<CodeImage>,runnable:Arc<dyn Runnable>,
  deadline:Option<Instant>,timer_at:Option<Instant>
 )->Result<WaitTicket,WaitError>{
  let mut s=lock(&self.state);
  if s.closed{return Err(WaitError::Closed);}
  if s.sources.get(&source).is_some(){return Err(WaitError::DuplicateSource);}
  if s.entries.len()>=self.capacity{return Err(WaitError::Full);}
  let ticket=WaitTicket(s.next);
  s.next=s.next.checked_add(1).ok_or(WaitError::SequenceExhausted)?;
  s.sources.insert(source,ticket);
  // AUD-02: Register a single effective timer node for min(timer_at, deadline).
  // Earliest instant wins deterministically (even under delayed sweep in the same ms slot);
  // exact ties resolve to Deadline.
  let effective=match (deadline,timer_at){
   (Some(d),Some(t))=>if d<=t{Some((d,true))}else{Some((t,false))},
   (Some(d),None)=>Some((d,true)),
   (None,Some(t))=>Some((t,false)),
   (None,None)=>None,
  };
  let mut wake_clock=false;
  let wheel_handle=effective.map(|(at,_)|{
   let earlier = s.clock_armed_until.is_none_or(|armed| at < armed);
   let handle = s.wheel.insert(at,NonZeroU64::new(ticket.0).expect("nonzero wait ticket"));
   if earlier { s.clock_armed_until = Some(at); wake_clock = true; }
   handle
  });
  s.entries.insert(ticket,Registration{
   source,code,runnable,deadline,wheel_handle,deadline_wins:effective.is_some_and(|(_,is_deadline)|is_deadline),
   phase:Phase::Pending,rpc_effect:RpcEffectPhase::Unclaimed,
  });
  drop(s);
  if wake_clock { self.clock.notify(false); }
  Ok(ticket)
 }
 /// Register a clock-driven timer. A deadline at the same instant wins.
 pub fn register_timer(
  &self,id:u64,code:Arc<CodeImage>,runnable:Arc<dyn Runnable>,
  at:Instant,deadline:Option<Instant>
 )->Result<WaitTicket,WaitError>{
  self.register_at(WaitSource::Timer(id),code,runnable,deadline,Some(at))
 }
 /// Retire an owner's wait without enqueueing work. Drop code/task pins
 /// outside the registry lock. Exact tickets cannot affect replacement waits.
 pub fn discard(&self,ticket:WaitTicket)->bool{
  let removed=lock(&self.state).remove(ticket);
  removed.is_some()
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
   let existing=s.entries.get(&ticket).ok_or(WaitError::UnknownTicket)?;
   if !matches!(&existing.phase,Phase::Pending){
    return Err(WaitError::AlreadySignalled);
   }
   let incoming=event.reply_bytes();
   let updated=s.reply_bytes.checked_add(incoming)
    .ok_or(WaitError::BufferFull)?;
   if updated>self.reply_budget{return Err(WaitError::BufferFull);}
   s.mark_ready(ticket,event);
   s.reply_bytes=updated;
  }
  self.schedule(ticket)
 }
 /// Unpinned completion shortcut; use only after the OS has ACKed
 /// the operation and the caller already owns/verified its image pin.
 /// Native OperationTable consumers should prefer complete_confirmed_io.
 pub fn complete_io(&self,op:OpToken,result:IoResult)->Result<Wake,WaitError>{
  self.signal(self.ticket_for(WaitSource::Io(op))?,WaitEvent::Io(result))
 }
 /// Consume a kernel-confirmed operation outcome while retaining its
 /// original native callback pin during the entire wake operation.
 /// Exact CodeImage version AND release ID must match the waiting task.
 /// Cancellation of a submitted operation is acknowledged only after
 /// the OS confirms its buffer is no longer in use.
 pub fn complete_confirmed_io(
  &self,op:OpToken,confirmed:ConfirmedCompletion
 )->Result<Wake,WaitError>{
  let ticket=self.ticket_for(WaitSource::Io(op))?;
  {
   let state=lock(&self.state);
   let entry=state.entries.get(&ticket).ok_or(WaitError::UnknownTicket)?;
   if entry.code.version!=confirmed.image_version()||
      entry.code.release_id!=confirmed.image_release_id(){
    return Err(WaitError::WrongImage);
   }
  }
  let guarded=confirmed.dispatch(|outcome|{
   let event=if outcome.cancel_requested{
    WaitEvent::Cancelled
   }else{
    WaitEvent::Io(outcome.result)
   };
   self.signal(ticket,event)
  }).map_err(|_|WaitError::CallbackFailed)?;
  *guarded.get()
 }
 /// Nonblocking reactor completion dispatch. Claims ONLY OS-finally-
 /// acknowledged events from OperationTable; it does not poll kernel
 /// state, wait for IOCP/epoll, or execute guest code on this thread.
 /// The caller sees a result for every claimed token, including
 /// unregistered/stale/wrong-release completions. A per-turn limit
 /// prevents one busy socket from starving other reactor work.
 pub fn drain_confirmed_io(
  &self,operations:&OperationTable,max:usize
 )->Vec<(OpToken,Result<Wake,WaitError>)>{
  let mut delivered=Vec::new();
  for _ in 0..max.min(4096){
   let Some((token,completion))=operations.try_take_ready_async() else{
    break;
   };
   delivered.push((token,self.complete_confirmed_io(token,completion)));
  }
  delivered
 }
 /// Ownership-preserving RPC completion admission. On backpressure,
 /// stale correlation or invalid payload, return the ORIGINAL payload
 /// so the network/EffectExecutor layer can retry without reissuing
 /// the already-performed effect or copying its result.
 pub fn try_complete_rpc_owned(
  &self,id:u128,data:Vec<u8>
 )->Result<Wake,(WaitError,Vec<u8>)>{
  self.complete_rpc_checked(None,id,data)
 }
 /// For sources whose Host retained the original WaitTicket, require
 /// BOTH the correlation ID and the exact registration generation.
 /// This prevents a delayed completion from an older locally reused
 /// correlation from satisfying a newly registered wait.
 pub fn try_complete_rpc_ticket_owned(
  &self,ticket:WaitTicket,id:u128,data:Vec<u8>
 )->Result<Wake,(WaitError,Vec<u8>)>{
  self.complete_rpc_checked(Some(ticket),id,data)
 }
 fn complete_rpc_checked(
  &self,expected_ticket:Option<WaitTicket>,id:u128,data:Vec<u8>
 )->Result<Wake,(WaitError,Vec<u8>)>{
  self.complete_rpc_event(expected_ticket,id,WaitEvent::Rpc(data)).map_err(|(error,event)|{
   let WaitEvent::Rpc(data)=event else{unreachable!("RPC completion returned a different event");};
   (error,data)
  })
 }
 pub(crate) fn complete_rpc_event(
  &self,expected_ticket:Option<WaitTicket>,id:u128,event:WaitEvent
 )->Result<Wake,(WaitError,WaitEvent)>{
  debug_assert!(matches!(event,WaitEvent::Rpc(_)|WaitEvent::LocalReply(_)|WaitEvent::Packet4(_)));
  let bytes=event.reply_bytes();
  if bytes>MAX_RPC_BYTES{
   return Err((WaitError::PayloadTooLarge,event));
  }
  // Resolve the correlation and commit the reply under the SAME lock.
  // Resolving a ticket under a separate lock can race with removal and
  // re-registration of the same source, even when the old ticket was valid.
  let ticket={
   let mut state=lock(&self.state);
   let Some(&ticket)=state.sources.get(&WaitSource::Rpc(id)) else{
    return Err((WaitError::UnknownSource,event));
   };
   if expected_ticket.is_some_and(|expected|expected!=ticket){
    return Err((WaitError::UnknownTicket,event));
   }
   let Some(existing)=state.entries.get(&ticket) else{
    return Err((WaitError::UnknownTicket,event));
   };
   if !matches!(&existing.phase,Phase::Pending){
    return Err((WaitError::AlreadySignalled,event));
   }
   if existing.deadline.is_some_and(|deadline| Instant::now()>=deadline){
    state.mark_ready(ticket,WaitEvent::Deadline);
    drop(state);
    let _=self.schedule(ticket);
    return Err((WaitError::AlreadySignalled,event));
   }
   let Some(updated)=state.reply_bytes.checked_add(bytes) else{
    return Err((WaitError::BufferFull,event));
   };
   if updated>self.reply_budget{return Err((WaitError::BufferFull,event));}
   state.mark_ready(ticket,event);
   state.reply_bytes=updated;
   let task=if let Some(entry)=state.entries.get_mut(&ticket){
    if let Phase::Ready{notified,..}=&mut entry.phase{*notified=true;}
    Some(Arc::clone(&entry.runnable))
   }else{None};
   (ticket,task)
  };
  let (ticket,task)=ticket;
  let Some(task)=task else{return Ok(Wake::Scheduled);};
  if self.scheduler.enqueue(task){return Ok(Wake::Scheduled);}
  let mut s=lock(&self.state);
  if let Some(e)=s.entries.get_mut(&ticket){
   if let Phase::Ready{notified,..}=&mut e.phase{*notified=false;}
  }
  Ok(Wake::Deferred)
 }
 /// Compatibility API; callers requiring lossless backpressure should
 /// use try_complete_rpc_owned instead so they retain rejected bytes.
 pub fn complete_rpc(&self,id:u128,data:Vec<u8>)->Result<Wake,WaitError>{
  self.try_complete_rpc_owned(id,data).map_err(|(error,_)|error)
 }
 pub(crate) fn fail_rpc(&self,ticket:WaitTicket,id:u128,fault:crate::Fault)->Result<Wake,WaitError>{
  {
   let mut state=lock(&self.state);
   let event={
    let entry=state.entries.get(&ticket).ok_or(WaitError::UnknownTicket)?;
    if entry.source!=WaitSource::Rpc(id){return Err(WaitError::UnknownSource);}
    if !matches!(&entry.phase,Phase::Pending){return Err(WaitError::AlreadySignalled);}
    if entry.deadline.is_some_and(|at|Instant::now()>=at){WaitEvent::Deadline}else{WaitEvent::Failed(fault)}
   };
   state.mark_ready(ticket,event);
  }
  self.schedule(ticket)
 }
 pub fn fire_timer(&self,id:u64)->Result<Wake,WaitError>{
  self.signal(self.ticket_for(WaitSource::Timer(id))?,WaitEvent::Timer)
 }
 /// First signal wins, including cancellation and I/O completion.
 /// Cancelling a registry wait does not release in-flight kernel I/O.
 pub fn cancel(&self,ticket:WaitTicket)->Result<Wake,WaitError>{
  self.signal(ticket,WaitEvent::Cancelled)
 }
 /// Host cleanup must preserve an already-elapsed deadline even if the
 /// clock driver has not processed it yet.
 pub(crate) fn cancel_or_expire(&self,ticket:WaitTicket)->Result<Wake,WaitError>{
  {
   let mut state=lock(&self.state);
   let event={
    let entry=state.entries.get(&ticket).ok_or(WaitError::UnknownTicket)?;
    if !matches!(&entry.phase,Phase::Pending){return Err(WaitError::AlreadySignalled);}
    if entry.deadline.is_some_and(|at|Instant::now()>=at){WaitEvent::Deadline}else{WaitEvent::Cancelled}
   };
   state.mark_ready(ticket,event);
  }
  self.schedule(ticket)
 }
 pub fn retry_wake(&self,ticket:WaitTicket)->Result<Wake,WaitError>{
  self.schedule(ticket)
 }
 /// One-time source-level RPC effect handoff admission.
 /// The exact ticket, correlation ID, pending state and wall-clock deadline
 /// are checked under the registry lock. At most one consumer can claim.
 /// This is the linearization point for handing an *intent* to the host;
 /// it is NOT proof that a remote side effect has been transmitted, nor
 /// does it make a subsequent cancellation revoke an already-owned intent.
 pub fn claim_rpc_effect(&self,ticket:WaitTicket,id:u128)->bool{
  let mut state=lock(&self.state);
  let Some(entry)=state.entries.get_mut(&ticket) else{return false;};
  if entry.source!=WaitSource::Rpc(id) ||
     !matches!(&entry.phase,Phase::Pending) ||
     entry.rpc_effect!=RpcEffectPhase::Unclaimed ||
     entry.deadline.is_some_and(|at|Instant::now()>=at){
   return false;
  }
  entry.rpc_effect=RpcEffectPhase::Claimed;
  true
 }
 /// Begin transport submission for a previously handed-off RPC intent.
 /// This is the last registry-side admission gate before the Host attempts
 /// a write; only the exact Claimed ticket can enter Submitting once.
 /// The Host must call it immediately before initiating I/O, and treat an
 /// accepted submission as potentially externally executed even if a
 /// later cancellation wins or the transport reports an uncertain error.
 pub fn begin_rpc_effect_submission(&self,ticket:WaitTicket,id:u128)->bool{
  let mut state=lock(&self.state);
  let Some(entry)=state.entries.get_mut(&ticket) else{return false;};
  if entry.source!=WaitSource::Rpc(id) ||
     !matches!(&entry.phase,Phase::Pending) ||
     entry.rpc_effect!=RpcEffectPhase::Claimed ||
     entry.deadline.is_some_and(|at|Instant::now()>=at){
   return false;
  }
  entry.rpc_effect=RpcEffectPhase::Submitting;
  true
 }
 /// Cancel an intent that was handed off but has NOT entered transport
 /// submission. Claims and cancellation share the registry mutex, so
 /// exactly one transition wins. The caller must discard the unsent intent.
 /// Once Submitting, this returns false: remote execution is uncertain.
 pub fn cancel_unsubmitted_rpc_effect(&self,ticket:WaitTicket,id:u128)->bool{
  {
   let mut state=lock(&self.state);
   let event={
    let Some(entry)=state.entries.get(&ticket) else{return false;};
    if entry.source!=WaitSource::Rpc(id) ||
       !matches!(&entry.phase,Phase::Pending) ||
       entry.rpc_effect!=RpcEffectPhase::Claimed{
     return false;
    }
    if entry.deadline.is_some_and(|at|Instant::now()>=at){WaitEvent::Deadline}else{WaitEvent::Cancelled}
   };
   state.mark_ready(ticket,event);
  }
  let _=self.schedule(ticket);
  true
 }
 /// Query whether a ticket is still eligible for first effect
 /// submission. A timeout, cancellation or reply that has already
 /// won the registry race must not cause a late Host send.
 pub fn is_pending(&self,ticket:WaitTicket)->bool{
  let state=lock(&self.state);
  matches!(state.entries.get(&ticket),
   Some(Registration{phase:Phase::Pending,deadline,..})
    if deadline.is_none_or(|at| Instant::now()<at))
 }
 pub(crate) fn deadline(&self,ticket:WaitTicket)->Option<Instant>{lock(&self.state).entries.get(&ticket).and_then(|entry|entry.deadline)}
 #[allow(dead_code)]
 pub(crate) fn next_due(&self)->Option<Instant>{
  lock(&self.state).wheel.next_due()
 }
 pub(crate) fn next_due_and_arm(&self,next_poll:Option<Instant>)->Option<Instant>{
  let mut state=lock(&self.state);
  let due=state.wheel.next_due();
  state.clock_armed_until=due.into_iter().chain(next_poll).min();
  due
 }
 /// Expire at most `limit` due timing-wheel entries in one bounded sweep;
 /// return the number of waits transitioned.
 pub fn expire_due(&self,now:Instant,limit:usize)->usize{
  self.expire_batch(now, limit, &mut Sweep::default())
 }
 pub(crate) fn expire_batch(&self, now:Instant, limit:usize, sweep:&mut Sweep)->usize {
  sweep.fired.clear();
  {
   let mut state=lock(&self.state);
   state.wheel.expire_due(now,limit,&mut sweep.fired);
   for id in &sweep.fired {
    let entry=state.entries.get_mut(&WaitTicket(id.get())).expect("armed timer has a registration");
    debug_assert!(matches!(entry.phase,Phase::Pending));
    entry.wheel_handle=None;
    let event=if entry.deadline_wins { WaitEvent::Deadline } else { WaitEvent::Timer };
    entry.phase=Phase::Ready{event,notified:true};
    sweep.jobs.push(Arc::clone(&entry.runnable));
   }
   state.ready+=sweep.fired.len();
   state.compact_timers();
  }
  let count=sweep.fired.len();
  if !self.scheduler.enqueue_batch(&mut sweep.jobs) {
   {
    let mut state=lock(&self.state);
    for id in &sweep.fired {
     if let Some(Registration{phase:Phase::Ready{notified,..},..})=state.entries.get_mut(&WaitTicket(id.get())) {
      *notified=false;
     }
    }
   }
   sweep.jobs.clear();
  }
  count
 }
 /// Remove a signalled wait and transfer its CodeImage pin to caller.
 /// The task itself must independently hold any native code pin it uses.
 pub fn take_ready(&self,ticket:WaitTicket)->Option<WaitDelivery>{
  let entry={
   let mut s=lock(&self.state);
   if !matches!(&s.entries.get(&ticket)?.phase,Phase::Ready{..}){
    return None;
   }
   s.remove(ticket)?
  };
  let Registration{source,code,phase,..}=entry;
  let Phase::Ready{event,..}=phase else{unreachable!()};
  Some(WaitDelivery{ticket,source,event,code})
 }
 /// Notify pending waits of shutdown without erasing completed events.
 /// Atomically seal registration AND cancel every still-pending wait.
 /// A reply cannot win after this method seals the registry, because
 /// close and reply admission update the same state under one mutex.
 /// Scheduler notification happens outside that mutex.
 pub fn close(&self)->usize{
  let ids={
   let mut s=lock(&self.state);
   if s.closed{return 0;}
   s.closed=true;
   // Closure makes every pending wait Ready below. Clear the wheel immediately.
   s.wheel.clear();
   let mut ids=Vec::new();
   for (id,entry) in s.entries.iter_mut(){
    entry.wheel_handle=None;
    if matches!(&entry.phase,Phase::Pending){
     entry.phase=Phase::Ready{event:WaitEvent::Cancelled,notified:false};
     ids.push(id);
    }
   }
   s.ready=s.entries.len();
   ids
  };
  let transitioned=ids.len();
  for id in ids{
   // A failed enqueue retains the cancelled Ready event for retry.
   let _=self.schedule(id);
  }
  transitioned
 }
 pub fn stats(&self)->WaitStats{
  self.stats_locked(&lock(&self.state))
 }
 pub fn try_stats(&self)->Option<WaitStats>{Some(self.stats_locked(&*self.state.try_lock().ok()?))}
 fn stats_locked(&self,s:&State)->WaitStats{
  WaitStats{
   registered:s.entries.len(),pending:s.entries.len()-s.ready,ready:s.ready,
   deadline_entries:s.wheel.len(),closed:s.closed,
   reply_bytes:s.reply_bytes,reply_budget:self.reply_budget,
  }
 }
}


#[cfg(test)]
mod tests{
 use super::*;
 use std::sync::atomic::{AtomicUsize,Ordering};
 use std::thread;
 use std::time::Duration;
 use cel_scheduler::Scheduler;
 struct CountJob(AtomicUsize);
 impl CountJob{
  fn new()->Arc<Self>{Arc::new(Self(AtomicUsize::new(0)))}
  fn count(&self)->usize{self.0.load(Ordering::Acquire)}
 }
 impl Runnable for CountJob{
  fn run(&self,_budget:usize)->bool{
   self.0.fetch_add(1,Ordering::AcqRel);
   false
  }
 }
 fn image()->Arc<CodeImage>{
  Arc::new(CodeImage::new(77,[77;32],1,()))
 }
 fn wait_count(job:&CountJob,expected:usize){
  let end=Instant::now()+Duration::from_secs(5);
  while job.count()<expected{
   assert!(Instant::now()<end,"scheduler did not dispatch signal");
   thread::yield_now();
  }
 }

 #[test]
 fn clock_requests_during_poll_are_retained_and_idle_work_stops() {
  use std::sync::mpsc;
  let mut scheduler=Scheduler::new(1,1);
  let registry=Arc::new(WaitRegistry::new(scheduler.handle(),1).unwrap());
  let (tx,rx)=mpsc::channel();
  let (resume_tx,resume_rx)=mpsc::channel();
  let mut clock=crate::wait_timer::TimerDriver::start_with_poll(&registry,Duration::from_millis(2),1,move||{
    tx.send(()).unwrap();
    resume_rx.recv_timeout(Duration::from_secs(2)).unwrap();
    false
  }).unwrap();
  rx.recv_timeout(Duration::from_secs(2)).unwrap();
  registry.clock.notify(true);
  resume_tx.send(()).unwrap();
  rx.recv_timeout(Duration::from_secs(2)).unwrap();
  resume_tx.send(()).unwrap();
  assert!(rx.recv_timeout(Duration::from_millis(45)).is_err());
  let weak=Arc::downgrade(&registry);
  drop(registry);
  let limit=Instant::now()+Duration::from_secs(1);
  while weak.upgrade().is_some(){assert!(Instant::now()<limit);thread::yield_now();}
  clock.stop();
  scheduler.shutdown();
 }

 #[test]
 fn concurrent_timer_sweep_and_cancellation_publish_one_event_per_ticket() {
  use std::sync::Barrier;
  const N:usize=8192;
  let mut scheduler=Scheduler::new(2,64);
  let registry=WaitRegistry::new(scheduler.handle(),N).unwrap();
  let now=Instant::now();
  let code=image();
  let jobs:Vec<_>=(0..N).map(|_|CountJob::new()).collect();
  let tickets:Vec<_>=jobs.iter().enumerate().map(|(i,job)|
    registry.register_timer(i as u64,code.clone(),job.clone(),now,None).unwrap()).collect();
  let barrier=Barrier::new(5);
  let winners=thread::scope(|scope|{
   let mut cancels=Vec::new();
   for group in tickets.chunks(N/4) {
    let (registry,barrier)=(&registry,&barrier);
    cancels.push(scope.spawn(move || {
     barrier.wait();
     group.iter().map(|ticket|registry.cancel(*ticket).is_ok()).collect::<Vec<_>>()
    }));
   }
   barrier.wait();
   while registry.expire_due(now,31)>0 {}
   cancels.into_iter().flat_map(|t|t.join().unwrap()).collect::<Vec<_>>()
  });
  assert_eq!(registry.stats().ready,N);
  let timeout=Instant::now()+Duration::from_secs(5);
  while jobs.iter().any(|j|j.count()==0) { assert!(Instant::now()<timeout);thread::yield_now(); }
  for ((ticket,cancelled),job) in tickets.into_iter().zip(winners).zip(jobs) {
   assert_eq!(registry.take_ready(ticket).unwrap().event,if cancelled{WaitEvent::Cancelled}else{WaitEvent::Timer});
   assert!(registry.take_ready(ticket).is_none());
   assert_eq!(job.count(),1);
  }
  assert_eq!(registry.stats().ready,0);
  assert_eq!(registry.stats().deadline_entries,0);
  scheduler.shutdown();
 }

 #[test]
 fn stopped_scheduler_leaves_entire_expiry_batch_ready() {
  let mut scheduler=Scheduler::new(1,1);
  let registry=WaitRegistry::new(scheduler.handle(),70).unwrap();
  let now=Instant::now();
  let tickets:Vec<_>=(0..70).map(|id|registry.register_timer(id,image(),CountJob::new(),now,None).unwrap()).collect();
  scheduler.shutdown();
  assert_eq!(registry.expire_due(now,70),70);
  for ticket in tickets {
   assert_eq!(registry.retry_wake(ticket),Ok(Wake::Deferred));
   assert_eq!(registry.take_ready(ticket).unwrap().event,WaitEvent::Timer);
  }
 }

 #[test]
 fn inserting_an_earlier_deadline_wakes_the_clock() {
  let mut scheduler=Scheduler::new(1,1);
  let registry=Arc::new(WaitRegistry::new(scheduler.handle(),4).unwrap());
  let mut clock=crate::wait_timer::TimerDriver::start(&registry,Duration::from_secs(1),4).unwrap();
  let job=CountJob::new();
  registry.register_timer(1,image(),job.clone(),Instant::now()+Duration::from_secs(5),None).unwrap();
  std::thread::sleep(Duration::from_millis(20));
  let due=Instant::now()+Duration::from_millis(5);
  registry.register_timer(2,image(),job.clone(),due,None).unwrap();
  let until=Instant::now()+Duration::from_millis(600);
  while job.0.load(Ordering::Acquire)==0 && Instant::now()<until {std::thread::sleep(Duration::from_millis(1));}
  assert_eq!(job.0.load(Ordering::Acquire),1);
  clock.stop();
  scheduler.shutdown();
 }
 #[test]
 fn io_completion_wakes_once_and_rejects_stale_generation(){
  let mut scheduler=Scheduler::new(2,4);
  let registry=WaitRegistry::new(scheduler.handle(),4).unwrap();
  let code=image();
  let job=CountJob::new();
  let source=WaitSource::Io(OpToken{slot:5,generation:17});
  let runnable:Arc<dyn Runnable>=job.clone();
  let ticket=registry.register(source,Arc::clone(&code),runnable,None).unwrap();
  assert_eq!(registry.stats().pending,1);
  assert_eq!(registry.complete_io(OpToken{slot:5,generation:16},IoResult::Bytes(8)),
   Err(WaitError::UnknownSource));
  assert_eq!(registry.complete_io(OpToken{slot:5,generation:17},IoResult::Bytes(8)),
   Ok(Wake::Scheduled));
  wait_count(&job,1);
  assert_eq!(registry.complete_io(OpToken{slot:5,generation:17},IoResult::Bytes(9)),
   Err(WaitError::AlreadySignalled));
  let delivered=registry.take_ready(ticket).unwrap();
  assert_eq!(delivered.source,source);
  assert_eq!(delivered.event,WaitEvent::Io(IoResult::Bytes(8)));
  assert_eq!(delivered.code.version,77);
  assert!(registry.take_ready(ticket).is_none());
  assert_eq!(registry.stats().registered,0);
  assert_eq!(job.count(),1);
  scheduler.shutdown();
 }
 #[test]
 fn concurrent_reply_and_cancel_wins_once_without_double_enqueue(){
  let mut scheduler=Scheduler::new(2,1);
  let registry=Arc::new(WaitRegistry::new(scheduler.handle(),4).unwrap());
  let job=CountJob::new();
  let ticket=registry.register(WaitSource::Rpc(43),image(),job.clone(),None)
   .unwrap();
  let a=Arc::clone(&registry);
  let b=Arc::clone(&registry);
  let one=thread::spawn(move||a.complete_rpc(43,vec![1,2,3]));
  let two=thread::spawn(move||b.cancel(ticket));
  let x=one.join().unwrap();let y=two.join().unwrap();
  assert!(matches!(x,Ok(Wake::Scheduled)|Err(WaitError::AlreadySignalled)));
  assert!(matches!(y,Ok(Wake::Scheduled)|Err(WaitError::AlreadySignalled)));
  assert_eq!(x.is_ok() as usize+y.is_ok() as usize,1);
  wait_count(&job,1);
  let event=registry.take_ready(ticket).unwrap().event;
  assert!(matches!(event,WaitEvent::Cancelled|WaitEvent::Rpc(_)));
  assert_eq!(job.count(),1);
  scheduler.shutdown();
 }
 #[test]
 fn deadline_expiry_is_bounded_and_stale_timer_does_not_override_io(){
  let mut scheduler=Scheduler::new(1,2);
  let registry=WaitRegistry::new(scheduler.handle(),4).unwrap();
  let job=CountJob::new();
  let now=Instant::now();
  let mut ids=Vec::new();
  for i in 0..3u64{
   ids.push(registry.register(WaitSource::Timer(100+i),
    image(),job.clone(),Some(now)).unwrap());
  }
  assert_eq!(registry.expire_due(now,1),1);
  assert_eq!(registry.stats().ready,1);
  assert_eq!(registry.expire_due(now,1),1);
  assert_eq!(registry.expire_due(now,1),1);
  assert_eq!(registry.expire_due(now,1),0);
  wait_count(&job,3);
  for id in ids{
   assert_eq!(registry.take_ready(id).unwrap().event,WaitEvent::Deadline);
  }
  assert_eq!(registry.stats().registered,0);
  scheduler.shutdown();
 }
 #[test]
 fn scheduler_shutdown_defers_delivery_without_losing_event_or_pin(){
  let mut scheduler=Scheduler::new(1,1);
  let registry=WaitRegistry::new(scheduler.handle(),2).unwrap();
  let code=image();
  let job=CountJob::new();
  let ticket=registry.register(WaitSource::Rpc(u128::MAX),
   Arc::clone(&code),job.clone(),None).unwrap();
  assert!(Arc::strong_count(&code)>=2);
  scheduler.shutdown();
  assert_eq!(registry.complete_rpc(u128::MAX,vec![5,6]),
   Ok(Wake::Deferred));
  assert_eq!(registry.retry_wake(ticket),Ok(Wake::Deferred));
  assert_eq!(registry.stats().ready,1);
  let delivery=registry.take_ready(ticket).unwrap();
  assert_eq!(delivery.event,WaitEvent::Rpc(vec![5,6]));
  assert_eq!(delivery.code.release_id,[77;32]);
  assert_eq!(job.count(),0);
  drop(delivery);
  assert_eq!(Arc::strong_count(&code),1);
 }
 #[test]
 fn capacity_and_source_namespace_are_strict_but_ids_never_reuse(){
  let mut scheduler=Scheduler::new(1,1);
  let registry=WaitRegistry::new(scheduler.handle(),1).unwrap();
  let job=CountJob::new();
  let first=registry.register(WaitSource::Timer(10),image(),job.clone(),None)
   .unwrap();
  assert_eq!(registry.register(WaitSource::Timer(10),image(),job.clone(),None),
   Err(WaitError::DuplicateSource));
  assert_eq!(registry.register(WaitSource::Timer(11),image(),job.clone(),None),
   Err(WaitError::Full));
  registry.fire_timer(10).unwrap();
  wait_count(&job,1);
  registry.take_ready(first).unwrap();
  let second=registry.register(WaitSource::Timer(10),image(),job.clone(),None)
   .unwrap();
  assert!(second.0>first.0);
  assert_eq!(registry.cancel(second),Ok(Wake::Scheduled));
  wait_count(&job,2);
  assert_eq!(registry.take_ready(second).unwrap().event,WaitEvent::Cancelled);
  scheduler.shutdown();
 }
 #[test]
 fn close_cancels_only_pending_and_blocks_new_admission(){
  let mut scheduler=Scheduler::new(1,1);
  let registry=WaitRegistry::new(scheduler.handle(),3).unwrap();
  let job=CountJob::new();
  let t1=registry.register(WaitSource::Rpc(1),image(),job.clone(),Some(Instant::now()+Duration::from_secs(60)))
   .unwrap();
  let t2=registry.register_timer(2,image(),job.clone(),Instant::now()+Duration::from_secs(60),None)
   .unwrap();
  registry.complete_rpc(1,vec![9]).unwrap();
  // Disarming t1 removes its deadline immediately. Only t2 remains.
  assert_eq!(registry.stats().deadline_entries,1);
  assert_eq!(registry.close(),1);
  assert_eq!(registry.stats().deadline_entries,0);
  assert_eq!(registry.close(),0);
  assert_eq!(registry.register(WaitSource::Rpc(3),image(),job.clone(),None),
   Err(WaitError::Closed));
  wait_count(&job,2);
  assert_eq!(registry.take_ready(t1).unwrap().event,WaitEvent::Rpc(vec![9]));
  assert_eq!(registry.take_ready(t2).unwrap().event,WaitEvent::Cancelled);
  assert!(registry.stats().closed);
  scheduler.shutdown();
 }
 #[test]
 fn total_retained_rpc_reply_bytes_are_bounded_across_multiple_waiters(){
  let mut scheduler=Scheduler::new(1,1);
  let registry=WaitRegistry::with_reply_budget(
   scheduler.handle(),4,1024
  ).unwrap();
  let first=CountJob::new();let second=CountJob::new();
  let t1=registry.register(WaitSource::Rpc(1),image(),first.clone(),None)
   .unwrap();
  let t2=registry.register(WaitSource::Rpc(2),image(),second.clone(),None)
   .unwrap();
  assert_eq!(registry.complete_rpc(1,vec![1;800]),Ok(Wake::Scheduled));
  assert_eq!(registry.stats().reply_bytes,800);
  assert_eq!(registry.complete_rpc(2,vec![2;300]),
   Err(WaitError::BufferFull));
  assert_eq!(registry.stats().pending,1);
  assert_eq!(registry.stats().reply_bytes,800);
  wait_count(&first,1);
  assert_eq!(registry.take_ready(t1).unwrap().event,
   WaitEvent::Rpc(vec![1;800]));
  assert_eq!(registry.stats().reply_bytes,0);
  assert_eq!(registry.complete_rpc(2,vec![2;300]),Ok(Wake::Scheduled));
  wait_count(&second,1);
  assert_eq!(registry.take_ready(t2).unwrap().event,
   WaitEvent::Rpc(vec![2;300]));
  assert_eq!(registry.stats().reply_bytes,0);
  assert_eq!(registry.stats().registered,0);
  scheduler.shutdown();
 }
 #[test]
 fn scalar_reply_shares_wire_budget_and_checks_the_ticket(){
  let mut scheduler=Scheduler::new(1,4);
  let registry=WaitRegistry::with_reply_budget(scheduler.handle(),4,8).unwrap();
  let job=CountJob::new();
  let first=registry.register(WaitSource::Rpc(1),image(),job.clone(),None).unwrap();
  let second=registry.register(WaitSource::Rpc(2),image(),job.clone(),None).unwrap();
  let event=WaitEvent::LocalReply(LocalReply::U64(u64::MAX));
  assert_eq!(registry.complete_rpc_event(Some(first),2,event.clone()),Err((WaitError::UnknownTicket,event.clone())));
  assert_eq!(registry.complete_rpc(1,vec![0]),Ok(Wake::Scheduled));
  assert_eq!(registry.complete_rpc_event(Some(second),2,event.clone()),Err((WaitError::BufferFull,event.clone())));
  assert_eq!(registry.take_ready(first).unwrap().event,WaitEvent::Rpc(vec![0]));
  assert_eq!(registry.complete_rpc_event(Some(second),2,event.clone()),Ok(Wake::Scheduled));
  assert_eq!(registry.stats().reply_bytes,8);
  assert_eq!(registry.take_ready(second).unwrap().event,event);
  assert_eq!(registry.stats().reply_bytes,0);
  scheduler.shutdown();
 }
 #[test]
 fn packet4_reply_retains_owned_buffers_across_backpressure() {
  let mut scheduler=Scheduler::new(1,4);
  let frames=vec![vec![5;1024],Vec::new(),vec![7;512]];
  let first_buffer=frames[0].as_ptr();
  let packet=Packet4Reply::Frames(Some(frames));
  let bytes=packet.retained_bytes();
  let registry=WaitRegistry::with_reply_budget(scheduler.handle(),4,bytes).unwrap();
  let job=CountJob::new();
  let wire=registry.register(WaitSource::Rpc(1),image(),job.clone(),None).unwrap();
  let socket=registry.register(WaitSource::Rpc(2),image(),job.clone(),None).unwrap();
  assert_eq!(registry.complete_rpc(1,vec![0]),Ok(Wake::Scheduled));
  let Err((WaitError::BufferFull,event))=registry.complete_rpc_event(Some(socket),2,WaitEvent::Packet4(packet))
  else{panic!("the existing reply must take its share of the budget")};
  registry.take_ready(wire).unwrap();
  assert_eq!(registry.complete_rpc_event(Some(socket),2,event),Ok(Wake::Scheduled));
  assert_eq!(registry.stats().reply_bytes,bytes);
  let WaitEvent::Packet4(Packet4Reply::Frames(Some(frames)))=registry.take_ready(socket).unwrap().event
  else{panic!("expected binary batch")};
  assert_eq!(frames[0].as_ptr(),first_buffer);
  assert_eq!(frames,[vec![5;1024],vec![],vec![7;512]]);
  assert_eq!(registry.stats().reply_bytes,0);
  scheduler.shutdown();
 }
 #[test]
 fn ticket_bound_rpc_reply_rejects_old_generation_without_consuming_bytes(){
  let mut scheduler=Scheduler::new(1,2);
  let registry=WaitRegistry::new(scheduler.handle(),2).unwrap();
  let job=CountJob::new();
  let old=registry.register(WaitSource::Rpc(0x55),image(),job.clone(),None)
   .unwrap();
  registry.cancel(old).unwrap();
  wait_count(&job,1);
  registry.take_ready(old).unwrap();
  let current=registry.register(WaitSource::Rpc(0x55),image(),
   job.clone(),None).unwrap();
  let payload=vec![8,9,10];
  assert_eq!(registry.try_complete_rpc_ticket_owned(old,0x55,payload.clone()),
   Err((WaitError::UnknownTicket,payload.clone())));
  assert!(registry.is_pending(current));
  assert_eq!(registry.stats().reply_bytes,0);
  assert_eq!(registry.try_complete_rpc_ticket_owned(current,0x56,payload.clone()),
   Err((WaitError::UnknownSource,payload.clone())));
  assert_eq!(registry.try_complete_rpc_ticket_owned(current,0x55,payload.clone()),
   Ok(Wake::Scheduled));
  wait_count(&job,2);
  assert_eq!(registry.take_ready(current).unwrap().event,WaitEvent::Rpc(payload));
  scheduler.shutdown();
 }

 #[test]
 fn reused_rpc_source_only_delivers_to_current_registration(){
  let mut scheduler=Scheduler::new(1,2);
  let registry=WaitRegistry::new(scheduler.handle(),2).unwrap();
  let job=CountJob::new();
  let source=WaitSource::Rpc(0x12345);
  let previous=registry.register(source,image(),job.clone(),None).unwrap();
  assert_eq!(registry.cancel(previous),Ok(Wake::Scheduled));
  wait_count(&job,1);
  assert_eq!(registry.take_ready(previous).unwrap().event,
   WaitEvent::Cancelled);
  let current=registry.register(source,image(),job.clone(),None).unwrap();
  assert_ne!(previous,current);
  assert_eq!(registry.try_complete_rpc_owned(0x12345,vec![4,5]),
   Ok(Wake::Scheduled));
  wait_count(&job,2);
  assert_eq!(registry.take_ready(current).unwrap().event,
   WaitEvent::Rpc(vec![4,5]));
  assert!(registry.take_ready(previous).is_none());
  assert_eq!(registry.stats().registered,0);
  scheduler.shutdown();
 }

 #[test]
 fn rpc_submission_gate_is_one_shot_and_cancel_before_submission_wins(){
  let mut scheduler=Scheduler::new(1,2);
  let registry=WaitRegistry::new(scheduler.handle(),2).unwrap();
  let job=CountJob::new();
  let first=registry.register(WaitSource::Rpc(3001),image(),job.clone(),None)
   .unwrap();
  assert!(!registry.begin_rpc_effect_submission(first,3001));
  assert!(registry.claim_rpc_effect(first,3001));
  assert!(!registry.begin_rpc_effect_submission(first,3002));
  assert!(registry.cancel_unsubmitted_rpc_effect(first,3001));
  assert!(!registry.begin_rpc_effect_submission(first,3001));
  wait_count(&job,1);
  assert_eq!(registry.take_ready(first).unwrap().event,WaitEvent::Cancelled);

  let second=registry.register(WaitSource::Rpc(3002),image(),job.clone(),None)
   .unwrap();
  assert!(registry.claim_rpc_effect(second,3002));
  assert!(registry.begin_rpc_effect_submission(second,3002));
  assert!(!registry.begin_rpc_effect_submission(second,3002));
  assert!(!registry.cancel_unsubmitted_rpc_effect(second,3002));
  assert_eq!(registry.complete_rpc(3002,vec![2]),Ok(Wake::Scheduled));
  wait_count(&job,2);
  assert_eq!(registry.take_ready(second).unwrap().event,WaitEvent::Rpc(vec![2]));
  scheduler.shutdown();
 }

 #[test]
 fn deadline_prevents_submission_after_handoff_without_timer_sweep(){
  let mut scheduler=Scheduler::new(1,1);
  let registry=WaitRegistry::new(scheduler.handle(),1).unwrap();
  let job=CountJob::new();
  let ticket=registry.register(WaitSource::Rpc(3003),image(),job.clone(),
   Some(Instant::now()+Duration::from_millis(10))).unwrap();
  assert!(registry.claim_rpc_effect(ticket,3003));
  thread::sleep(Duration::from_millis(20));
  assert!(!registry.begin_rpc_effect_submission(ticket,3003));
  assert_eq!(registry.expire_due(Instant::now(),1),1);
  wait_count(&job,1);
  assert_eq!(registry.take_ready(ticket).unwrap().event,WaitEvent::Deadline);
  scheduler.shutdown();
 }

 #[test]
 fn concurrent_reply_and_close_choose_one_terminal_event(){
  use std::sync::Barrier;
  for round in 0..32u128{
   let mut scheduler=Scheduler::new(1,2);
   let registry=Arc::new(WaitRegistry::new(scheduler.handle(),2).unwrap());
   let job=CountJob::new();
   let id=8000+round;
   let ticket=registry.register(WaitSource::Rpc(id),image(),
    job.clone(),None).unwrap();
   let barrier=Arc::new(Barrier::new(3));
   let reply_waits=Arc::clone(&registry);
   let reply_barrier=Arc::clone(&barrier);
   let reply=thread::spawn(move||{
    reply_barrier.wait();
    reply_waits.try_complete_rpc_ticket_owned(ticket,id,vec![7])
   });
   let close_waits=Arc::clone(&registry);
   let close_barrier=Arc::clone(&barrier);
   let close=thread::spawn(move||{
    close_barrier.wait();
    close_waits.close()
   });
   barrier.wait();
   let reply_result=reply.join().unwrap();
   let cancelled=close.join().unwrap();
   wait_count(&job,1);
   let delivered=registry.take_ready(ticket).unwrap().event;
   match (cancelled,delivered){
    (1,WaitEvent::Cancelled)=>{
     assert_eq!(reply_result,Err((WaitError::AlreadySignalled,vec![7])));
    }
    (0,WaitEvent::Rpc(bytes))=>{
     assert_eq!(bytes,vec![7]);
     assert!(reply_result.is_ok());
    }
    _=>panic!("close and reply must have one linearized winner"),
   }
   assert_eq!(registry.stats().registered,0);
   scheduler.shutdown();
  }
 }

 #[test]
 fn closing_registry_atomically_cancels_pending_without_overwriting_completed(){
  let mut scheduler=Scheduler::new(1,4);
  let registry=WaitRegistry::new(scheduler.handle(),4).unwrap();
  let job=CountJob::new();
  let completed=registry.register(WaitSource::Rpc(610),image(),
   job.clone(),None).unwrap();
  let pending=registry.register(WaitSource::Rpc(611),image(),
   job.clone(),None).unwrap();
  let claimed=registry.register(WaitSource::Rpc(612),image(),
   job.clone(),None).unwrap();
  assert!(registry.claim_rpc_effect(claimed,612));
  assert_eq!(registry.complete_rpc(610,vec![3]),Ok(Wake::Scheduled));
  assert_eq!(registry.close(),2);
  assert_eq!(registry.close(),0);
  assert_eq!(registry.stats().pending,0);
  assert!(registry.stats().closed);
  assert_eq!(registry.register(WaitSource::Rpc(613),image(),
   job.clone(),None),Err(WaitError::Closed));
  assert_eq!(registry.try_complete_rpc_ticket_owned(
   pending,611,vec![5]),Err((WaitError::AlreadySignalled,vec![5])));
  assert!(!registry.begin_rpc_effect_submission(claimed,612));
  wait_count(&job,3);
  assert_eq!(registry.take_ready(completed).unwrap().event,WaitEvent::Rpc(vec![3]));
  assert_eq!(registry.take_ready(pending).unwrap().event,WaitEvent::Cancelled);
  assert_eq!(registry.take_ready(claimed).unwrap().event,WaitEvent::Cancelled);
  assert_eq!(registry.stats().reply_bytes,0);
  assert_eq!(registry.stats().registered,0);
  scheduler.shutdown();
 }

 #[test]
 fn rpc_effect_claim_is_exactly_once_and_scoped_to_pending_ticket(){
  let mut scheduler=Scheduler::new(1,2);
  let registry=WaitRegistry::new(scheduler.handle(),2).unwrap();
  let job=CountJob::new();
  let ticket=registry.register(WaitSource::Rpc(1001),image(),
   job.clone(),Some(Instant::now()+Duration::from_secs(30))).unwrap();
  assert!(!registry.claim_rpc_effect(ticket,1002));
  assert!(registry.claim_rpc_effect(ticket,1001));
  assert!(!registry.claim_rpc_effect(ticket,1001));
  assert_eq!(registry.complete_rpc(1001,vec![7]),Ok(Wake::Scheduled));
  assert!(!registry.claim_rpc_effect(ticket,1001));
  wait_count(&job,1);
  assert_eq!(registry.take_ready(ticket).unwrap().event,WaitEvent::Rpc(vec![7]));
  assert!(!registry.claim_rpc_effect(ticket,1001));

  let expired=registry.register(WaitSource::Rpc(1003),image(),
   job.clone(),Some(Instant::now())).unwrap();
  assert!(!registry.claim_rpc_effect(expired,1003));
  assert_eq!(registry.expire_due(Instant::now(),2),1);
  wait_count(&job,2);
  assert_eq!(registry.take_ready(expired).unwrap().event,WaitEvent::Deadline);
  scheduler.shutdown();
 }

 #[test]
 fn expired_pending_ticket_cannot_authorize_effect_dispatch(){
  let mut scheduler=Scheduler::new(1,1);
  let registry=WaitRegistry::new(scheduler.handle(),1).unwrap();
  let job=CountJob::new();
  let deadline=Instant::now();
  let ticket=registry.register(WaitSource::Rpc(901),image(),
   job.clone(),Some(deadline)).unwrap();
  assert!(!registry.is_pending(ticket),
   "deadline elapsed even though heap sweep has not run");
  assert_eq!(registry.stats().pending,1,
   "the read-only predicate must not mutate registry state");
  assert_eq!(registry.expire_due(Instant::now(),1),1);
  wait_count(&job,1);
  assert_eq!(registry.take_ready(ticket).unwrap().event,WaitEvent::Deadline);
  assert!(!registry.is_pending(ticket));
  scheduler.shutdown();
 }

 #[test]
 fn deadline_sweep_claims_bounded_winners_and_preserves_ready_reply(){
  let mut scheduler=Scheduler::new(1,4);
  let registry=WaitRegistry::new(scheduler.handle(),4).unwrap();
  let job=CountJob::new();
  let at=Instant::now();
  let a=registry.register(WaitSource::Rpc(701),image(),
   job.clone(),Some(at)).unwrap();
  let b=registry.register(WaitSource::Rpc(702),image(),
   job.clone(),Some(at)).unwrap();
  let c=registry.register(WaitSource::Rpc(703),image(),
   job.clone(),Some(at)).unwrap();
  // An already-committed reply remains the winner even if its
  // deadline heap entry is later encountered.
  let future=at+Duration::from_secs(60);
  let d=registry.register(WaitSource::Rpc(704),image(),
   job.clone(),Some(future)).unwrap();
  assert_eq!(registry.try_complete_rpc_owned(704,vec![9]),
   Ok(Wake::Scheduled));
  assert_eq!(registry.expire_due(at,1),1);
  assert_eq!(registry.stats().ready,2);
  assert_eq!(registry.expire_due(at,1),1);
  assert_eq!(registry.expire_due(at,1),1);
  assert_eq!(registry.expire_due(at,1),0);
  assert_eq!(registry.stats().ready,4);
  assert_eq!(registry.try_complete_rpc_owned(701,vec![1]),
   Err((WaitError::AlreadySignalled,vec![1])));
  wait_count(&job,4);
  for ticket in [a,b,c]{
   assert_eq!(registry.take_ready(ticket).unwrap().event,WaitEvent::Deadline);
  }
  assert_eq!(registry.take_ready(d).unwrap().event,WaitEvent::Rpc(vec![9]));
  assert_eq!(registry.stats().reply_bytes,0);
  assert_eq!(registry.stats().registered,0);
  scheduler.shutdown();
 }

 #[test]
 fn late_rpc_is_rejected_even_before_deadline_heap_sweep(){
  let mut scheduler=Scheduler::new(1,2);
  let registry=WaitRegistry::new(scheduler.handle(),2).unwrap();
  let job=CountJob::new();
  let deadline=Instant::now();
  let ticket=registry.register(WaitSource::Rpc(500),image(),
   job.clone(),Some(deadline)).unwrap();
  let reply=vec![42;64];
  assert_eq!(registry.try_complete_rpc_owned(500,reply.clone()),
   Err((WaitError::AlreadySignalled,reply)));
  wait_count(&job,1);
  assert_eq!(registry.take_ready(ticket).unwrap().event,WaitEvent::Deadline);
  assert_eq!(registry.stats().reply_bytes,0);
  assert_eq!(registry.expire_due(Instant::now(),2),0);
  scheduler.shutdown();
 }

 #[test]
 fn owned_rpc_completion_returns_original_bytes_on_aggregate_backpressure(){
  let mut scheduler=Scheduler::new(1,2);
  let registry=WaitRegistry::with_reply_budget(
   scheduler.handle(),2,128
  ).unwrap();
  let first=CountJob::new();let second=CountJob::new();
  let a=registry.register(WaitSource::Rpc(1),image(),first.clone(),None)
   .unwrap();
  let b=registry.register(WaitSource::Rpc(2),image(),second.clone(),None)
   .unwrap();
  assert_eq!(registry.try_complete_rpc_owned(1,vec![3;100]),
   Ok(Wake::Scheduled));
  let original=vec![7;64];
  let (error,returned)=registry.try_complete_rpc_owned(2,original.clone())
   .unwrap_err();
  assert_eq!(error,WaitError::BufferFull);
  assert_eq!(returned,original);
  assert!(registry.is_pending(b));
  wait_count(&first,1);
  registry.take_ready(a).unwrap();
  assert_eq!(registry.stats().reply_bytes,0);
  assert_eq!(registry.try_complete_rpc_owned(2,returned),
   Ok(Wake::Scheduled));
  wait_count(&second,1);
  assert_eq!(registry.take_ready(b).unwrap().event,
   WaitEvent::Rpc(vec![7;64]));
  assert_eq!(registry.stats().reply_bytes,0);
  scheduler.shutdown();
 }
 #[test]
 fn reactor_drains_confirmed_tokens_in_bounded_turns_without_blocking_actor(){
  use cel_io::OperationTable;
  use cel_lifecycle::{ResidencyRegistry,RetainReason};
  let mut scheduler=Scheduler::new(2,2);
  let code=image();
  let residency=ResidencyRegistry::new();
  residency.register(Arc::clone(&code)).unwrap();
  let operations=OperationTable::new(3);
  let waits=WaitRegistry::new(scheduler.handle(),3).unwrap();
  let mut tokens=Vec::new();
  for _ in 0..3{
   let token=operations.begin_async_pinned(vec![0;2],
    residency.pin([77;32],RetainReason::NativeIo).unwrap()).unwrap();
   operations.arm_async(token).unwrap();
   tokens.push(token);
  }
  let a=CountJob::new();let b=CountJob::new();
  let first=waits.register(
   WaitSource::Io(tokens[0]),Arc::clone(&code),a.clone(),None
  ).unwrap();
  let second=waits.register(
   WaitSource::Io(tokens[1]),Arc::clone(&code),b.clone(),None
  ).unwrap();
  for token in &tokens{
   // Safety: fixture simulates OS final acknowledgement without
   // submitting to a real kernel socket or freeing a live OS buffer.
   unsafe{operations.acknowledge_async(*token,IoResult::Bytes(2)).unwrap();}
  }
  let first_batch=waits.drain_confirmed_io(&operations,2);
  assert_eq!(first_batch.len(),2);
  assert!(first_batch.iter().all(|(_,r)|*r==Ok(Wake::Scheduled)));
  assert_eq!(operations.active(),1);
  let second_batch=waits.drain_confirmed_io(&operations,2);
  assert_eq!(second_batch,vec![(tokens[2],Err(WaitError::UnknownSource))]);
  assert_eq!(operations.active(),0);
  assert!(waits.drain_confirmed_io(&operations,10).is_empty());
  wait_count(&a,1);wait_count(&b,1);
  assert_eq!(waits.take_ready(first).unwrap().event,
   WaitEvent::Io(IoResult::Bytes(2)));
  assert_eq!(waits.take_ready(second).unwrap().event,
   WaitEvent::Io(IoResult::Bytes(2)));
  assert_eq!(residency.pins([77;32]).unwrap(),0);
  scheduler.shutdown();
 }
 #[test]
 fn confirmed_os_io_wake_preserves_callback_pin_until_dispatch(){
  use cel_io::OperationTable;
  use cel_lifecycle::{ResidencyRegistry,RetainReason};
  let mut scheduler=Scheduler::new(1,2);
  let code=image();
  let registry=WaitRegistry::new(scheduler.handle(),2).unwrap();
  let residency=ResidencyRegistry::new();
  residency.register(Arc::clone(&code)).unwrap();
  let operations=OperationTable::new(2);
  let op=operations.begin_async_pinned(vec![1,2,3],
   residency.pin([77;32],RetainReason::NativeIo).unwrap()).unwrap();
  operations.arm_async(op).unwrap();
  let job=CountJob::new();
  let ticket=registry.register(WaitSource::Io(op),Arc::clone(&code),
   job.clone(),None).unwrap();
  assert!(residency.pins([77;32]).unwrap()>0);
  // Safety: this source-only fixture models the final OS acknowledgement
  // without submitting the buffer to a real kernel operation.
  unsafe{operations.acknowledge_async(op,IoResult::Bytes(3)).unwrap();}
  let (ack_op,ack)=operations.try_take_ready_async().unwrap();
  assert_eq!(ack_op,op);
  assert_eq!(ack.image_version(),77);
  assert_eq!(ack.image_release_id(),[77;32]);
  assert_eq!(registry.complete_confirmed_io(ack_op,ack),
   Ok(Wake::Scheduled));
  wait_count(&job,1);
  assert_eq!(registry.take_ready(ticket).unwrap().event,
   WaitEvent::Io(IoResult::Bytes(3)));
  assert_eq!(residency.pins([77;32]).unwrap(),0);
  scheduler.shutdown();
 }
 #[test]
 fn cancelled_kernel_operation_never_turns_into_success_reply(){
  use cel_io::OperationTable;
  use cel_lifecycle::{ResidencyRegistry,RetainReason};
  let mut scheduler=Scheduler::new(1,1);
  let code=image();
  let registry=WaitRegistry::new(scheduler.handle(),1).unwrap();
  let residency=ResidencyRegistry::new();
  residency.register(Arc::clone(&code)).unwrap();
  let operations=OperationTable::new(1);
  let op=operations.begin_async_pinned(vec![0;16],
   residency.pin([77;32],RetainReason::NativeIo).unwrap()).unwrap();
  operations.arm_async(op).unwrap();
  let job=CountJob::new();
  let ticket=registry.register(WaitSource::Io(op),code,job.clone(),None)
   .unwrap();
  assert!(operations.cancel(op).unwrap());
  assert_eq!(operations.active(),1);
  unsafe{operations.acknowledge_async(op,IoResult::Bytes(16)).unwrap();}
  let (op,ack)=operations.try_take_ready_async().unwrap();
  assert_eq!(registry.complete_confirmed_io(op,ack),Ok(Wake::Scheduled));
  wait_count(&job,1);
  assert_eq!(registry.take_ready(ticket).unwrap().event,WaitEvent::Cancelled);
  assert_eq!(operations.active(),0);
  scheduler.shutdown();
 }
 #[test]
 fn confirmed_io_rejects_different_codeimage_release_without_consuming_wait(){
  use cel_io::OperationTable;
  use cel_lifecycle::{ResidencyRegistry,RetainReason};
  let mut scheduler=Scheduler::new(1,1);
  let registered=image();
  let different=Arc::new(CodeImage::new(77,[78;32],1,()));
  let registry=WaitRegistry::new(scheduler.handle(),1).unwrap();
  let residency=ResidencyRegistry::new();
  residency.register(Arc::clone(&registered)).unwrap();
  let operations=OperationTable::new(1);
  let op=operations.begin_async_pinned(vec![1],
   residency.pin([77;32],RetainReason::NativeIo).unwrap()).unwrap();
  operations.arm_async(op).unwrap();
  let job=CountJob::new();
  let ticket=registry.register(WaitSource::Io(op),different,job.clone(),None)
   .unwrap();
  unsafe{operations.acknowledge_async(op,IoResult::Bytes(1)).unwrap();}
  let (_,ack)=operations.try_take_ready_async().unwrap();
  assert_eq!(registry.complete_confirmed_io(op,ack),
   Err(WaitError::WrongImage));
  assert_eq!(registry.stats().pending,1);
  assert_eq!(job.count(),0);
  assert_eq!(registry.cancel(ticket),Ok(Wake::Scheduled));
  wait_count(&job,1);
  assert_eq!(registry.take_ready(ticket).unwrap().event,WaitEvent::Cancelled);
  scheduler.shutdown();
 }
 #[test]
 fn rpc_payload_limit_is_enforced_before_signalling(){
  let mut scheduler=Scheduler::new(1,1);
  let registry=WaitRegistry::new(scheduler.handle(),1).unwrap();
  let job=CountJob::new();
  let t=registry.register(WaitSource::Rpc(99),image(),job.clone(),None)
   .unwrap();
  assert_eq!(registry.complete_rpc(99,vec![0;MAX_RPC_BYTES+1]),
   Err(WaitError::PayloadTooLarge));
  assert_eq!(registry.stats().pending,1);
  registry.complete_rpc(99,vec![0;MAX_RPC_BYTES]).unwrap();
  wait_count(&job,1);
  assert_eq!(registry.take_ready(t).unwrap().event,
   WaitEvent::Rpc(vec![0;MAX_RPC_BYTES]));
  scheduler.shutdown();
 }

 #[test]
 fn aud02_timer_earlier_than_deadline_in_same_ms_slot_wins_under_delayed_sweep(){
  let mut scheduler=Scheduler::new(1,8);
  let registry=WaitRegistry::new(scheduler.handle(),8).unwrap();
  let job1=CountJob::new();
  let job2=CountJob::new();
  let job3=CountJob::new();
  let base=Instant::now()+Duration::from_millis(5);
  // Timer 100us BEFORE deadline (same 1ms slot): delayed sweep must still fire Timer!
  let t1=registry.register_timer(1,image(),job1.clone(),base,Some(base+Duration::from_micros(100))).unwrap();
  // Exact tie must fire Deadline.
  let t2=registry.register_timer(2,image(),job2.clone(),base,Some(base)).unwrap();
  // Deadline earlier than timer must fire Deadline.
  let t3=registry.register_timer(3,image(),job3.clone(),base+Duration::from_micros(100),Some(base)).unwrap();
  let _=registry.expire_due(base+Duration::from_millis(20),64);
  wait_count(&job1,1);
  wait_count(&job2,1);
  wait_count(&job3,1);
  assert_eq!(registry.take_ready(t1).unwrap().event,WaitEvent::Timer);
  assert_eq!(registry.take_ready(t2).unwrap().event,WaitEvent::Deadline);
  assert_eq!(registry.take_ready(t3).unwrap().event,WaitEvent::Deadline);
  scheduler.shutdown();
 }
}
