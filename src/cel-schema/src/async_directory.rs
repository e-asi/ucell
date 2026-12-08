//! Authenticated multi-Handler Actor async directory. Exactly one
//! signed CodeImage owns all entries and every native frame identity.
//! Hybrid START carries a method selector; suspended frames carry an
//! immutable per-Handler FRAME_ID instead of an untrusted callback pointer.
use std::collections::{BTreeMap,HashSet};
use super::{Value,Schema,Error,encode,decode};
use super::AsyncActorSnapshotContract;

const MAGIC:&[u8]=b"CEL-ASYNC-ACTOR-DIRECTORY-v1";
pub const MAX_ASYNC_HANDLERS:usize=usize::MAX;

#[derive(Clone,Debug,PartialEq,Eq)]
pub struct AsyncActorDirectory{
 pub handlers:Vec<AsyncActorSnapshotContract>,
}
impl AsyncActorDirectory{
 pub fn validate(&self,schema:&Schema)->Result<(),Error>{
  if self.handlers.is_empty()||self.handlers.len()>MAX_ASYNC_HANDLERS{
   return Err(Error::Limit);
  }
  let mut ids=HashSet::new();
  let mut names=HashSet::new();
  for contract in &self.handlers{
   contract.validate(schema)?;
   if !ids.insert(contract.message_id)||!names.insert(&contract.qualified_handler){
    return Err(Error::DuplicateField(contract.message_id));
   }
  }
  Ok(())
 }
 pub fn encode(&self,schema:&Schema)->Result<Vec<u8>,Error>{
  self.validate(schema)?;
  let entries=self.handlers.iter()
   .map(|entry|entry.encode().map(Value::Bytes))
   .collect::<Result<Vec<_>,_>>()?;
  encode(&Value::Record(BTreeMap::from([
   (1,Value::Bytes(MAGIC.to_vec())),
   (2,Value::Array(entries)),
  ])))
 }
 pub fn decode(raw:&[u8])->Result<Self,Error>{
  let value=decode(raw)?;
  let Value::Record(fields)=value else{return Err(Error::Invalid)};
  if fields.len()!=2||fields.get(&1)!=Some(&Value::Bytes(MAGIC.to_vec())){
   return Err(Error::Invalid);
  }
  let Some(Value::Array(entries))=fields.get(&2) else{
   return Err(Error::Invalid);
  };
  if entries.is_empty()||entries.len()>MAX_ASYNC_HANDLERS{
   return Err(Error::Limit);
  }
  let mut handlers=Vec::with_capacity(entries.len());
  let mut ids=HashSet::new();
  let mut names=HashSet::new();
  for entry in entries{
   let Value::Bytes(raw)=entry else{return Err(Error::Invalid)};
   let contract=AsyncActorSnapshotContract::decode(raw)?;
   if !ids.insert(contract.message_id)||
      !names.insert(contract.qualified_handler.clone()){
    return Err(Error::DuplicateField(contract.message_id));
   }
   handlers.push(contract);
  }
  Ok(Self{handlers})
 }
 pub fn for_message(&self,message:&Value)->Result<&AsyncActorSnapshotContract,Error>{
  let Value::Record(fields)=message else{return Err(Error::Invalid)};
  let Some(Value::U64(id))=fields.get(&0) else{return Err(Error::Invalid)};
  let id=u32::try_from(*id).map_err(|_|Error::Invalid)?;
  self.handlers.iter().find(|handler|handler.message_id==id)
   .ok_or(Error::Invalid)
 }
 /// Hybrid-only START envelope. A dispatcher MUST remove the method
 /// selector before forwarding to the per-Handler GuestAsyncV1 bridge,
 /// which accepts the original 2-field START frame.
 pub fn make_start_frame(
  &self,schema:&Schema,instance:u32,state:&Value,message:&Value
 )->Result<Vec<u8>,Error>{
  self.validate(schema)?;
  let selected=self.for_message(message)?;
  let inner=selected.make_start_frame(schema,instance,state,message)?;
  let Value::Record(mut fields)=decode(&inner)? else{return Err(Error::Invalid)};
  if fields.insert(3,Value::U64(selected.message_id as u64)).is_some(){
   return Err(Error::Invalid);
  }
  encode(&Value::Record(fields))
 }
}

#[cfg(test)]
mod tests{
 use super::*;
 use crate::{Field,Kind};
 fn fixtures()->(Schema,AsyncActorDirectory){
  let schema=Schema{
   type_id:123,version:2,
   fields:vec![Field{id:1,name:"n".into(),kind:Kind::U64,
    default:Some(Value::U64(8))}],
  };
  let handler=|id,name:&str|AsyncActorSnapshotContract{
   actor_type_id:123,schema_version:2,message_id:id,
   qualified_handler:format!("Counter.{name}"),
   state_fields:vec![(1,Kind::U64)],
   argument_types:vec![Kind::Bool],
  };
  (schema,AsyncActorDirectory{
   handlers:vec![handler(5,"A"),handler(9,"B")],
  })
 }
 #[test]
 fn directory_roundtrips_and_selects_only_exact_handler(){
  let (schema,directory)=fixtures();
  let encoded=directory.encode(&schema).unwrap();
  let recovered=AsyncActorDirectory::decode(&encoded).unwrap();
  assert_eq!(directory,recovered);
  recovered.validate(&schema).unwrap();
  let state=Value::Record(BTreeMap::new());
  let msg=Value::Record(BTreeMap::from([
   (0,Value::U64(9)),(1,Value::Bool(true))
  ]));
  let bytes=recovered.make_start_frame(&schema,3,&state,&msg).unwrap();
  let Value::Record(fields)=decode(&bytes).unwrap() else{panic!()};
  assert_eq!(fields.get(&3),Some(&Value::U64(9)));
  assert_eq!(fields.get(&1),Some(&Value::U64(3)));
  assert_eq!(fields.get(&2),Some(&Value::Array(vec![
   Value::U64(8),Value::Bool(true)
  ])));
 }
 #[test]
 fn duplicate_message_ids_and_wrong_schema_are_rejected(){
  let (schema,mut directory)=fixtures();
  directory.handlers[1].message_id=5;
  assert!(directory.encode(&schema).is_err());
  let (_,mut directory)=fixtures();
  directory.handlers[1].schema_version=3;
  assert!(directory.encode(&schema).is_err());
  let (schema,directory)=fixtures();
  let wrong=Value::Record(BTreeMap::from([
   (0,Value::U64(42)),(1,Value::Bool(true))
  ]));
  assert!(directory.make_start_frame(&schema,3,
   &Value::Record(BTreeMap::new()),&wrong).is_err());
 }
}
