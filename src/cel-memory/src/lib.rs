//! Immutable shared binaries, move-only buffers and Actor-local arenas.
//! Neither native pointer pinning nor versioned guest drop glue is here yet.
use std::ops::Range;
use std::collections::BTreeMap;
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
 // Capacity buckets make checkout O(log number_of_capacity_classes)
 // instead of linearly scanning every cached Vec.
 buffers:BTreeMap<usize,Vec<Vec<u8>>>,
 cached_bytes:usize,
 cached_buffers:usize,
}
pub struct BufferPool {
 state:Mutex<PoolState>,
 max_buffer:usize,max_pool:usize,
}
impl BufferPool {
 pub fn new(max_buffer:usize,max_pool:usize)->Arc<Self>{
  Arc::new(Self{
   state:Mutex::new(PoolState{
    buffers:BTreeMap::new(),cached_bytes:0,cached_buffers:0,
   }),
   max_buffer,max_pool,
  })
 }
 pub fn cached_bytes(&self)->usize{
  self.state.lock().unwrap_or_else(|p|p.into_inner()).cached_bytes
 }
 pub fn cached_buffers(&self)->usize{
  self.state.lock().unwrap_or_else(|p|p.into_inner()).cached_buffers
 }
 pub fn checkout(self:&Arc<Self>,len:usize)->PooledBuffer{
  // Only lookup / metadata changes require the pool lock. Heap
  // allocation, resize and zeroing must happen outside it.
  let cached={
   let mut state=self.state.lock().unwrap_or_else(|p|p.into_inner());
   let class=state.buffers.range(len..).next().map(|(&capacity,_)|capacity);
   class.map(|capacity|{
    let bucket=state.buffers.get_mut(&capacity)
     .expect("capacity class selected from existing bucket");
    let bytes=bucket.pop().expect("capacity buckets are never empty");
    if bucket.is_empty(){state.buffers.remove(&capacity);}
    state.cached_bytes-=bytes.capacity();
    state.cached_buffers-=1;
    bytes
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
  // An empty Vec has zero capacity and would consume unbounded bucket
  // metadata while contributing zero bytes to the byte-only budget.
  // Oversize buffers are released rather than cached.
  if data.capacity()==0||data.capacity()>self.owner.max_buffer{return;}
  data.fill(0);data.clear();
  let mut pool=self.owner.state.lock().unwrap_or_else(|p|p.into_inner());
  if pool.cached_bytes.checked_add(data.capacity())
      .is_some_and(|n|n<=self.owner.max_pool){
   let capacity=data.capacity();
   pool.cached_bytes+=capacity;
   pool.cached_buffers+=1;
   pool.buffers.entry(capacity).or_default().push(data);
  }
 }
}
#[cfg(test)]
mod tests {
 use super::*;
 #[test]
 fn zero_capacity_leases_cannot_fill_unbounded_pool_metadata(){
  let pool=BufferPool::new(64,0);
  for _ in 0..5000 {
   drop(pool.checkout(0));
  }
  assert_eq!(pool.cached_bytes(),0);
  assert_eq!(pool.cached_buffers(),0);
  // A pool with a nonzero limit must also reject empty vectors,
  // even when there is unused byte capacity.
  let other=BufferPool::new(64,64);
  for _ in 0..5000{drop(other.checkout(0));}
  assert_eq!(other.cached_buffers(),0);
 }
 #[test]
 fn pool_uses_smallest_sufficient_capacity_bucket(){
  let pool=BufferPool::new(512,1024);
  let mut small=pool.checkout(32);
  let large=pool.checkout(256);
  small.as_mut_slice()[0]=13;
  drop(small);
  drop(large);
  assert_eq!(pool.cached_buffers(),2);
  let best=pool.checkout(20);
  assert_eq!(best.as_slice(),&[0u8;20]);
  assert_eq!(pool.cached_buffers(),1);
  assert!(pool.cached_bytes()>=256);
  drop(best);
  assert_eq!(pool.cached_buffers(),2);
 }
 #[test]
 fn pooled_buffers_keep_constant_time_capacity_accounting(){
  let pool=BufferPool::new(256,256);
  let first=pool.checkout(64);
  let second=pool.checkout(64);
  assert_eq!(pool.cached_buffers(),0);
  drop(first);
  assert_eq!(pool.cached_buffers(),1);
  let footprint=pool.cached_bytes();
  assert!((64..=256).contains(&footprint));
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
