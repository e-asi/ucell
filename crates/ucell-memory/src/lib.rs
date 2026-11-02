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
struct PoolState {
 buffers:Vec<Vec<u8>>,
 cached_bytes:usize,
}
pub struct BufferPool {
 state:Mutex<PoolState>,
 max_buffer:usize,max_pool:usize,
}
impl BufferPool {
 pub fn new(max_buffer:usize,max_pool:usize)->Arc<Self>{
  Arc::new(Self{
   state:Mutex::new(PoolState{buffers:Vec::new(),cached_bytes:0}),
   max_buffer,max_pool,
  })
 }
 pub fn cached_bytes(&self)->usize{
  self.state.lock().unwrap_or_else(|p|p.into_inner()).cached_bytes
 }
 pub fn cached_buffers(&self)->usize{
  self.state.lock().unwrap_or_else(|p|p.into_inner()).buffers.len()
 }
 pub fn checkout(self:&Arc<Self>,len:usize)->PooledBuffer{
  // Only lookup / metadata changes require the pool lock. Heap
  // allocation, resize and zeroing must happen outside it.
  let cached={
   let mut state=self.state.lock().unwrap_or_else(|p|p.into_inner());
   let index=state.buffers.iter().position(|b|b.capacity()>=len);
   index.map(|i|{
    let buf=state.buffers.swap_remove(i);
    state.cached_bytes-=buf.capacity();
    buf
   })
  };
  let mut bytes=cached.unwrap_or_else(||Vec::with_capacity(len));
  // The pool does not expose stale contents even when the caller
  // requests fewer bytes than the former owner used.
  bytes.clear();
  bytes.resize(len,0);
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
  let mut pool=self.owner.state.lock().unwrap_or_else(|p|p.into_inner());
  if pool.cached_bytes.checked_add(data.capacity())
      .is_some_and(|n|n<=self.owner.max_pool){
   pool.cached_bytes+=data.capacity();
   pool.buffers.push(data);
  }
 }
}
#[cfg(test)]
mod tests {
 use super::*;
 #[test]
 fn pooled_buffers_keep_constant_time_capacity_accounting(){
  let pool=BufferPool::new(256,256);
  let first=pool.checkout(64);
  let second=pool.checkout(64);
  assert_eq!(pool.cached_buffers(),0);
  drop(first);
  assert_eq!(pool.cached_buffers(),1);
  let footprint=pool.cached_bytes();
  assert!(footprint>=64&&footprint<=256);
  drop(second);
  assert_eq!(pool.cached_bytes(),footprint*2);
  let reused=pool.checkout(20);
  assert_eq!(pool.cached_buffers(),1);
  assert_eq!(pool.cached_bytes(),footprint);
  assert_eq!(reused.as_slice(),&[0;20]);
  drop(reused);
  assert_eq!(pool.cached_bytes(),footprint*2);
  let large=pool.checkout(512);
  drop(large);
  assert_eq!(pool.cached_bytes(),footprint*2);
 }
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
