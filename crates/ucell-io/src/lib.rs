//! Generation-tagged I/O operation and pinned buffer lifecycle.
//! Abstract protocol only: OS-specific IOCP/epoll submission is pending.
//! Cancellation requests NEVER free an in-flight buffer until completion.
use std::pin::Pin;
use std::sync::{Mutex,MutexGuard};
#[derive(Clone,Copy,Debug,PartialEq,Eq,Hash)]
pub struct OpToken{pub slot:u64,pub generation:u64}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum OpError{Capacity,InvalidToken,Stale,NotReady}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum IoResult{Bytes(usize),Cancelled,Failed(i32)}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct Completion{pub result:IoResult,pub cancel_requested:bool}
struct Slot{
 generation:u64,
 buffer:Option<Pin<Box<[u8]>>>,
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
  let mut table=lock(&self.table);
  if table.active>=self.capacity{return Err(OpError::Capacity);}
  let buffer=Box::into_pin(bytes.into_boxed_slice());
  let (slot,generation)=if let Some(slot)=table.free.pop(){
   let entry=&mut table.slots[slot];
   entry.generation=entry.generation.checked_add(1).ok_or(OpError::Capacity)?;
   entry.buffer=Some(buffer);entry.cancel_requested=false;
   (slot,entry.generation)
  }else{
   let slot=table.slots.len();
   table.slots.push(Slot{generation:1,buffer:Some(buffer),cancel_requested:false});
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
 pub fn with_buffer<R>(
  &self,token:OpToken,inspect:impl FnOnce(&[u8])->R
 )->Result<R,OpError>{
  let mut table=lock(&self.table);
  let entry=Self::get(&mut table,token)?;
  let bytes=entry.buffer.as_ref().ok_or(OpError::NotReady)?;
  Ok(inspect(bytes.as_ref().get_ref()))
 }
 /// Only a confirmed OS completion may reclaim the buffer.
 /// Duplicate, late, or recycled-slot completions are rejected.
 pub fn complete(&self,token:OpToken,result:IoResult)->Result<Completion,OpError>{
  let mut table=lock(&self.table);
  let index=usize::try_from(token.slot).map_err(|_|OpError::InvalidToken)?;
  let entry=Self::get(&mut table,token)?;
  if let IoResult::Bytes(count)=result{
   if count>entry.buffer.as_ref().ok_or(OpError::NotReady)?.len(){
    return Err(OpError::InvalidToken);
   }
  }
  let cancelled=entry.cancel_requested;
  entry.buffer=None;
  table.free.push(index);table.active-=1;
  Ok(Completion{result,cancel_requested:cancelled})
 }
 pub fn active(&self)->usize{lock(&self.table).active}
}
#[cfg(test)]
mod tests{
 use super::*;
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
