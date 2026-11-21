//! Portable signed-artifact contract for starting an Actor's
//! read-only LLVM-native async continuation.
//!
//! Only scalar snapshot VALUES and message arguments are encoded.
//! Neither Actor pointers nor native callback pointers cross await.
//! The contract must be loaded from the same authenticated release
//! as the target GuestAsyncV1 CodeImage.
use std::collections::{BTreeMap,HashSet};
use super::{Value,Kind,Schema,Error,encode,decode};

const MAGIC:&[u8]=b"UCELL-ACTOR-ASYNC-CONTRACT-v1";
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct AsyncActorSnapshotContract{
 pub actor_type_id:u128,
 pub schema_version:u32,
 pub message_id:u32,
 pub qualified_handler:String,
 /// Actor fields in declaration order; they are the first frame args.
 pub state_fields:Vec<(u32,Kind)>,
 /// Message arguments in their declared positional order.
 pub argument_types:Vec<Kind>,
}
fn scalar(kind:Kind)->Result<u64,Error>{
 match kind{
  Kind::I64=>Ok(1),Kind::U64=>Ok(2),Kind::Bool=>Ok(3),
  _=>Err(Error::Invalid)
 }
}
fn read_scalar(n:u64)->Result<Kind,Error>{
 match n{1=>Ok(Kind::I64),2=>Ok(Kind::U64),3=>Ok(Kind::Bool),
  _=>Err(Error::Invalid)}
}
fn positive(n:u64)->Result<u32,Error>{
 u32::try_from(n).ok().filter(|n|*n>0).ok_or(Error::Invalid)
}
fn record(value:&Value)->Result<&BTreeMap<u32,Value>,Error>{
 let Value::Record(record)=value else{return Err(Error::Invalid);};
 Ok(record)
}
fn u64field(r:&BTreeMap<u32,Value>,id:u32)->Result<u64,Error>{
 let Some(Value::U64(n))=r.get(&id) else{return Err(Error::Invalid);};
 Ok(*n)
}
fn kind_matches(value:&Value,kind:Kind)->bool{
 matches!((value,kind),
  (Value::I64(_),Kind::I64)|(Value::U64(_),Kind::U64)|
  (Value::Bool(_),Kind::Bool))
}
impl AsyncActorSnapshotContract{
 pub fn validate(&self,schema:&Schema)->Result<(),Error>{
  schema.validate_definition()?;
  if self.actor_type_id!=schema.type_id{return Err(Error::WrongIdentity);}
  if self.schema_version!=schema.version{return Err(Error::Incompatible(0));}
  if self.message_id==0||self.qualified_handler.is_empty()||
   self.qualified_handler.len()>1024||
   !self.qualified_handler.is_ascii()||
   !self.qualified_handler.contains('.')||
   self.state_fields.len()!=schema.fields.len()||
   self.argument_types.len()>64{return Err(Error::Invalid);}
  let mut ids=HashSet::new();
  for (id,kind) in &self.state_fields{
   scalar(*kind)?;
   if !ids.insert(*id){return Err(Error::DuplicateField(*id));}
   let Some(field)=schema.fields.iter().find(|f|f.id==*id) else{
    return Err(Error::Invalid);
   };
   if field.kind!=*kind{return Err(Error::WrongType(*id));}
  }
  for kind in &self.argument_types{scalar(*kind)?;}
  Ok(())
 }
 pub fn encode(&self)->Result<Vec<u8>,Error>{
  if self.actor_type_id==0||self.schema_version==0||
   self.message_id==0||self.state_fields.len()>256||
   self.argument_types.len()>64{return Err(Error::Invalid);}
  let fields=self.state_fields.iter().map(|(id,kind)|{
   Ok(Value::Array(vec![Value::U64(*id as u64),
    Value::U64(scalar(*kind)?) ]))
  }).collect::<Result<Vec<_>,Error>>()?;
  let args=self.argument_types.iter().map(|kind|
   Ok(Value::U64(scalar(*kind)?))
  ).collect::<Result<Vec<_>,Error>>()?;
  encode(&Value::Record(BTreeMap::from([
   (1,Value::Bytes(MAGIC.to_vec())),
   (2,Value::U64(self.actor_type_id as u64)),
   (3,Value::U64((self.actor_type_id>>64) as u64)),
   (4,Value::U64(self.schema_version as u64)),
   (5,Value::U64(self.message_id as u64)),
   (6,Value::Text(self.qualified_handler.clone())),
   (7,Value::Array(fields)),
   (8,Value::Array(args)),
  ])))
 }
 pub fn decode(raw:&[u8])->Result<Self,Error>{
  let decoded=decode(raw)?;
  let fields=record(&decoded)?;
  if fields.len()!=8||
   fields.get(&1)!=Some(&Value::Bytes(MAGIC.to_vec())){
   return Err(Error::Invalid);
  }
  let type_id=u64field(fields,2)? as u128|
   ((u64field(fields,3)? as u128)<<64);
  let version=positive(u64field(fields,4)?)?;
  let message_id=positive(u64field(fields,5)?)?;
  let Some(Value::Text(handler))=fields.get(&6) else{
   return Err(Error::Invalid);
  };
  let Some(Value::Array(field_values))=fields.get(&7) else{
   return Err(Error::Invalid);
  };
  let Some(Value::Array(arg_values))=fields.get(&8) else{
   return Err(Error::Invalid);
  };
  if field_values.len()>256||arg_values.len()>64{return Err(Error::Limit);}
  let mut state_fields=Vec::with_capacity(field_values.len());
  for entry in field_values{
   let Value::Array(pair)=entry else{return Err(Error::Invalid);};
   if pair.len()!=2{return Err(Error::Invalid);}
   let (Value::U64(id),Value::U64(kind))=(&pair[0],&pair[1]) else{
    return Err(Error::Invalid);
   };
   state_fields.push((positive(*id)?,read_scalar(*kind)?));
  }
  let mut argument_types=Vec::with_capacity(arg_values.len());
  for arg in arg_values{
   let Value::U64(kind)=arg else{return Err(Error::Invalid);};
   argument_types.push(read_scalar(*kind)?);
  }
  let contract=Self{
   actor_type_id:type_id,schema_version:version,message_id,
   qualified_handler:handler.clone(),state_fields,argument_types,
  };
  if type_id==0||handler.len()>1024||handler.is_empty()||
   !handler.is_ascii()||!handler.contains('.')||
   state_fields_have_duplicates(&contract.state_fields){
   return Err(Error::Invalid);
  }
  Ok(contract)
 }
 /// Verify the exact signed schema and the canonical Actor message
 /// BEFORE manufacturing a new GuestAsyncV1 START frame. Neither
 /// schema migration nor CodeImage replacement is inferred here.
 pub fn make_start_frame(
  &self,schema:&Schema,instance:u32,state:&Value,message:&Value
 )->Result<Vec<u8>,Error>{
  if instance==0{return Err(Error::Invalid);}
  self.validate(schema)?;
  let materialized=schema.materialize(state)?;
  let state=record(&materialized)?;
  let msg=record(message)?;
  if msg.len()!=self.argument_types.len()+1||
   msg.get(&0)!=Some(&Value::U64(self.message_id as u64)){
   return Err(Error::Invalid);
  }
  let mut args=Vec::with_capacity(self.state_fields.len()+
   self.argument_types.len());
  for (id,kind) in &self.state_fields{
   let value=state.get(id).ok_or(Error::MissingField(*id))?;
   if !kind_matches(value,*kind){return Err(Error::WrongType(*id));}
   args.push(value.clone());
  }
  for (index,kind) in self.argument_types.iter().enumerate(){
   let id=u32::try_from(index+1).map_err(|_|Error::Limit)?;
   let value=msg.get(&id).ok_or(Error::MissingField(id))?;
   if !kind_matches(value,*kind){return Err(Error::WrongType(id));}
   args.push(value.clone());
  }
  encode(&Value::Record(BTreeMap::from([
   (1,Value::U64(instance as u64)),(2,Value::Array(args)),
  ])))
 }
}
fn state_fields_have_duplicates(fields:&[(u32,Kind)])->bool{
 let mut ids=HashSet::new();
 fields.iter().any(|(id,_)|!ids.insert(*id))
}

