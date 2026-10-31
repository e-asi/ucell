//! Bounded caller-side matching for canonical Actor Wire replies.
//! No timer per request: one Host driver may call expire(now) using
//! next_deadline(), with all pending request state stored in one table.
use std::collections::{HashMap,BTreeSet};
use std::sync::{Arc,Weak,Mutex,MutexGuard,mpsc::{self,Receiver,SyncSender,TryRecvError}};
use std::time::{Instant,Duration};
use crate::wire_replies::WireReply;

fn lock<T>(m:&Mutex<T>)->MutexGuard<'_,T>{
 m.lock().unwrap_or_else(|e|e.into_inner())
}
#[derive(Debug,Clone,PartialEq,Eq)]
pub enum CallError{
 InvalidIdentity,Capacity,Exhausted,Entropy,WrongActor,WrongSchema,
 UnknownRequest,Closed,Expired,WaitTimeout,Cancelled,
}
struct Pending{
 actor_type_id:u128,
 schema_version:u32,
 deadline:Instant,
 result:SyncSender<Result<WireReply,CallError>>,
}
struct State{
 namespace:u64,
 next:u64,
 pending:HashMap<u128,Pending>,
 // Exact secondary index; every entry is removed on any terminal path.
 // Bounds its memory to the CallBook's finite pending capacity.
 deadlines:BTreeSet<(Instant,u128)>,
 closed:bool,
}
impl State{
 fn remove_pending(&mut self,id:u128)->Option<Pending>{
  let pending=self.pending.remove(&id)?;
  self.deadlines.remove(&(pending.deadline,id));
  Some(pending)
 }
}
pub struct WireCallBook{
 inner:Arc<Mutex<State>>,
 capacity:usize,
}
pub struct CallReceipt{
 pub request_id:u128,
 response:Receiver<Result<WireReply,CallError>>,
 owner:Weak<Mutex<State>>,
 drop_hook:Option<Box<dyn Fn()+Send+Sync+'static>>,
}
impl CallReceipt{
 /// The network client installs a coalesced worker wakeup, so dropping
 /// an unawaited receipt promptly reclaims unsent queued frames.
 pub(crate) fn with_drop_hook<F>(mut self,notify:F)->Self
 where F:Fn()+Send+Sync+'static{
  self.drop_hook=Some(Box::new(notify));self
 }
 pub fn try_result(&self)->Option<Result<WireReply,CallError>>{
  match self.response.try_recv(){
   Ok(message)=>Some(message),
   Err(TryRecvError::Empty)=>None,
   Err(TryRecvError::Disconnected)=>Some(Err(CallError::Closed)),
  }
 }
 pub fn wait(self,timeout:Duration)->Result<WireReply,CallError>{
  match self.response.recv_timeout(timeout){
   Ok(result)=>result,
   // A caller-supplied wait duration is not the RPC's registered
   // deadline. Drop of this consumed receipt subsequently abandons
   // its pending slot without pretending the remote effect is undone.
   Err(mpsc::RecvTimeoutError::Timeout)=>Err(CallError::WaitTimeout),
   Err(mpsc::RecvTimeoutError::Disconnected)=>Err(CallError::Closed),
  }
 }
}
impl Drop for CallReceipt{
 fn drop(&mut self){
  let Some(owner)=self.owner.upgrade() else{return;};
  let abandoned={
   let mut state=lock(&owner);
   state.remove_pending(self.request_id)
  };
  // Destroy the owned sender (and notify the I/O worker) only AFTER
  // releasing the book's mutex. Already-completed calls are untouched.
  if abandoned.is_some(){
   drop(abandoned);
   if let Some(callback)=self.drop_hook.take(){callback();}
  }
 }
}
impl WireCallBook{
 /// Every independently constructed call book has an OS-random
 /// session namespace. A monotonic 64-bit sequence occupies the low
 /// half of the request ID. This prevents ordinary separate clients
 /// from starting at the SAME request_id=1 and colliding in the
 /// destination Actor's shared replay window.
 pub fn new(capacity:usize)->Result<Self,CallError>{
  for _ in 0..4{
   let mut bytes=[0u8;8];
   getrandom::fill(&mut bytes).map_err(|_|CallError::Entropy)?;
   let namespace=u64::from_le_bytes(bytes);
   // Namespace zero reverts to the historically conflicting low-only
   // request IDs (1,2,...). Reject it even though its probability is
   // 2^-64 under a healthy CSPRNG.
   if namespace!=0{return Self::with_namespace(capacity,namespace);}
  }
  Err(CallError::Entropy)
 }
 /// Explicit namespace for deterministic replay tests and trusted
 /// persistence adapters. Do not reuse a namespace across live clients.
 pub fn with_namespace(capacity:usize,namespace:u64)->Result<Self,CallError>{
  if capacity==0{return Err(CallError::Capacity);}
  Ok(Self{capacity,inner:Arc::new(Mutex::new(State{
   namespace,next:1,pending:HashMap::new(),
   deadlines:BTreeSet::new(),closed:false
  }))})
 }
 pub fn pending(&self)->usize{lock(&self.inner).pending.len()}
 /// Is the response still meaningful at this monotonic instant?
 /// This is only an advisory send-time filter: cancellation may race
 /// a nonblocking OS write and cannot undo already issued effects.
 pub fn is_live(&self,id:u128,now:Instant)->bool{
  let state=lock(&self.inner);
  !state.closed&&state.pending.get(&id).is_some_and(|p|now<p.deadline)
 }
 /// Each request ID is never reused during this book's lifetime.
 /// The returned receipt may be waited on outside Actor scheduler workers.
 pub fn register(
  &self,actor_type_id:u128,schema_version:u32,
  now:Instant,timeout:Duration
 )->Result<CallReceipt,CallError>{
  if actor_type_id==0||schema_version==0||timeout.is_zero(){
   return Err(CallError::InvalidIdentity);
  }
  let deadline=now.checked_add(timeout).ok_or(CallError::InvalidIdentity)?;
  let (tx,rx)=mpsc::sync_channel(1);
  let mut state=lock(&self.inner);
  if state.closed{return Err(CallError::Closed);}
  if state.pending.len()>=self.capacity{return Err(CallError::Capacity);}
  let sequence=state.next;
  state.next=sequence.checked_add(1).ok_or(CallError::Exhausted)?;
  let id=((state.namespace as u128)<<64)|(sequence as u128);
  state.pending.insert(id,Pending{
   actor_type_id,schema_version,deadline,result:tx
  });
  state.deadlines.insert((deadline,id));
  Ok(CallReceipt{request_id:id,response:rx,
   owner:Arc::downgrade(&self.inner),drop_hook:None})
 }
 /// Deliver ONLY a reply whose identity matches the original caller's
 /// admission. A mismatch leaves the entry live for a valid response.
 pub fn complete(&self,reply:WireReply,now:Instant)->Result<(),CallError>{
  let (notify,result)={
   let mut state=lock(&self.inner);
   if state.closed{return Err(CallError::Closed);}
   let id=reply.request_id;
   let pending=state.pending.get(&id).ok_or(CallError::UnknownRequest)?;
   if pending.actor_type_id!=reply.actor_type_id{return Err(CallError::WrongActor);}
   if pending.schema_version!=reply.schema_version{return Err(CallError::WrongSchema);}
   let timed_out=now>=pending.deadline;
   let pending=state.remove_pending(id).expect("identity checked");
   (pending.result,if timed_out{Err(CallError::Expired)}else{Ok(reply)})
  };
  // User callback/channel Drop executes outside the mutex.
  let expired=matches!(&result,Err(CallError::Expired));
  let _=notify.send(result);
  if expired{Err(CallError::Expired)}else{Ok(())}
 }
 /// O(1) earliest deadline lookup; avoids per-poll O(n) RPC scans.
 pub fn next_deadline(&self)->Option<Instant>{
  lock(&self.inner).deadlines.first().map(|(deadline,_)|*deadline)
 }
 pub fn expire(&self,now:Instant)->usize{
  let expired={
   let mut state=lock(&self.inner);
   let mut expired=Vec::new();
   while let Some(&(deadline,id))=state.deadlines.first(){
    if deadline>now{break;}
    state.deadlines.pop_first();
    if let Some(pending)=state.pending.remove(&id){
     expired.push(pending);
    }
   }
   expired
  };
  let count=expired.len();
  for pending in expired{let _=pending.result.send(Err(CallError::Expired));}
  count
 }
 /// Cancel a failed outbound send, so it cannot leak a pending call.
 pub fn cancel(&self,id:u128)->bool{
  let pending={
   let mut state=lock(&self.inner);
   state.remove_pending(id)
  };
  if let Some(pending)=pending{
   let _=pending.result.send(Err(CallError::Cancelled));
   true
  }else{false}
 }
 pub fn close(&self){
  let pending={
   let mut state=lock(&self.inner);
   state.closed=true;
   state.deadlines.clear();
   std::mem::take(&mut state.pending)
  };
  for (_,p) in pending{let _=p.result.send(Err(CallError::Closed));}
 }
}
impl Drop for WireCallBook{
 fn drop(&mut self){self.close();}
}
#[cfg(test)]
mod tests{
 use super::*;
 use std::collections::BTreeMap;
 use ucell_schema::Value;
 use crate::wire_replies::ReplyStatus;
 fn reply(id:u128,actor:u128,version:u32)->WireReply{
  WireReply{actor_type_id:actor,schema_version:version,
   request_id:id,status:ReplyStatus::Ok,
   body:Value::Record(BTreeMap::from([(1,Value::U64(9))]))}
 }
 #[test]
 fn reply_must_match_actor_schema_and_request_correlation(){
  let calls=WireCallBook::with_namespace(2,0).unwrap();
  let now=Instant::now();
  let receipt=calls.register(11,2,now,Duration::from_secs(10)).unwrap();
  let id=receipt.request_id;
  assert_eq!(calls.complete(reply(id,12,2),now),Err(CallError::WrongActor));
  assert_eq!(calls.complete(reply(id,11,3),now),Err(CallError::WrongSchema));
  assert_eq!(calls.pending(),1);
  assert_eq!(calls.complete(reply(id,11,2),now),Ok(()));
  assert_eq!(receipt.wait(Duration::from_millis(10)).unwrap(),reply(id,11,2));
  assert_eq!(calls.complete(reply(id,11,2),now),Err(CallError::UnknownRequest));
 }
 #[test]
 fn local_wait_timeout_is_distinct_from_rpc_deadline_expiration(){
  let book=WireCallBook::with_namespace(1,7).unwrap();
  let now=Instant::now();
  let receipt=book.register(100,1,now,Duration::from_secs(30)).unwrap();
  assert_eq!(receipt.wait(Duration::from_millis(1)),
   Err(CallError::WaitTimeout));
  // CallReceipt::Drop cancels the abandoned client-side slot.
  assert_eq!(book.pending(),0);
 }
 #[test]
 fn dropping_unawaited_receipt_reclaims_slot_and_never_reuses_id(){
  let book=WireCallBook::with_namespace(1,77).unwrap();
  let now=Instant::now();
  let abandoned=book.register(1,1,now,Duration::from_secs(100)).unwrap();
  let old_id=abandoned.request_id;
  assert_eq!(book.pending(),1);
  drop(abandoned);
  assert_eq!(book.pending(),0);
  let next=book.register(1,1,now,Duration::from_secs(100)).unwrap();
  assert_eq!(next.request_id,old_id+1);
 }
 #[test]
 fn cancelled_call_is_not_live_and_notifies_cancelled(){
  let calls=WireCallBook::with_namespace(2,88).unwrap();
  let now=Instant::now();
  let receipt=calls.register(15,2,now,Duration::from_secs(10)).unwrap();
  assert!(calls.is_live(receipt.request_id,now));
  assert!(calls.cancel(receipt.request_id));
  assert!(!calls.is_live(receipt.request_id,now));
  assert_eq!(receipt.wait(Duration::from_millis(10)),Err(CallError::Cancelled));
  assert!(!calls.cancel(88u128<<64|1));
 }
 #[test]
 fn namespaces_prevent_cross_connection_request_id_collision(){
  let a=WireCallBook::with_namespace(4,0x1234).unwrap();
  let b=WireCallBook::with_namespace(4,0x4321).unwrap();
  let now=Instant::now();
  let first=a.register(100,1,now,Duration::from_secs(3)).unwrap();
  let second=b.register(100,1,now,Duration::from_secs(3)).unwrap();
  assert_ne!(first.request_id,second.request_id);
  assert_eq!(first.request_id>>64,0x1234);
  assert_eq!(second.request_id>>64,0x4321);
  let third=a.register(100,1,now,Duration::from_secs(3)).unwrap();
  assert_eq!(third.request_id,first.request_id+1);
 }
 #[test]
 fn independent_production_call_books_use_random_nonzero_namespaces(){
  let a=WireCallBook::new(1).unwrap();
  let b=WireCallBook::new(1).unwrap();
  let now=Instant::now();
  let first=a.register(100,1,now,Duration::from_secs(3)).unwrap();
  let second=b.register(100,1,now,Duration::from_secs(3)).unwrap();
  // Even if one 64-bit OS-random collision occurs (~2^-64), neither
  // random book falls back to a shared fixed counter namespace.
  assert_eq!(first.request_id as u64,1);
  assert_eq!(second.request_id as u64,1);
  assert_ne!(first.request_id>>64,0);
  assert_ne!(second.request_id>>64,0);
 }
 #[test]
 fn ordered_deadlines_track_completion_cancel_drop_and_expire(){
  let book=WireCallBook::with_namespace(8,9).unwrap();
  let now=Instant::now();
  let long=book.register(100,1,now,Duration::from_secs(30)).unwrap();
  let cancel=book.register(100,1,now,Duration::from_secs(5)).unwrap();
  let drop_me=book.register(100,1,now,Duration::from_secs(5)).unwrap();
  assert_eq!(book.next_deadline(),Some(now+Duration::from_secs(5)));
  assert!(book.cancel(cancel.request_id));
  assert_eq!(cancel.wait(Duration::from_secs(1)),Err(CallError::Cancelled));
  assert_eq!(book.next_deadline(),Some(now+Duration::from_secs(5)));
  drop(drop_me);
  assert_eq!(book.next_deadline(),Some(now+Duration::from_secs(30)));
  assert_eq!(book.complete(reply(long.request_id,100,1),now),Ok(()));
  assert_eq!(long.wait(Duration::from_secs(1)).unwrap().status,ReplyStatus::Ok);
  assert_eq!(book.next_deadline(),None);
  let short=book.register(100,1,now,Duration::from_secs(3)).unwrap();
  let later=book.register(100,1,now,Duration::from_secs(10)).unwrap();
  assert_eq!(book.expire(now+Duration::from_secs(4)),1);
  assert_eq!(short.wait(Duration::from_secs(1)),Err(CallError::Expired));
  assert_eq!(book.next_deadline(),Some(now+Duration::from_secs(10)));
  assert_eq!(book.pending(),1);
  {
   let state=lock(&book.inner);
   assert_eq!(state.deadlines.len(),state.pending.len());
  }
  book.close();
  assert_eq!(later.wait(Duration::from_secs(1)),Err(CallError::Closed));
  assert_eq!(book.next_deadline(),None);
  assert!(lock(&book.inner).deadlines.is_empty());
 }
 #[test]
 fn expiration_and_close_drain_without_request_id_reuse(){
  let calls=WireCallBook::with_namespace(1,0).unwrap();
  let now=Instant::now();
  let a=calls.register(1,1,now,Duration::from_secs(5)).unwrap();
  assert!(matches!(calls.register(1,1,now,Duration::from_secs(5)),
   Err(CallError::Capacity)));
  assert_eq!(calls.expire(now+Duration::from_secs(6)),1);
  assert_eq!(a.wait(Duration::from_millis(10)),Err(CallError::Expired));
  let b=calls.register(1,1,now,Duration::from_secs(5)).unwrap();
  assert_eq!(b.request_id,2);
  calls.close();
  assert_eq!(b.wait(Duration::from_millis(10)),Err(CallError::Closed));
 }
}
