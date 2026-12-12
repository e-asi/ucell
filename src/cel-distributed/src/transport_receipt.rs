//! One reusable receipt cell per serial batch producer. Mutable ownership
//! prevents overlapping use; each armed acknowledgement is consumed once.
use super::reactor::BatchResult;
use std::sync::{Arc,Mutex,Condvar};
enum Value {Empty,Ready(BatchResult),Closed}
struct State {value:Value,armed:bool,waiting:bool}
struct Cell {state:Mutex<State>,ready:Condvar}
pub(crate) struct Receipt {cell:Arc<Cell>}
pub(crate) struct ReceiptAck(Option<Arc<Cell>>);
fn lock<T>(mutex:&Mutex<T>)->std::sync::MutexGuard<'_,T>{mutex.lock().unwrap_or_else(|e|e.into_inner())}
impl Receipt {
 pub fn new()->Self{Self{cell:Arc::new(Cell{state:Mutex::new(State{value:Value::Empty,armed:false,waiting:false}),ready:Condvar::new()})}}
 pub fn arm(&mut self)->ReceiptAck{
  let mut state=lock(&self.cell.state);assert!(!state.armed&&matches!(state.value,Value::Empty));state.armed=true;
  ReceiptAck(Some(Arc::clone(&self.cell)))
 }
 pub fn wait(&mut self)->Option<BatchResult>{
  let mut state=lock(&self.cell.state);
  loop{match std::mem::replace(&mut state.value,Value::Empty){
   Value::Ready(result)=>{state.waiting=false;state.armed=false;return Some(result)},
   Value::Closed=>{state.waiting=false;state.armed=false;return None},
   Value::Empty=>{state.waiting=true;state=self.cell.ready.wait(state).unwrap_or_else(|e|e.into_inner());},
  }}
 }
}
impl ReceiptAck {
 pub fn complete(mut self,result:BatchResult){
  let cell=self.0.take().unwrap();let mut state=lock(&cell.state);
  assert!(state.armed&&matches!(state.value,Value::Empty));state.value=Value::Ready(result);
  let notify=state.waiting;drop(state);if notify{cell.ready.notify_one();}
 }
}
impl Drop for ReceiptAck {
 fn drop(&mut self){
  let Some(cell)=self.0.take() else{return};let mut state=lock(&cell.state);
  if matches!(state.value,Value::Empty){state.value=Value::Closed;}
  let notify=state.waiting;drop(state);if notify{cell.ready.notify_one();}
 }
}
#[cfg(test)]
mod tests {
 use super::*;
 #[test]
 fn completed_and_abandoned_acknowledgements_allow_exact_reuse(){
  let mut receipt=Receipt::new();
  for index in 0..256 {
   let ack=receipt.arm();
   if index%2==0{ack.complete(Ok(vec![]));assert!(receipt.wait().unwrap().unwrap().is_empty());}
   else{drop(ack);assert!(receipt.wait().is_none());}
  }
 }
 #[test]
 fn blocking_wait_cannot_lose_a_result_or_sender_close(){
  let mut receipt=Receipt::new();
  for index in 0..64 {
   let ack=receipt.arm();
   let worker=std::thread::spawn(move||{if index%2==0{ack.complete(Ok(vec![]));}});
   if index%2==0{assert!(receipt.wait().unwrap().is_ok());}else{assert!(receipt.wait().is_none());}
   worker.join().unwrap();
  }
 }
 #[test]
 fn partial_failure_progress_survives_the_reusable_receipt(){
  use crate::transport::{BatchFailure,TransportError,Operation};
  let mut receipt=Receipt::new();
  receipt.arm().complete(Err(BatchFailure{error:TransportError::Disconnected{operation:Operation::Send,transferred:13},completed:vec![],partial:true}));
  let failure=receipt.wait().unwrap().unwrap_err();assert!(failure.partial);assert!(failure.completed.is_empty());assert_eq!(failure.error.transferred(),13);
  receipt.arm().complete(Ok(vec![]));assert!(receipt.wait().unwrap().is_ok());
 }
}
