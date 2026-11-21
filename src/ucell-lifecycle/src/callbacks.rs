//! Generation/registry-scoped native callback leases.
//! Never publish a raw native function pointer as a bare Rust return.
//! Unregister prevents NEW leases; in-flight leases retain old code.
use std::collections::BTreeMap;
use std::panic::{catch_unwind,AssertUnwindSafe};
use std::sync::atomic::{AtomicU64,Ordering};
use std::sync::{Arc,Mutex,MutexGuard};
use crate::{ImagePin,PinnedResource,RetainReason};

static NEXT_REGISTRY:AtomicU64=AtomicU64::new(1);
fn lock<T>(m:&Mutex<T>)->MutexGuard<'_,T>{
 m.lock().unwrap_or_else(|p|p.into_inner())
}
#[derive(Clone,Copy,Debug,PartialEq,Eq,Hash)]
pub struct CallbackId{
 pub registry:u64,
 pub sequence:u64,
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum CallbackError{
 Capacity,Closed,Exhausted,InvalidPinReason,Panicked,
}
struct CallbackEntry<F>{
 callback:Option<F>,
 pin:ImagePin,
}
impl<F>Drop for CallbackEntry<F>{
 fn drop(&mut self){
  // Native callback captures may execute DLL/SO drop glue.
  // The final ImagePin field still protects the original image.
  drop(self.callback.take());
 }
}
struct CallbackState<F>{
 next:u64,
 closed:bool,
 entries:BTreeMap<u64,Arc<CallbackEntry<F>>>,
}
/// Owns a bounded directory of process-local, version-pinned callbacks.
/// IDs are never reused within one registry, even after unregister.
/// Acquiring a callback returns an owned lease, not a raw FFI pointer.
pub struct CallbackRegistry<F>{
 id:u64,
 capacity:usize,
 state:Mutex<CallbackState<F>>,
}
/// Existing invocation remains valid after unregister or registry Drop.
pub struct CallbackLease<F>{
 entry:Arc<CallbackEntry<F>>,
}
impl<F>CallbackLease<F>{
 pub fn version(&self)->u64{self.entry.pin.code().version}
 /// User code executes without the registry mutex. Both the callback's
 /// panic payload and the returned result stay pinned to the old image.
 pub fn invoke<R>(
  &self,call:impl FnOnce(&F)->R
 )->Result<PinnedResource<R>,CallbackError>{
  let outcome=catch_unwind(AssertUnwindSafe(||
   call(self.entry.callback.as_ref().expect("leased callback alive"))
  ));
  match outcome{
   Ok(value)=>Ok(PinnedResource::new(value,self.entry.pin.clone())),
   Err(payload)=>{
    drop(payload);
    Err(CallbackError::Panicked)
   }
  }
 }
}
impl<F>CallbackRegistry<F>{
 pub fn new(capacity:usize)->Result<Self,CallbackError>{
  if capacity==0{return Err(CallbackError::Capacity);}
  let id=NEXT_REGISTRY.fetch_update(
   Ordering::Relaxed,Ordering::Relaxed,|id|id.checked_add(1)
  ).map_err(|_|CallbackError::Exhausted)?;
  Ok(Self{id,capacity,state:Mutex::new(CallbackState{
   next:1,closed:false,entries:BTreeMap::new()
  })})
 }
 pub fn id(&self)->u64{self.id}
 /// Register only callbacks guarded with RetainReason::Callback.
 /// Failed registration destroys user captures OUTSIDE the table mutex.
 pub fn register(&self,pin:ImagePin,callback:F)
 ->Result<CallbackId,CallbackError>{
  let valid=pin.reason()==RetainReason::Callback;
  let mut callback=Some(callback);
  let mut pin=Some(pin);
  let result={
   let mut state=lock(&self.state);
   if !valid{Err(CallbackError::InvalidPinReason)}
   else if state.closed{Err(CallbackError::Closed)}
   else if state.entries.len()>=self.capacity{Err(CallbackError::Capacity)}
   else{
    match state.next.checked_add(1){
     None=>Err(CallbackError::Exhausted),
     Some(next)=>{
      let sequence=state.next;
      state.next=next;
      let entry=Arc::new(CallbackEntry{
       callback:callback.take(),
       pin:pin.take().expect("registration still owns pin")
      });
      state.entries.insert(sequence,entry);
      Ok(CallbackId{registry:self.id,sequence})
     }
    }
   }
  };
  drop(callback);
  drop(pin);
  result
 }
 /// An acquire racing unregister either succeeds with a strong lease
 /// or fails; it never observes a freed callback.
 pub fn acquire(&self,id:CallbackId)->Option<CallbackLease<F>>{
  if id.registry!=self.id{return None;}
  lock(&self.state).entries.get(&id.sequence).cloned()
   .map(|entry|CallbackLease{entry})
 }
 /// Detach entry under lock, release its native captures AFTER unlock.
 /// Outstanding leases are unaffected and keep CodeImage resident.
 pub fn unregister(&self,id:CallbackId)->bool{
  if id.registry!=self.id{return false;}
  let removed=lock(&self.state).entries.remove(&id.sequence);
  let existed=removed.is_some();
  drop(removed);
  existed
 }
 /// Seal new registration/acquisition; Drop native captures outside lock.
 pub fn shutdown(&self){
  let drained={
   let mut state=lock(&self.state);
   state.closed=true;
   std::mem::take(&mut state.entries)
  };
  drop(drained);
 }
 pub fn is_closed(&self)->bool{lock(&self.state).closed}
 pub fn registered(&self)->usize{lock(&self.state).entries.len()}
}
impl<F>Drop for CallbackRegistry<F>{
 fn drop(&mut self){self.shutdown();}
}
#[cfg(test)]
mod tests{
 use super::*;
 use crate::ResidencyRegistry;
 use std::sync::Weak;
 use std::sync::atomic::{AtomicBool,Ordering};
 use ucell_code_lifetime::CodeImage;

