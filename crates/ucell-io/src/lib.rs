//! Generation-tagged I/O operation and pinned buffer lifecycle.
//! Abstract protocol only: OS-specific IOCP/epoll submission is pending.
//! Cancellation requests NEVER free an in-flight buffer until completion.
use std::sync::{Arc,Mutex,MutexGuard};
use ucell_lifecycle::{ImagePin,RetainReason};
#[derive(Clone,Copy,Debug,PartialEq,Eq,Hash)]
pub struct OpToken{pub slot:u64,pub generation:u64}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum OpError{Capacity,InvalidToken,Stale,NotReady,InvalidPinReason}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum IoResult{Bytes(usize),Cancelled,Failed(i32)}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct Completion{pub result:IoResult,pub cancel_requested:bool}
struct Slot{
 generation:u64,
 buffer:Option<Arc<[u8]>>,
 code_pin:Option<ImagePin>,
 cancel_requested:bool,
}
struct Table{
 slots:Vec<Slot>,free:Vec<usize>,active:usize,
}
pub struct OperationTable{table:Mutex<Table>,capacity:usize}
fn lock<T>(m:&Mutex<T>)->MutexGuard<'_,T>{
 m.lock().unwrap_or_else(|poisoned|poisoned.into_inner())
}
impl OperationTable{
 pub fn new(capacity:usize)->Self{
  Self{table:Mutex::new(Table{slots:Vec::new(),free:Vec::new(),active:0}),capacity}
 }
 /// Caller must arrange actual OS submission after acquiring this token.
 /// On a failed submission, call complete(token, Failed(...)) immediately.
 pub fn begin(&self,bytes:Vec<u8>)->Result<OpToken,OpError>{
  self.begin_internal(bytes,None)
 }
 /// A native OS operation retains its exact CodeImage through the final
 /// completion. A cancellation REQUEST only marks the token; it does not
 /// free the buffer nor this pin until complete() confirms OS completion.
 pub fn begin_pinned(&self,bytes:Vec<u8>,pin:ImagePin)->Result<OpToken,OpError>{
  if pin.reason()!=RetainReason::NativeIo{return Err(OpError::InvalidPinReason);}
  self.begin_internal(bytes,Some(pin))
 }
 fn begin_internal(&self,bytes:Vec<u8>,pin:Option<ImagePin>)->Result<OpToken,OpError>{
  let mut table=lock(&self.table);
  if table.active>=self.capacity{return Err(OpError::Capacity);}
  // Arc<[u8]> is an immutable, stable allocation for synchronous
  // nonblocking write calls, and can be retained outside the table mutex.
  let buffer:Arc<[u8]>=Arc::from(bytes.into_boxed_slice());
  let (slot,generation)=if let Some(&slot)=table.free.last(){
   // Do not pop the free index if generation increment fails.
   let next=table.slots[slot].generation.checked_add(1).ok_or(OpError::Capacity)?;
   table.free.pop();
   let entry=&mut table.slots[slot];
   entry.generation=next;
   entry.buffer=Some(buffer);
   entry.code_pin=pin;
   entry.cancel_requested=false;
   (slot,next)
  }else{
   let slot=table.slots.len();
   table.slots.push(Slot{
    generation:1,buffer:Some(buffer),code_pin:pin,cancel_requested:false
   });
   (slot,1)
  };
  table.active+=1;
  Ok(OpToken{slot:slot as u64,generation})
 }
 fn get<'a>(table:&'a mut Table,token:OpToken)->Result<&'a mut Slot,OpError>{
  let index=usize::try_from(token.slot).map_err(|_|OpError::InvalidToken)?;
  let slot=table.slots.get_mut(index).ok_or(OpError::InvalidToken)?;
  if slot.generation!=token.generation{return Err(OpError::Stale);}
  if slot.buffer.is_none(){return Err(OpError::NotReady);}
  Ok(slot)
 }
 pub fn cancel(&self,token:OpToken)->Result<bool,OpError>{
  let mut table=lock(&self.table);
  let entry=Self::get(&mut table,token)?;
  let first=!entry.cancel_requested;
  entry.cancel_requested=true;
  // Deliberately no buffer release here.
  Ok(first)
 }
 /// Snapshot a native I/O cancellation flag without releasing its
 /// buffer or its original signed CodeImage residency pin.
 pub fn cancelled(&self,token:OpToken)->Result<bool,OpError>{
  let mut table=lock(&self.table);
  Ok(Self::get(&mut table,token)?.cancel_requested)
 }
 pub fn with_buffer<R>(
  &self,token:OpToken,inspect:impl FnOnce(&[u8])->R
 )->Result<R,OpError>{
  let (bytes,pin)={
   let mut table=lock(&self.table);
   let entry=Self::get(&mut table,token)?;
   let bytes=Arc::clone(entry.buffer.as_ref().ok_or(OpError::NotReady)?);
   // Completion may race with an OS write that is still using a byte
   // slice. Keep BOTH bytes and native CodeImage alive until the
   // closure returns, independently of the operation-table state.
   (bytes,entry.code_pin.clone())
  };
  let result=inspect(&bytes);
  drop(pin);
  Ok(result)
 }
 /// Only a confirmed OS completion may reclaim the buffer.
 /// Duplicate, late, or recycled-slot completions are rejected.
 pub fn complete(&self,token:OpToken,result:IoResult)->Result<Completion,OpError>{
  let (cancelled,pin)={
   let mut table=lock(&self.table);
   let index=usize::try_from(token.slot).map_err(|_|OpError::InvalidToken)?;
   let entry=Self::get(&mut table,token)?;
   if let IoResult::Bytes(count)=result{
    if count>entry.buffer.as_ref().ok_or(OpError::NotReady)?.len(){
     return Err(OpError::InvalidToken);
    }
   }
   let cancelled=entry.cancel_requested;
   let pin=entry.code_pin.take();
   entry.buffer=None;
   table.free.push(index);table.active-=1;
   (cancelled,pin)
  };
  // Drop guest code residency OUTSIDE the operation-table lock. Native
  // DLL/SO destructor execution can reenter runtime or loader internals.
  drop(pin);
  Ok(Completion{result,cancel_requested:cancelled})
 }
 pub fn active(&self)->usize{lock(&self.table).active}
}
#[cfg(test)]
mod tests{
 use super::*;
 #[test]
 fn pinned_native_io_retains_code_until_os_completion(){
  use std::sync::Arc;
  use ucell_code_lifetime::CodeImage;
  use ucell_lifecycle::{ResidencyRegistry,RetainReason};
  let images=ResidencyRegistry::new();
  let id=[7u8;32];
  images.register(Arc::new(CodeImage::new(7,id,1,()))).unwrap();
  let table=OperationTable::new(1);
  let token=table.begin_pinned(vec![1,2,3],
   images.pin(id,RetainReason::NativeIo).unwrap()).unwrap();
  table.cancel(token).unwrap();
  assert_eq!(images.pins(id),Ok(1));
  assert!(!images.reclaim(id));
  table.complete(token,IoResult::Cancelled).unwrap();
  assert_eq!(images.pins(id),Ok(0));
  assert!(images.reclaim(id));
 }
 #[test]
 fn nonblocking_buffer_access_does_not_hold_global_table_lock(){
  let ops=OperationTable::new(1);
  let first=ops.begin(vec![7,8,9]).unwrap();
  let copied=ops.with_buffer(first,|bytes|{
   // A reentrant complete would have deadlocked when inspect() was
   // invoked under the global operation table mutex.
   assert_eq!(ops.complete(first,IoResult::Bytes(3)).unwrap().result,
    IoResult::Bytes(3));
   bytes.to_vec()
  }).unwrap();
  assert_eq!(copied,vec![7,8,9]);
  assert_eq!(ops.active(),0);
 }
 #[test]
 fn code_pin_survives_a_completion_race_during_buffer_use(){
  use std::sync::Arc;
  use ucell_code_lifetime::CodeImage;
  use ucell_lifecycle::ResidencyRegistry;
  let registry=ResidencyRegistry::new();
  let release=[41u8;32];
  registry.register(Arc::new(CodeImage::new(41,release,1,()))).unwrap();
  let ops=OperationTable::new(1);
  let token=ops.begin_pinned(vec![1,2,3],
   registry.pin(release,RetainReason::NativeIo).unwrap()).unwrap();
  let byte=ops.with_buffer(token,|bytes|{
   ops.complete(token,IoResult::Bytes(3)).unwrap();
   assert_eq!(registry.pins(release),Ok(1));
   assert!(!registry.reclaim(release));
   bytes[0]
  }).unwrap();
  assert_eq!(byte,1);
  assert_eq!(registry.pins(release),Ok(0));
  assert!(registry.reclaim(release));
 }
 #[test]
 fn cancellation_does_not_free_buffer(){
  let ops=OperationTable::new(1);
  let first=ops.begin(vec![1,2,3]).unwrap();
  assert_eq!(ops.cancel(first),Ok(true));
  assert_eq!(ops.active(),1);
  assert_eq!(ops.with_buffer(first,|v|v.to_vec()),Ok(vec![1,2,3]));
  assert_eq!(ops.begin(vec![]),Err(OpError::Capacity));
  let completed=ops.complete(first,IoResult::Cancelled).unwrap();
  assert!(completed.cancel_requested);
  let second=ops.begin(vec![4]).unwrap();
  assert_eq!(first.slot,second.slot);
  assert_ne!(first.generation,second.generation);
  assert_eq!(ops.complete(first,IoResult::Bytes(0)),Err(OpError::Stale));
 }
}