#[cfg(test)]
mod tests{
 use super::*;
 #[test]
 fn actor_snapshot_contract_roundtrip_preserves_u128_identity_and_order(){
  let schema=Schema{type_id:(6u128<<64)|123,version:2,fields:vec![
   super::super::Field{id:7,name:"enabled".into(),kind:Kind::Bool,
    default:Some(Value::Bool(true))},
   super::super::Field{id:1,name:"funds".into(),kind:Kind::U64,
    default:Some(Value::U64(10))},
  ]};
  let contract=AsyncActorSnapshotContract{
   actor_type_id:schema.type_id,schema_version:2,message_id:5,
   qualified_handler:"Bank.Fetch".into(),
   state_fields:vec![(7,Kind::Bool),(1,Kind::U64)],
   argument_types:vec![Kind::U64],
  };
  let data=contract.encode().unwrap();
  let parsed=AsyncActorSnapshotContract::decode(&data).unwrap();
  assert_eq!(parsed,contract);
  let state=Value::Record(BTreeMap::from([(1,Value::U64(30))]));
  let message=Value::Record(BTreeMap::from([
   (0,Value::U64(5)),(1,Value::U64(3))
  ]));
  let frame=parsed.make_start_frame(&schema,9,&state,&message).unwrap();
  assert_eq!(decode(&frame).unwrap(),Value::Record(BTreeMap::from([
   (1,Value::U64(9)),(2,Value::Array(vec![
    Value::Bool(true),Value::U64(30),Value::U64(3)
   ]))
  ])));
 }
 #[test]
 fn fail_closed_on_wrong_type_version_or_handler_admission(){
  let schema=Schema{type_id:1,version:1,fields:vec![
   super::super::Field{id:1,name:"n".into(),kind:Kind::I64,
    default:Some(Value::I64(4))}
  ]};
  let contract=AsyncActorSnapshotContract{
   actor_type_id:1,schema_version:1,message_id:8,
   qualified_handler:"A.Run".into(),state_fields:vec![(1,Kind::I64)],
   argument_types:vec![Kind::Bool],
  };
  assert!(contract.validate(&schema).is_ok());
  let state=Value::Record(BTreeMap::new());
  let bad=Value::Record(BTreeMap::from([
   (0,Value::U64(8)),(1,Value::I64(1))
  ]));
  assert!(contract.make_start_frame(&schema,1,&state,&bad).is_err());
  let other=Schema{version:2,..schema.clone()};
  assert_eq!(contract.validate(&other),Err(Error::Incompatible(0)));
 }
}
