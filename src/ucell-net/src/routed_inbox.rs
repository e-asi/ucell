//! Bounded Host-facing RoutedWire intake. WireIngress may call try_push
//! while holding its internal ingress lock: the function only moves an
//! owned message and NEVER invokes guest code, fsync or socket writes.
//! A saturated inbox returns the original message to WireIngress, which
//! keeps the canonical envelope in its per-connection FIFO and pauses
//! TCP read credit until capacity is released.
use std::collections::VecDeque;
use std::sync::{Mutex,MutexGuard};
use ucell_runtime::SendError;
use crate::wire_routed::RoutedWire;
use crate::wire_retry::RetryHandle;

fn lock<T>(mutex:&Mutex<T>)->MutexGuard<'_,T>{
 mutex.lock().unwrap_or_else(|e|e.into_inner())
}
struct InboxState{
 pending:VecDeque<(RoutedWire,usize)>,
 bytes:usize,
 closed:bool,
 retry:Option<RetryHandle>,
}
/// Separate from ActorRoutePump capacity: this is a bounded buffer
/// between Mio ingress and the Host-controlled durable execution pump.
pub struct RoutedWireInbox{
 inner:Mutex<InboxState>,
 max_messages:usize,
 max_bytes:usize,
}
impl RoutedWireInbox{
 pub fn new(max_messages:usize,max_bytes:usize)->Result<Self,&'static str>{
  if max_messages==0||max_bytes==0||max_bytes>usize::MAX/2{
   return Err("invalid RoutedWireInbox capacity");
  }
  Ok(Self{
   inner:Mutex::new(InboxState{
    pending:VecDeque::new(),bytes:0,closed:false,retry:None
   }),
   max_messages,max_bytes,
  })
 }
 /// Call before activating a TCP listener. The driver receives only
 /// coalesced notifications; it does not own messages or journal state.
 pub(crate) fn bind_retry(&self,handle:RetryHandle){
  let mut state=lock(&self.inner);
  if !state.closed{state.retry=Some(handle);}
 }
 pub fn capacity(&self)->usize{self.max_messages}
 pub fn active(&self)->usize{lock(&self.inner).pending.len()}
 pub fn queued_bytes(&self)->usize{lock(&self.inner).bytes}
 pub fn is_closed(&self)->bool{lock(&self.inner).closed}
 /// The reject variant hands the exact routed wire back so the caller can
 /// retry it without re-decoding; boxing would allocate per full mailbox.
 #[allow(clippy::result_large_err)]
 pub(crate) fn try_push(&self,message:RoutedWire,size:usize)
 ->Result<(),SendError<RoutedWire>>{
  // WireIngress already decoded + canonically measured the envelope.
  // Reuse those verified bytes: re-encoding a 1 MiB request on every
  // backpressure retry would cause repeated allocations and hashing.
  if size==0{return Err(SendError::Closed(message));}
  // A single packet larger than the configured budget can NEVER
  // fit, even after all earlier work drains. Close that request's
  // connection instead of leaving its TCP read credit stuck forever.
  if size>self.max_bytes{return Err(SendError::Closed(message));}
  let mut state=lock(&self.inner);
  if state.closed{return Err(SendError::Closed(message));}
  if state.pending.len()>=self.max_messages||
     state.bytes.checked_add(size).is_none_or(|n|n>self.max_bytes){
   return Err(SendError::Full(message));
  }
  state.bytes+=size;
  state.pending.push_back((message,size));
  Ok(())
 }
 /// Pop one owned request. The RetryDriver is signalled after dropping
 /// the inbox lock to safely resume the ingress FIFO on freed capacity.
 pub fn pop(&self)->Option<RoutedWire>{
  let (message,retry)={
   let mut state=lock(&self.inner);
   let (message,size)=state.pending.pop_front()?;
   state.bytes-=size;
   (message,state.retry.clone())
  };
  if let Some(retry)=retry{retry.notify();}
  Some(message)
 }
 /// Never consume new network work after server teardown. Pending
 /// undelivered requests were never committed to the durable inbox.
 pub fn close(&self){
  let mut state=lock(&self.inner);
  state.closed=true;
  state.retry=None;
  state.pending.clear();
  state.bytes=0;
 }
}
