//! Versioned, canonical result-to-state patch plan for the restricted
//! post-await Actor commit profile. The plan is metadata: ONLY a plan
//! obtained from a VERIFIED signed release may authorize mutation.
//! An arbitrary client must never supply a patch plan.
use std::collections::{BTreeMap,BTreeSet};
use crate::{Value,Kind,Schema,Error,encode,decode};
const MAX_OPS:usize=usize::MAX;
const VERSION_V1:u64=1;
const VERSION_V2:u64=2;
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum PatchOp{Set=1,Add=2,Subtract=3}
impl PatchOp{
 fn from_u64(n:u64)->Result<Self,Error>{
  match n{1=>Ok(Self::Set),2=>Ok(Self::Add),3=>Ok(Self::Subtract),
   _=>Err(Error::Invalid)}
 }
}
#[derive(Clone,Debug,PartialEq,Eq)]
pub enum PatchInput{
 /// Exact successful result from the native awaited continuation.
 AsyncResult,
 Constant(Value),
 /// Conditional fixed scalar operand, selected ONLY by the final
 /// native bool result. This is not arbitrary native expression
 /// evaluation and cannot read live Actor state after await.
 SelectBool{when_true:Value,when_false:Value},
}
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct FieldPatch{
 pub id:u32,pub op:PatchOp,pub input:PatchInput
}
/// Bind the native result to Actor schema identity and signed CodeImage.
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct AsyncStatePatchPlan{
 pub actor_type_id:u128,
 pub schema_version:u32,
 pub message_id:u32,
 pub result_kind:Kind,
 pub changes:Vec<FieldPatch>,
}
fn kind(value:&Value)->Option<Kind>{
 match value{
  Value::Bool(_)=>Some(Kind::Bool),
  Value::I64(_)=>Some(Kind::I64),
  Value::U64(_)=>Some(Kind::U64),
  Value::Text(_)=>Some(Kind::Text),
  _=>None,
 }
}
impl AsyncStatePatchPlan{
 pub fn validate(&self,schema:&Schema)->Result<(),Error>{
  schema.validate_definition()?;
  if self.actor_type_id==0||self.actor_type_id!=schema.type_id||
     self.schema_version==0||self.schema_version!=schema.version||
     self.message_id==0||self.changes.is_empty()||
     self.changes.len()>MAX_OPS{
   return Err(Error::WrongIdentity);
  }
  if !matches!(self.result_kind,Kind::I64|Kind::U64|Kind::Bool){
   return Err(Error::Invalid);
  }
  let mut seen=BTreeSet::new();
  for change in &self.changes{
   if change.id==0||!seen.insert(change.id){return Err(Error::DuplicateField(change.id));}
   let field=schema.fields.iter().find(|f|f.id==change.id)
    .ok_or(Error::MissingField(change.id))?;
   if !matches!(field.kind,Kind::I64|Kind::U64|Kind::Bool){
    return Err(Error::WrongType(change.id));
   }
   let input_kind=match &change.input{
    PatchInput::AsyncResult=>self.result_kind,
    PatchInput::Constant(v)=>kind(v).ok_or(Error::WrongType(change.id))?,
    PatchInput::SelectBool{when_true,when_false}=>{
     if self.result_kind!=Kind::Bool||
        kind(when_true)!=Some(field.kind)||
        kind(when_false)!=Some(field.kind){
      return Err(Error::WrongType(change.id));
     }
     field.kind
    }
   };
   if input_kind!=field.kind{return Err(Error::WrongType(change.id));}
   if change.op!=PatchOp::Set&&field.kind==Kind::Bool{
    return Err(Error::WrongType(change.id));
   }
  }
  Ok(())
 }
 /// Construct a COMPLETE candidate from the ORIGINAL ticket snapshot.
 /// The caller must pass it to the original ticket's Actor mailbox CAS.
 /// This does not mutate the live Actor and never retries native Effects.
 pub fn candidate(
  &self,schema:&Schema,snapshot:&[u8],native_result:&Value
 )->Result<Value,Error>{
  self.validate(schema)?;
  if kind(native_result)!=Some(self.result_kind){return Err(Error::Invalid);}
  let raw=decode(snapshot)?;
  if encode(&raw)?.as_slice()!=snapshot{return Err(Error::Invalid);}
  let Value::Record(mut fields)=schema.materialize(&raw)? else{
   return Err(Error::Invalid);
  };
  for patch in &self.changes{
   let existing=fields.get(&patch.id).ok_or(Error::MissingField(patch.id))?;
   let operand=match &patch.input{
    PatchInput::AsyncResult=>native_result,
    PatchInput::Constant(value)=>value,
    PatchInput::SelectBool{when_true,when_false}=>match native_result{
     Value::Bool(true)=>when_true,
     Value::Bool(false)=>when_false,
     _=>return Err(Error::Invalid),
    },
   };
   let updated=match (existing,operand,patch.op){
    (_,value,PatchOp::Set)=>value.clone(),
    (Value::I64(a),Value::I64(b),PatchOp::Add)=>
     Value::I64(a.checked_add(*b).ok_or(Error::Invalid)?),
    (Value::I64(a),Value::I64(b),PatchOp::Subtract)=>
     Value::I64(a.checked_sub(*b).ok_or(Error::Invalid)?),
    (Value::U64(a),Value::U64(b),PatchOp::Add)=>
     Value::U64(a.checked_add(*b).ok_or(Error::Invalid)?),
    (Value::U64(a),Value::U64(b),PatchOp::Subtract)=>
     Value::U64(a.checked_sub(*b).ok_or(Error::Invalid)?),
    _=>return Err(Error::WrongType(patch.id)),
   };
   fields.insert(patch.id,updated);
  }
  schema.materialize(&Value::Record(fields))
 }
 /// Exact canonical metadata bytes, to be included in the signed
 /// ARB manifest. Do not load from unsigned project sidecars.
 pub fn encode(&self,schema:&Schema)->Result<Vec<u8>,Error>{
  self.validate(schema)?;
  let changes=self.changes.iter().map(|patch|{
   let (input_kind,input_value)=match &patch.input{
    PatchInput::AsyncResult=>(1u64,Value::Null),
    PatchInput::Constant(value)=>(2u64,value.clone()),
    PatchInput::SelectBool{when_true,when_false}=>(
     3u64,Value::Record(BTreeMap::from([
      (1,when_true.clone()),(2,when_false.clone())
     ]))
    ),
   };
   Value::Record(BTreeMap::from([
    (1,Value::U64(patch.id as u64)),
    (2,Value::U64(patch.op as u64)),
    (3,Value::U64(input_kind)),
    (4,input_value),
   ]))
  }).collect::<Vec<_>>();
  encode(&Value::Record(BTreeMap::from([
   (1,Value::U64(if self.changes.iter().any(|patch|
    matches!(&patch.input,PatchInput::SelectBool{..})
   ){VERSION_V2}else{VERSION_V1})),
   (2,Value::Bytes(self.actor_type_id.to_le_bytes().to_vec())),
   (3,Value::U64(self.schema_version as u64)),
   (4,Value::U64(self.message_id as u64)),
   (5,Value::U64(match self.result_kind{
    Kind::I64=>1,Kind::U64=>2,Kind::Bool=>3,_=>return Err(Error::Invalid)
   })),
   (6,Value::Array(changes)),
  ])))
 }
 pub fn decode(bytes:&[u8],schema:&Schema)->Result<Self,Error>{
  let original=decode(bytes)?;
  if encode(&original)?.as_slice()!=bytes{return Err(Error::Invalid);}
  let Value::Record(fields)=original else{return Err(Error::Invalid);};
  let wire_version=match fields.get(&1){
   Some(Value::U64(VERSION_V1))=>VERSION_V1,
   Some(Value::U64(VERSION_V2))=>VERSION_V2,
   _=>return Err(Error::Invalid),
  };
  if fields.len()!=6{return Err(Error::Invalid);}
  let Value::Bytes(id)=fields.get(&2).ok_or(Error::Invalid)? else{
   return Err(Error::Invalid);
  };
  let actor_type_id=u128::from_le_bytes(
   id.as_slice().try_into().map_err(|_|Error::Invalid)?
  );
  let read=|field:u32|->Result<u64,Error>{
   let Some(Value::U64(value))=fields.get(&field) else{
    return Err(Error::Invalid);
   };
   Ok(*value)
  };
  let schema_version=u32::try_from(read(3)?).map_err(|_|Error::Invalid)?;
  let message_id=u32::try_from(read(4)?).map_err(|_|Error::Invalid)?;
  let result_kind=match read(5)?{
   1=>Kind::I64,2=>Kind::U64,3=>Kind::Bool,_=>return Err(Error::Invalid),
  };
  let Some(Value::Array(rows))=fields.get(&6) else{return Err(Error::Invalid);};
  if rows.is_empty()||rows.len()>MAX_OPS{return Err(Error::Limit);}
  let mut changes=Vec::with_capacity(rows.len());
  for row in rows{
   let Value::Record(v)=row else{return Err(Error::Invalid);};
   if v.len()!=4{return Err(Error::Invalid);}
   let number=|field:u32|->Result<u64,Error>{
    let Some(Value::U64(x))=v.get(&field) else{return Err(Error::Invalid);};
    Ok(*x)
   };
   let id=u32::try_from(number(1)?).map_err(|_|Error::Invalid)?;
   let op=PatchOp::from_u64(number(2)?)?;
   let input=match number(3)?{
    1 if v.get(&4)==Some(&Value::Null)=>PatchInput::AsyncResult,
    2=>PatchInput::Constant(v.get(&4).ok_or(Error::Invalid)?.clone()),
    3 if wire_version==VERSION_V2=>{
     let Some(Value::Record(choices))=v.get(&4) else{
      return Err(Error::Invalid);
     };
     if choices.len()!=2{return Err(Error::Invalid);}
     PatchInput::SelectBool{
      when_true:choices.get(&1).ok_or(Error::Invalid)?.clone(),
      when_false:choices.get(&2).ok_or(Error::Invalid)?.clone(),
     }
    }
    _=>return Err(Error::Invalid),
   };
   changes.push(FieldPatch{id,op,input});
  }
  let plan=Self{actor_type_id,schema_version,message_id,result_kind,changes};
  plan.validate(schema)?;
  if wire_version==VERSION_V2&&
     !plan.changes.iter().any(|patch|matches!(
      &patch.input,PatchInput::SelectBool{..}
     )){
   return Err(Error::Invalid);
  }
  Ok(plan)
 }
}
#[cfg(test)]
mod tests{
 use super::*;
 use crate::Field;
 fn schema()->Schema{
  Schema{type_id:27,version:2,fields:vec![
   Field{id:1,name:"gold".into(),kind:Kind::U64,default:Some(Value::U64(7))},
   Field{id:2,name:"enabled".into(),kind:Kind::Bool,default:Some(Value::Bool(true))}
  ]}
 }
 #[test]
 fn canonical_patch_candidate_roundtrips_without_modifying_ticket_snapshot(){
  let schema=schema();
  let plan=AsyncStatePatchPlan{
   actor_type_id:27,schema_version:2,message_id:4,result_kind:Kind::U64,
   changes:vec![FieldPatch{id:1,op:PatchOp::Add,input:PatchInput::AsyncResult}],
  };
  let data=plan.encode(&schema).unwrap();
  assert_eq!(AsyncStatePatchPlan::decode(&data,&schema).unwrap(),plan);
  let old=encode(&Value::Record(BTreeMap::from([(1,Value::U64(7))]))).unwrap();
  let candidate=plan.candidate(&schema,&old,&Value::U64(5)).unwrap();
  assert_eq!(candidate,Value::Record(BTreeMap::from([
   (1,Value::U64(12)),(2,Value::Bool(true))
  ])));
  assert_eq!(decode(&old).unwrap(),Value::Record(BTreeMap::from([
   (1,Value::U64(7))
  ])));
 }
 #[test]
 fn conditional_bool_result_selects_numeric_patch_atomically(){
  let schema=schema();
  let plan=AsyncStatePatchPlan{
   actor_type_id:27,schema_version:2,message_id:4,
   result_kind:Kind::Bool,changes:vec![
    FieldPatch{id:1,op:PatchOp::Add,input:PatchInput::SelectBool{
     when_true:Value::U64(10),when_false:Value::U64(1)
    }}
   ]
  };
  let bytes=plan.encode(&schema).unwrap();
  assert_eq!(AsyncStatePatchPlan::decode(&bytes,&schema).unwrap(),plan);
  let original=encode(&Value::Record(BTreeMap::from([
   (1,Value::U64(7))
  ]))).unwrap();
  let yes=plan.candidate(&schema,&original,&Value::Bool(true)).unwrap();
  let no=plan.candidate(&schema,&original,&Value::Bool(false)).unwrap();
  assert_eq!(yes,Value::Record(BTreeMap::from([
   (1,Value::U64(17)),(2,Value::Bool(true))
  ])));
  assert_eq!(no,Value::Record(BTreeMap::from([
   (1,Value::U64(8)),(2,Value::Bool(true))
  ])));
  assert!(plan.candidate(&schema,&original,&Value::U64(9)).is_err());
 }
 #[test]
 fn duplicate_fields_overflow_and_schema_mismatch_fail_closed(){
  let schema=schema();
  let mut plan=AsyncStatePatchPlan{
   actor_type_id:27,schema_version:2,message_id:4,result_kind:Kind::U64,
   changes:vec![FieldPatch{id:1,op:PatchOp::Add,input:PatchInput::AsyncResult}]
  };
  let maximum=encode(&Value::Record(BTreeMap::from([(1,Value::U64(u64::MAX))]))).unwrap();
  assert!(plan.candidate(&schema,&maximum,&Value::U64(1)).is_err());
  plan.changes.push(plan.changes[0].clone());
  assert!(matches!(plan.validate(&schema),Err(Error::DuplicateField(1))));
  plan.changes.pop();
  plan.schema_version=3;
  assert!(matches!(plan.validate(&schema),Err(Error::WrongIdentity)));
 }
}
