//! Bounded tag-indexed selective receive with stable per-tag FIFO and
//! globally earliest receive-any semantics. Separate from Actor ready queue.
use std::collections::{BTreeMap,HashMap,VecDeque};
use std::sync::{Condvar,Mutex,MutexGuard};
use std::time::{Duration,Instant};

pub type Tag=u64;
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum RecvError{Timeout,Closed}
#[derive(Debug,PartialEq,Eq)]
pub enum SendError<M>{Full(M),Closed(M),SequenceExhausted(M)}
struct Queue<M>{
 by_tag:HashMap<Tag,VecDeque<(u64,M)>>,
 order:BTreeMap<u64,Tag>,
 next:u64,closed:bool,capacity:usize,
}
pub struct TaggedMailbox<M>{state:Mutex<Queue<M>>,wake:Condvar}
fn lock<T>(m:&Mutex<T>)->MutexGuard<'_,T>{
 m.lock().unwrap_or_else(|p|p.into_inner())
}
impl<M> TaggedMailbox<M>{
 pub fn new(capacity:usize)->Self{
  Self{state:Mutex::new(Queue{by_tag:HashMap::new(),order:BTreeMap::new(),
   next:1,closed:false,capacity}),wake:Condvar::new()}
 }
 pub fn len(&self)->usize{lock(&self.state).order.len()}
 pub fn close(&self){
  let mut state=lock(&self.state);
  state.closed=true;
  self.wake.notify_all();
 }
 pub fn try_send(&self,tag:Tag,message:M)->Result<(),SendError<M>>{
  let mut state=lock(&self.state);
  if state.closed{return Err(SendError::Closed(message));}
  if state.order.len()>=state.capacity{return Err(SendError::Full(message));}
  if state.next==u64::MAX{return Err(SendError::SequenceExhausted(message));}
  let seq=state.next;state.next+=1;
  state.by_tag.entry(tag).or_default().push_back((seq,message));
  state.order.insert(seq,tag);
  self.wake.notify_all();Ok(())
 }
 fn pop_tag(queue:&mut Queue<M>,tag:Tag)->Option<M>{
  let messages=queue.by_tag.get_mut(&tag)?;
  let (seq,message)=messages.pop_front()?;
  let empty=messages.is_empty();
  if empty{queue.by_tag.remove(&tag);}
  queue.order.remove(&seq);
  Some(message)
 }
 fn pop_first(queue:&mut Queue<M>)->Option<(Tag,M)>{
  let (_seq,tag)=queue.order.first_key_value().map(|(seq,tag)|(*seq,*tag))?;
  Self::pop_tag(queue,tag).map(|value|(tag,value))
 }
 fn wait_until<R>(
  &self,timeout:Duration,mut take:impl FnMut(&mut Queue<M>)->Option<R>
 )->Result<R,RecvError>{
  let deadline=Instant::now().checked_add(timeout).ok_or(RecvError::Timeout)?;
  let mut state=lock(&self.state);
  loop{
   if let Some(value)=take(&mut state){return Ok(value);}
   if state.closed{return Err(RecvError::Closed);}
   let now=Instant::now();
   if now>=deadline{return Err(RecvError::Timeout);}
   state=self.wake.wait_timeout(state,deadline.duration_since(now))
    .unwrap_or_else(|p|p.into_inner()).0;
  }
 }
 pub fn recv_tag(&self,tag:Tag,timeout:Duration)->Result<M,RecvError>{
  self.wait_until(timeout,|state|Self::pop_tag(state,tag))
 }
 pub fn recv_any(&self,timeout:Duration)->Result<(Tag,M),RecvError>{
  self.wait_until(timeout,Self::pop_first)
 }
}
#[cfg(test)]
mod tests{
 use super::*;
 #[test]
 fn ordered_selective_receive(){
  let q=TaggedMailbox::new(3);
  q.try_send(1,"a").unwrap();
  q.try_send(2,"b").unwrap();
  q.try_send(1,"c").unwrap();
  assert_eq!(q.try_send(2,"d"),Err(SendError::Full("d")));
  assert_eq!(q.recv_tag(2,Duration::ZERO),Ok("b"));
  assert_eq!(q.recv_any(Duration::ZERO),Ok((1,"a")));
  assert_eq!(q.recv_any(Duration::ZERO),Ok((1,"c")));
 }
}