 #[test]
 fn unregister_retains_inflight_callback_and_escaped_native_result(){
  let residency=Arc::new(ResidencyRegistry::new());
  let id=[125u8;32];
  residency.register(Arc::new(CodeImage::new(125,id,1,()))).unwrap();
  let callbacks=CallbackRegistry::new(2).unwrap();
  let key=callbacks.register(
   residency.pin(id,RetainReason::Callback).unwrap(),
   Arc::new(||42u64)
  ).unwrap();
  let lease=callbacks.acquire(key).unwrap();
  assert_eq!(lease.version(),125);
  assert!(callbacks.unregister(key));
  assert!(callbacks.acquire(key).is_none());
  assert_eq!(callbacks.registered(),0);
  assert!(!residency.reclaim(id));
  let callable=lease.invoke(Arc::clone).unwrap();
  drop(lease);
  assert_eq!(residency.pins(id),Ok(1));
  assert_eq!((callable.get())(),42u64);
  drop(callable);
  assert!(residency.reclaim(id));
 }
 #[test]
 fn unregister_and_shutdown_destructors_can_reenter_registry(){
  struct Reenter{
   owner:Weak<CallbackRegistry<Reenter>>,
   observed:Arc<AtomicBool>,
  }
  impl Drop for Reenter{
   fn drop(&mut self){
    let owner=self.owner.upgrade().unwrap();
    assert!(owner.registered()<=1);
    self.observed.store(true,Ordering::Release);
   }
  }
  let residency=ResidencyRegistry::new();
  let id=[126u8;32];
  residency.register(Arc::new(CodeImage::new(126,id,1,()))).unwrap();
  let callbacks=Arc::new(CallbackRegistry::new(2).unwrap());
  let observed=Arc::new(AtomicBool::new(false));
  let key=callbacks.register(
   residency.pin(id,RetainReason::Callback).unwrap(),
   Reenter{owner:Arc::downgrade(&callbacks),observed:Arc::clone(&observed)}
  ).unwrap();
  assert!(callbacks.unregister(key));
  assert!(observed.load(Ordering::Acquire));
  assert!(residency.reclaim(id));
  callbacks.shutdown();
  assert!(callbacks.is_closed());
 }
 #[test]
 fn closed_registry_and_foreign_ids_cannot_reacquire_or_reregister(){
  let residency=ResidencyRegistry::new();
  let id=[127u8;32];
  residency.register(Arc::new(CodeImage::new(127,id,1,()))).unwrap();
  // Explicit fn-pointer type accepts multiple independent noncapturing
  // closure literals; each closure expression has its own Rust type.
  let callbacks=CallbackRegistry::<fn()>::new(1).unwrap();
  let other=CallbackRegistry::<fn()>::new(1).unwrap();
  let key=callbacks.register(
   residency.pin(id,RetainReason::Callback).unwrap(),||()
  ).unwrap();
  assert!(other.acquire(key).is_none());
  assert!(!other.unregister(key));
  assert_eq!(callbacks.register(
   residency.pin(id,RetainReason::Callback).unwrap(),||()
  ),Err(CallbackError::Capacity));
  callbacks.shutdown();
  assert!(callbacks.acquire(key).is_none());
  assert_eq!(callbacks.register(
   residency.pin(id,RetainReason::Callback).unwrap(),||()
  ),Err(CallbackError::Closed));
  assert!(residency.reclaim(id));
 }

 #[test]
 fn concurrent_unregister_does_not_reclaim_callback_while_invocation_runs(){
  use std::sync::Barrier;
  use std::thread;
  let residency=Arc::new(ResidencyRegistry::new());
  let id=[128u8;32];
  residency.register(Arc::new(CodeImage::new(128,id,1,()))).unwrap();
  let callbacks=Arc::new(CallbackRegistry::<fn()->u64>::new(1).unwrap());
  let key=callbacks.register(
   residency.pin(id,RetainReason::Callback).unwrap(),||33u64
  ).unwrap();
  let started=Arc::new(Barrier::new(2));
  let proceed=Arc::new(Barrier::new(2));
  let lease=callbacks.acquire(key).unwrap();
  let enter=Arc::clone(&started);
  let exit=Arc::clone(&proceed);
  let worker=thread::spawn(move||lease.invoke(move|f|{
   enter.wait();
   exit.wait();
   f()
  }).unwrap());
  started.wait();
  assert!(callbacks.unregister(key));
  callbacks.shutdown();
  assert!(callbacks.acquire(key).is_none());
  assert!(callbacks.is_closed());
  assert_eq!(residency.pins(id),Ok(1));
  assert!(!residency.reclaim(id));
  proceed.wait();
  let value=worker.join().unwrap();
  assert_eq!(*value.get(),33);
  assert!(!residency.reclaim(id));
  drop(value);
  assert_eq!(residency.pins(id),Ok(0));
  assert!(residency.reclaim(id));
 }
}
