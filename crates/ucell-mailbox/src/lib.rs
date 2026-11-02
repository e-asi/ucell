//! Bounded indexed Actor mailbox with selective receive.
//!
//! One global intrusive doubly-linked queue (sequence-keyed HashMap)
//! plus per-tag FIFO indexes. Sending, recv_any and recv_tag remove
//! messages in expected O(1) instead of BTreeMap O(log N).
//! No messages are copied; only sequence IDs appear in tag indexes.
//! All queue state is changed under ONE mutex, so tag/global FIFO,
//! capacity and lost-wakeup invariants remain consistent.
use std::collections::{HashMap,VecDeque};
use std::sync::{Condvar,Mutex,MutexGuard};
use std::time::{Duration,Instant};

pub type Tag=u64;
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum RecvError{Timeout,Closed}
#[derive(Debug,PartialEq,Eq)]
pub enum SendError<M>{Full(M),Closed(M),SequenceExhausted(M)}
struct Node<M>{
 tag:Tag,value:M,previous:Option<u64>,next:Option<u64>,
}
struct Queue<M>{
 nodes:HashMap<u64,Node<M>>,
 by_tag:HashMap<Tag,VecDeque<u64>>,
 first:Option<u64>,last:Option<u64>,
 next_sequence:u64,closed:bool,capacity:usize,
}
pub struct TaggedMailbox<M>{
 state:Mutex<Queue<M>>,wake:Condvar,
}
fn lock<T>(m:&Mutex<T>)->MutexGuard<'_,T>{
 m.lock().unwrap_or_else(|p|p.into_inner())
}
impl<M> Queue<M>{
 fn append(&mut self,tag:Tag,value:M)->Result<(),SendError<M>>{
  if self.closed{return Err(SendError::Closed(value));}
  if self.nodes.len()>=self.capacity{return Err(SendError::Full(value));}
  if self.next_sequence==u64::MAX{
   return Err(SendError::SequenceExhausted(value));
  }
  let seq=self.next_sequence;
  self.next_sequence+=1;
  let previous=self.last;
  let node=Node{tag,value,previous,next:None};
  if let Some(last)=previous{
   self.nodes.get_mut(&last).expect("global last node").next=Some(seq);
  }else{
   self.first=Some(seq);
  }
  self.last=Some(seq);
  self.nodes.insert(seq,node);
  self.by_tag.entry(tag).or_default().push_back(seq);
  Ok(())
 }
 fn detach(&mut self,seq:u64)->Option<Node<M>>{
  let node=self.nodes.remove(&seq)?;
  if let Some(previous)=node.previous{
   self.nodes.get_mut(&previous).expect("previous sequence exists")
    .next=node.next;
  }else{
   self.first=node.next;
  }
  if let Some(next)=node.next{
   self.nodes.get_mut(&next).expect("next sequence exists")
    .previous=node.previous;
  }else{
   self.last=node.previous;
  }
  Some(node)
 }
 fn pop_tag(&mut self,tag:Tag)->Option<M>{
  let (seq,empty)={
   let entries=self.by_tag.get_mut(&tag)?;
   let seq=entries.pop_front()?;
   (seq,entries.is_empty())
  };
  if empty{self.by_tag.remove(&tag);}
  let node=self.detach(seq).expect("tag index links to live global node");
  debug_assert_eq!(node.tag,tag);
  Some(node.value)
 }
 fn pop_first(&mut self)->Option<(Tag,M)>{
  let seq=self.first?;
  let tag=self.nodes.get(&seq).expect("global first exists").tag;
  self.pop_tag(tag).map(|message|(tag,message))
 }
}
impl<M> TaggedMailbox<M>{
 pub fn new(capacity:usize)->Self{
  Self{
   state:Mutex::new(Queue{
    nodes:HashMap::new(),by_tag:HashMap::new(),
    first:None,last:None,next_sequence:1,
    closed:false,capacity,
   }),wake:Condvar::new(),
  }
 }
 pub fn len(&self)->usize{lock(&self.state).nodes.len()}
 pub fn is_empty(&self)->bool{self.len()==0}
 /// Closing rejects new sends but permits draining already enqueued
 /// messages. An empty closed mailbox wakes and returns Closed.
 pub fn close(&self){
  let mut state=lock(&self.state);
  state.closed=true;
  self.wake.notify_all();
 }
 pub fn try_send(&self,tag:Tag,message:M)->Result<(),SendError<M>>{
  let mut state=lock(&self.state);
  state.append(tag,message)?;
  self.wake.notify_all();
  Ok(())
 }
 fn wait_until<R>(
  &self,timeout:Duration,mut take:impl FnMut(&mut Queue<M>)->Option<R>
 )->Result<R,RecvError>{
  let deadline=Instant::now().checked_add(timeout)
   .ok_or(RecvError::Timeout)?;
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
  self.wait_until(timeout,|queue|queue.pop_tag(tag))
 }
 pub fn recv_any(&self,timeout:Duration)->Result<(Tag,M),RecvError>{
  self.wait_until(timeout,Queue::pop_first)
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
 #[test]
 fn removes_midqueue_by_tag_without_losing_global_order(){
  let q=TaggedMailbox::new(512);
  for i in 0..256{
   q.try_send((i%5) as Tag,i).unwrap();
  }
  for i in (1..256).step_by(5){
   assert_eq!(q.recv_tag(1,Duration::ZERO),Ok(i));
  }
  let rest=(0..256).filter(|i|i%5!=1).collect::<Vec<_>>();
  for expected in rest{
   assert_eq!(q.recv_any(Duration::ZERO),
    Ok(((expected%5) as Tag,expected)));
  }
  assert_eq!(q.len(),0);
  assert!(q.is_empty());
 }
 #[test]
 fn tag_queue_is_fifo_after_global_pop_and_reinsertion(){
  let q=TaggedMailbox::new(3);
  q.try_send(9,1).unwrap();
  q.try_send(2,2).unwrap();
  q.try_send(9,3).unwrap();
  assert_eq!(q.recv_any(Duration::ZERO),Ok((9,1)));
  q.try_send(9,4).unwrap();
  assert_eq!(q.recv_tag(9,Duration::ZERO),Ok(3));
  assert_eq!(q.recv_any(Duration::ZERO),Ok((2,2)));
  assert_eq!(q.recv_tag(9,Duration::ZERO),Ok(4));
 }
 #[test]
 fn close_wakes_waiters_and_drains_existing_messages(){
  let q=TaggedMailbox::new(1);
  q.try_send(7,11).unwrap();
  q.close();
  assert_eq!(q.try_send(7,12),Err(SendError::Closed(12)));
  assert_eq!(q.recv_any(Duration::ZERO),Ok((7,11)));
  assert_eq!(q.recv_any(Duration::ZERO),Err(RecvError::Closed));
  assert_eq!(q.recv_tag(7,Duration::ZERO),Err(RecvError::Closed));
 }
}
