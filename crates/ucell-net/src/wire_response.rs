//! Explicit response-version migration for hot-upgradable Actor RPC.
//! A reply must not be tagged with the caller's schema unless its Value
//! was actually produced for that schema or passed a registered adapter.
use std::collections::HashMap;
use std::panic::{catch_unwind,AssertUnwindSafe};
use std::sync::{Arc,Mutex};
use ucell_schema::Value;

#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum ResponseError{
 InvalidIdentity,DuplicateAdapter,MissingAdapter,Rejected,Panicked,
}
type Adapter=dyn Fn(Value)->Result<Value,ResponseError>+Send+Sync+'static;
#[derive(Default)]
pub struct WireResponseRegistry{
 adapters:Mutex<HashMap<(u128,u32,u32),Arc<Adapter>>>,
}
impl WireResponseRegistry{
 pub fn new()->Self{Self::default()}
 /// Register an explicit conversion from the ACTUAL Guest execution
 /// schema version to the CLIENT-requested response schema version.
 /// Duplicates are rejected rather than silently changing contracts
 /// while old suspended request work can still be completing.
 pub fn register<F>(
  &self,actor_type_id:u128,execution_version:u32,
  client_version:u32,adapter:F
 )->Result<(),ResponseError>
 where F:Fn(Value)->Result<Value,ResponseError>+Send+Sync+'static{
  if actor_type_id==0||execution_version==0||client_version==0||
     execution_version==client_version{
   return Err(ResponseError::InvalidIdentity);
  }
  let key=(actor_type_id,execution_version,client_version);
  let mut adapters=self.adapters.lock().unwrap_or_else(|e|e.into_inner());
  if adapters.contains_key(&key){return Err(ResponseError::DuplicateAdapter);}
  adapters.insert(key,Arc::new(adapter));
  Ok(())
 }
 /// Identity is safe ONLY when the execution and caller versions match.
 /// Any cross-version response without a registered adapter is rejected.
 /// The callback executes outside the registry lock and its panics are
 /// isolated from the host Actor runtime.
 pub fn adapt(
  &self,actor_type_id:u128,execution_version:u32,
  client_version:u32,value:Value
 )->Result<Value,ResponseError>{
  if actor_type_id==0||execution_version==0||client_version==0{
   return Err(ResponseError::InvalidIdentity);
  }
  if execution_version==client_version{return Ok(value);}
  let adapter={
   let adapters=self.adapters.lock().unwrap_or_else(|e|e.into_inner());
   adapters.get(&(actor_type_id,execution_version,client_version)).cloned()
  }.ok_or(ResponseError::MissingAdapter)?;
  catch_unwind(AssertUnwindSafe(||adapter(value)))
   .unwrap_or(Err(ResponseError::Panicked))
 }
 pub fn registered(&self)->usize{
  self.adapters.lock().unwrap_or_else(|e|e.into_inner()).len()
 }
}
#[cfg(test)]
mod tests{
 use super::*;
 #[test]
 fn cross_version_reply_cannot_be_relabelled_without_adapter(){
  let registry=WireResponseRegistry::new();
  assert_eq!(registry.adapt(100,2,1,Value::U64(5)),
   Err(ResponseError::MissingAdapter));
  assert_eq!(registry.adapt(100,1,1,Value::U64(5)),Ok(Value::U64(5)));
  registry.register(100,2,1,|value|match value{
   Value::U64(n)=>Ok(Value::I64(i64::try_from(n)
    .map_err(|_|ResponseError::Rejected)?)),
   _=>Err(ResponseError::Rejected),
  }).unwrap();
  assert_eq!(registry.adapt(100,2,1,Value::U64(7)),Ok(Value::I64(7)));
  assert_eq!(registry.adapt(100,2,1,Value::U64(u64::MAX)),
   Err(ResponseError::Rejected));
  assert_eq!(registry.register(100,2,1,Ok),Err(ResponseError::DuplicateAdapter));
 }
 #[test]
 fn adapter_panics_are_contained_outside_the_registry_lock(){
  let registry=WireResponseRegistry::new();
  registry.register(99,4,1,|_|panic!("converter panic")).unwrap();
  assert_eq!(registry.adapt(99,4,1,Value::Null),Err(ResponseError::Panicked));
  assert_eq!(registry.registered(),1);
 }
}
