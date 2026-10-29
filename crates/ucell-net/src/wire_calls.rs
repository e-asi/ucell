//! Bounded caller-side matching for canonical Actor Wire replies.
//! No timer per request: one Host driver may call expire(now) using
//! next_deadline(), with all pending request state stored in one table.
use std::collections::HashMap;
use std::sync::{Mutex,MutexGuard,mpsc::{self,Receiver,SyncSender,TryRecvError}};
use std::time::{Instant,Duration};
use crate::wire_replies::WireReply;

fn lock<T>(m:&Mutex<T>)->MutexGuard<'_,T>{
 m.lock().unwrap_or_else(|e|e.into_inner())
}
#[derive(Debug,Clone,PartialEq,Eq)]
pub enum CallError{
 InvalidIdentity,Capacity,Exhausted,WrongActor,WrongSchema,
 UnknownRequest,Closed,Expired,
}
struct Pending{
 actor_type_id:u128,
 schema_version:u32,
 deadline:Instant,
 result:SyncSender<Result<WireReply,CallError>>,
}
struct State{
 next:u128,
 pending:HashMap<u128,Pending>,
 closed:bool,
}
pub struct WireCallBook{
 inner:Mutex<State>,
 capacity:usize,
}
pub struct CallReceipt{
 pub request_id:u128,
 response:Receiver<Result<WireReply,CallError>>,
}
impl CallReceipt{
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
   Err(mpsc::RecvTimeoutError::Timeout)=>Err(CallError::Expired),
   Err(mpsc::RecvTimeoutError::Disconnected)=>Err(CallError::Closed),
  }
 }
}
impl WireCallBook{
 pub fn new(capacity:usize)->Result<Self,CallError>{
  if capacity==0{return Err(CallError::Capacity);}
  Ok(Self{capacity,inner:Mutex::new(State{
   next:1,pending:HashMap::new(),closed:false
  })})
 }
 pub fn pending(&self)->usize{lock(&self.inner).pending.len()}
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
  let id=state.next;
  state.next=id.checked_add(1).ok_or(CallError::Exhausted)?;
  state.pending.insert(id,Pending{
   actor_type_id,schema_version,deadline,result:tx
  });
  Ok(CallReceipt{request_id:id,response:rx})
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
   let pending=state.pending.remove(&id).expect("identity checked");
   (pending.result,if timed_out{Err(CallError::Expired)}else{Ok(reply)})
  };
  // User callback/channel Drop executes outside the mutex.
  let expired=matches!(&result,Err(CallError::Expired));
  let _=notify.send(result);
  if expired{Err(CallError::Expired)}else{Ok(())}
 }
 pub fn next_deadline(&self)->Option<Instant>{
  lock(&self.inner).pending.values().map(|s|s.deadline).min()
 }
 pub fn expire(&self,now:Instant)->usize{
  let expired={
   let mut state=lock(&self.inner);
   let ids=state.pending.iter().filter_map(|(&id,call)|
    (now>=call.deadline).then_some(id)).collect::<Vec<_>>();
   ids.into_iter().filter_map(|id|state.pending.remove(&id))
    .collect::<Vec<_>>()
  };
  let count=expired.len();
  for pending in expired{let _=pending.result.send(Err(CallError::Expired));}
  count
 }
 /// Cancel a failed outbound send, so it cannot leak a pending call.
 pub fn cancel(&self,id:u128)->bool{
  let pending=lock(&self.inner).pending.remove(&id);
  if let Some(pending)=pending{
   let _=pending.result.send(Err(CallError::Closed));
   true
  }else{false}
 }
 pub fn close(&self){
  let pending={
   let mut state=lock(&self.inner);
   state.closed=true;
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
  let calls=WireCallBook::new(2).unwrap();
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
 fn expiration_and_close_drain_without_request_id_reuse(){
  let calls=WireCallBook::new(1).unwrap();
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
