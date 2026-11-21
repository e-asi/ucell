//! Correlation slot registry: replies never scan the receiving Actor mailbox.
//! The waiter is currently blocking; async stackless integration is pending.
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64,Ordering};
use std::sync::{Arc,Condvar,Mutex,MutexGuard,Weak};
use std::time::{Duration,Instant};
use ucell_runtime::ActorId;
fn lock<T>(m:&Mutex<T>)->MutexGuard<'_,T>{
 m.lock().unwrap_or_else(|p|p.into_inner())
}
#[derive(Clone,Copy,Debug,PartialEq,Eq,Hash)]
pub struct RequestId{pub owner:ActorId,pub sequence:u64}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Error{Capacity,Timeout,Cancelled,AlreadyCompleted}
enum SlotState<T>{Pending,Completed(Option<T>),TimedOut,Cancelled}
struct Slot<T>{state:Mutex<SlotState<T>>,wake:Condvar}
struct Inner<T>{
 pending:Mutex<HashMap<RequestId,Weak<Slot<T>>>>,
 next:AtomicU64,
 capacity:usize,
}
pub struct RpcTable<T>{inner:Arc<Inner<T>>}
impl<T> Clone for RpcTable<T>{
 fn clone(&self)->Self{Self{inner:Arc::clone(&self.inner)}}
}
pub struct Request<T>{id:RequestId,slot:Arc<Slot<T>>,table:Weak<Inner<T>>}
impl<T> RpcTable<T>{
 pub fn new(capacity:usize)->Self{
  Self{inner:Arc::new(Inner{pending:Mutex::new(HashMap::new()),
   next:AtomicU64::new(1),capacity})}
 }
 pub fn begin(&self,owner:ActorId)->Result<Request<T>,Error>{
  let mut pending=lock(&self.inner.pending);
  if pending.len()>=self.inner.capacity{return Err(Error::Capacity);}
  let id=RequestId{owner,sequence:self.inner.next.fetch_add(1,Ordering::Relaxed)};
  let slot=Arc::new(Slot{state:Mutex::new(SlotState::Pending),wake:Condvar::new()});
  pending.insert(id,Arc::downgrade(&slot));
  Ok(Request{id,slot,table:Arc::downgrade(&self.inner)})
 }
 /// Return true only when completion wins the timeout/cancel race.
 pub fn complete(&self,id:RequestId,value:T)->bool{
  let Some(weak)=lock(&self.inner.pending).remove(&id) else{return false;};
  let Some(slot)=weak.upgrade() else{return false;};
  let mut state=lock(&slot.state);
  if !matches!(*state,SlotState::Pending){return false;}
  *state=SlotState::Completed(Some(value));
  slot.wake.notify_one();
  true
 }
 pub fn pending_count(&self)->usize{lock(&self.inner.pending).len()}
}
impl<T> Request<T>{
 pub fn id(&self)->RequestId{self.id}
 fn unlink(&self){
  if let Some(table)=self.table.upgrade(){lock(&table.pending).remove(&self.id);}
 }
 /// Blocking wait: do not call from a cooperative scheduler worker.
 pub fn wait(self,timeout:Duration)->Result<T,Error>{
  let deadline=Instant::now().checked_add(timeout).ok_or(Error::Timeout)?;
  let mut state=lock(&self.slot.state);
  loop{
   match &mut *state{
    SlotState::Completed(value)=>return value.take().ok_or(Error::AlreadyCompleted),
    SlotState::TimedOut=>return Err(Error::Timeout),
    SlotState::Cancelled=>return Err(Error::Cancelled),
    SlotState::Pending=>{
     let now=Instant::now();
     if now>=deadline{
      *state=SlotState::TimedOut;
      drop(state);self.unlink();
      return Err(Error::Timeout);
     }
     state=self.slot.wake.wait_timeout(state,deadline.duration_since(now))
      .unwrap_or_else(|err|err.into_inner()).0;
    }
   }
  }
 }
 pub fn cancel(self)->bool{
  let mut state=lock(&self.slot.state);
  let cancelled=matches!(*state,SlotState::Pending);
  if cancelled{*state=SlotState::Cancelled;self.slot.wake.notify_one();}
  drop(state);self.unlink();cancelled
 }
}
impl<T> Drop for Request<T>{
 fn drop(&mut self){
  let mut state=lock(&self.slot.state);
  if matches!(*state,SlotState::Pending){
   *state=SlotState::Cancelled;self.slot.wake.notify_one();
  }
  drop(state);self.unlink();
 }
}
#[cfg(test)]
mod tests{
 use super::*;
 use std::thread;
 fn owner()->ActorId{ActorId{slot:2,generation:3}}
 #[test]
 fn direct_completion_and_late_reply(){
  let table=RpcTable::new(1);
  let req=table.begin(owner()).unwrap();
  let id=req.id();assert_eq!(table.pending_count(),1);
  assert!(table.complete(id,42));
  assert_eq!(req.wait(Duration::from_millis(10)),Ok(42));
  assert_eq!(table.pending_count(),0);
  assert!(!table.complete(id,4));
 }
 #[test]
 fn timeout_cancel_races(){
  let table=RpcTable::<u64>::new(10);
  let request=table.begin(owner()).unwrap();let id=request.id();
  assert_eq!(request.wait(Duration::from_millis(1)),Err(Error::Timeout));
  assert!(!table.complete(id,10));
  let req=table.begin(owner()).unwrap();let id=req.id();
  let send=table.clone();
  let join=thread::spawn(move||send.complete(id,9));
  let result=req.wait(Duration::from_secs(1));
  assert_eq!(result,Ok(9));
  assert!(join.join().unwrap());
 }
}
