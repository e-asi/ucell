//! Signed bounded directory for many native async Actor state patches.
//! The directory is a canonical metadata blob inside the verified ARB,
//! never a loose project sidecar or a client-provided capability.
use std::collections::BTreeMap;
use crate::{Value,Schema,Error,encode,decode,AsyncStatePatchPlan};
const VERSION:u64=1;
const MAX_PATCH_HANDLERS:usize=usize::MAX;
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct AsyncStatePatchDirectory{
 pub patches:Vec<AsyncStatePatchPlan>
}
impl AsyncStatePatchDirectory{
 pub fn validate(&self,schema:&Schema)->Result<(),Error>{
  if self.patches.is_empty()||self.patches.len()>MAX_PATCH_HANDLERS{
   return Err(Error::Limit);
  }
  let mut previous=0u32;
  for plan in &self.patches{
   plan.validate(schema)?;
   if plan.message_id<=previous{return Err(Error::Invalid);}
   previous=plan.message_id;
  }
  Ok(())
 }
 pub fn select(&self,message_id:u32)->Option<&AsyncStatePatchPlan>{
  self.patches.binary_search_by_key(&message_id,|patch|
   patch.message_id
  ).ok().and_then(|index|self.patches.get(index))
 }
 pub fn encode(&self,schema:&Schema)->Result<Vec<u8>,Error>{
  self.validate(schema)?;
  let mut encoded=Vec::with_capacity(self.patches.len());
  for plan in &self.patches{
   encoded.push(Value::Bytes(plan.encode(schema)?));
  }
  encode(&Value::Record(BTreeMap::from([
   (1,Value::U64(VERSION)),
   (2,Value::Array(encoded))
  ])))
 }
 pub fn decode(raw:&[u8],schema:&Schema)->Result<Self,Error>{
  let value=decode(raw)?;
  if encode(&value)?.as_slice()!=raw{return Err(Error::Invalid);}
  let Value::Record(fields)=value else{return Err(Error::Invalid);};
  if fields.len()!=2||fields.get(&1)!=Some(&Value::U64(VERSION)){
   return Err(Error::Invalid);
  }
  let Some(Value::Array(items))=fields.get(&2) else{return Err(Error::Invalid);};
  if items.is_empty()||items.len()>MAX_PATCH_HANDLERS{return Err(Error::Limit);}
  let mut patches=Vec::with_capacity(items.len());
  for item in items{
   let Value::Bytes(bytes)=item else{return Err(Error::Invalid);};
   patches.push(AsyncStatePatchPlan::decode(bytes,schema)?);
  }
  let directory=Self{patches};
  directory.validate(schema)?;
  Ok(directory)
 }
}
#[cfg(test)]
mod tests{
 use super::*;
 use crate::{Field,Kind,FieldPatch,PatchOp,PatchInput};
 fn schema()->Schema{
  Schema{type_id:15,version:3,fields:vec![Field{
   id:1,name:"balance".into(),kind:Kind::U64,
   default:Some(Value::U64(0))
  }]}
 }
 fn plan(message_id:u32)->AsyncStatePatchPlan{
  AsyncStatePatchPlan{
   actor_type_id:15,schema_version:3,message_id,
   result_kind:Kind::U64,
   changes:vec![FieldPatch{
    id:1,op:PatchOp::Add,input:PatchInput::AsyncResult
   }]
  }
 }
 #[test]
 fn canonical_directory_roundtrip_and_handler_lookup(){
  let schema=schema();
  let directory=AsyncStatePatchDirectory{
   patches:vec![plan(5),plan(11)]
  };
  let raw=directory.encode(&schema).unwrap();
  assert_eq!(AsyncStatePatchDirectory::decode(&raw,&schema).unwrap(),
   directory);
  assert_eq!(directory.select(11).unwrap().message_id,11);
  assert!(directory.select(10).is_none());
 }
 #[test]
 fn duplicates_and_unsorted_patch_ids_are_rejected(){
  let schema=schema();
  let duplicates=AsyncStatePatchDirectory{
   patches:vec![plan(5),plan(5)]
  };
  assert!(duplicates.validate(&schema).is_err());
  let unsorted=AsyncStatePatchDirectory{
   patches:vec![plan(11),plan(5)]
  };
  assert!(unsorted.validate(&schema).is_err());
 }
}
