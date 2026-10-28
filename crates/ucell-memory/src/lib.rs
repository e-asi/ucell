//! Immutable shared binaries, move-only buffers and Actor-local arenas.
//! Neither native pointer pinning nor versioned guest drop glue is here yet.
use std::ops::Range;
use std::sync::{Arc,Mutex};
use bumpalo::Bump;
#[derive(Clone,Debug)]
pub struct SharedBytes { data: Arc<[u8]>, start:usize, end:usize }
impl SharedBytes {
 pub fn new(bytes:Vec<u8>)->Self {
  let data:Arc<[u8]>=Arc::from(bytes);let end=data.len();
  Self { data,start:0,end }
 }
 pub fn as_slice(&self)->&[u8]{&self.data[self.start..self.end]}
 pub fn slice(&self,range:Range<usize>)->Option<Self> {
  if range.start>range.end||range.end>self.end-self.start{return None;}
  Some(Self{data:Arc::clone(&self.data),start:self.start+range.start,end:self.start+range.end})
 }
}
pub struct OwnedBytes(Vec<u8>);
impl OwnedBytes {
 pub fn new(data:Vec<u8>)->Self{Self(data)}
 pub fn into_shared(self)->SharedBytes{SharedBytes::new(self.0)}
 pub fn into_vec(self)->Vec<u8>{self.0}
}
pub struct ActorArena(Bump);
impl ActorArena {
 pub fn new()->Self{Self(Bump::new())}
 pub fn alloc<T>(&self,value:T)->&mut T{self.0.alloc(value)}
 pub fn reset(&mut self){self.0.reset();}
 pub fn allocated_bytes(&self)->usize{self.0.allocated_bytes()}
}
impl Default for ActorArena{fn default()->Self{Self::new()}}
pub struct BufferPool {
 buffers:Mutex<Vec<Vec<u8>>>,
 max_buffer:usize,max_pool:usize,
}
impl BufferPool {
 pub fn new(max_buffer:usize,max_pool:usize)->Arc<Self>{
  Arc::new(Self{buffers:Mutex::new(Vec::new()),max_buffer,max_pool})
 }
 pub fn checkout(self:&Arc<Self>,len:usize)->PooledBuffer{
  let mut guard=self.buffers.lock().unwrap_or_else(|p|p.into_inner());
  let index=guard.iter().position(|b|b.capacity()>=len);
  let mut bytes=index.map(|i|guard.swap_remove(i)).unwrap_or_else(||Vec::with_capacity(len));
  bytes.resize(len,0);bytes.fill(0);
  PooledBuffer{owner:self.clone(),data:Some(bytes)}
 }
}
pub struct PooledBuffer{owner:Arc<BufferPool>,data:Option<Vec<u8>>}
impl PooledBuffer {
 pub fn as_slice(&self)->&[u8]{self.data.as_deref().expect("valid pool lease")}
 pub fn as_mut_slice(&mut self)->&mut [u8]{self.data.as_deref_mut().expect("valid pool lease")}
 pub fn into_owned(mut self)->OwnedBytes{OwnedBytes(self.data.take().expect("valid pool lease"))}
}
impl Drop for PooledBuffer {
 fn drop(&mut self){
  let Some(mut data)=self.data.take() else{return;};
  if data.capacity()>self.owner.max_buffer{return;}
  data.fill(0);data.clear();
  let mut pool=self.owner.buffers.lock().unwrap_or_else(|p|p.into_inner());
  let total:usize=pool.iter().map(Vec::capacity).sum();
  if total.checked_add(data.capacity()).is_some_and(|n|n<=self.owner.max_pool){
   pool.push(data);
  }
 }
}
#[cfg(test)]
mod tests {
 use super::*;
 #[test]
 fn slices_and_buffer_reuse() {
  let shared=SharedBytes::new(vec![1,2,3]);
  assert_eq!(shared.slice(1..3).unwrap().as_slice(),&[2,3]);
  assert!(shared.slice(0..5).is_none());
  let pool=BufferPool::new(128,256);
  let mut lease=pool.checkout(32);lease.as_mut_slice()[0]=99;
  drop(lease);
  assert_eq!(pool.checkout(32).as_slice()[0],0);
 }
}
