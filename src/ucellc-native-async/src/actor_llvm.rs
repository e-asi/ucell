//! Version-fenced, read-only Actor snapshots for native LLVM async
//! handlers. No Actor state pointer, mutable reference, or native
//! function pointer is serialized across an await.
use std::collections::HashSet;
use std::path::Path;
use sha2::{Digest,Sha256};
use ucell_schema::{AsyncActorSnapshotContract,AsyncStatePatchPlan,Field,Kind,Schema,Value};
use super::actor_post_await;
use ucellc_parser::{Actor,Expr,Function,Item,Parameter,Program,Statement,Type};
use ucellc_async_mir;
use super::{Error,llvm_guest::{self,LlvmGuest}};

type Result<T>=std::result::Result<T,Error>;
fn fail<T>(message:impl Into<String>)->Result<T>{Err(Error(message.into()))}
fn scalar(ty:&Type)->Result<Kind>{
 if !ty.arguments.is_empty(){return fail("async Actor snapshot cannot contain generics");}
 match ty.name.as_str(){
  "i64"=>Ok(Kind::I64),"u64"=>Ok(Kind::U64),
  "bool"=>Ok(Kind::Bool),
  _=>fail(format!("async Actor snapshot rejects non-scalar field: {}",ty.name)),
 }
}
fn default(expr:&Expr,ty:Kind)->Result<Value>{
 match (ty,expr){
  (Kind::I64,Expr::Integer(n))=>Ok(Value::I64(*n)),
  (Kind::U64,Expr::Integer(n)) if *n>=0=>Ok(Value::U64(*n as u64)),
  (Kind::U64,Expr::UnsignedInteger(n))=>Ok(Value::U64(*n)),
  (Kind::Bool,Expr::Boolean(b))=>Ok(Value::Bool(*b)),
  (Kind::I64,Expr::Unary{operator,operand}) if operator=="-"=>match operand.as_ref(){
   Expr::Integer(n)=>n.checked_neg().map(Value::I64)
    .ok_or_else(||Error("signed default overflow".into())),
   _=>fail("state default must be a scalar literal"),
  },
  _=>fail("async Actor state default must match the scalar field type"),
 }
}
fn valid(name:&str)->bool{
 !name.is_empty()&&(name.as_bytes()[0].is_ascii_alphabetic()||
  name.as_bytes()[0]==b'_')&&name.bytes().all(|c|c.is_ascii_alphanumeric()||c==b'_')
}
fn snapshot_name(field:&str)->String{format!("__ucell_async_snapshot_{field}")}
/// Assignment targets containing grouped Actor state fields must
/// never become writable local snapshot variables after rewriting.
fn state_assignment_target(expr:&Expr)->bool{
 match expr{
  Expr::Field{..}=>true,
  Expr::Group(inner)=>state_assignment_target(inner),
  _=>false
 }
}
fn rewrite_expr(expr:&Expr,fields:&HashSet<String>)->Result<Expr>{
 Ok(match expr{
  Expr::Case{scrutinee,arms}=>Expr::Case{
   scrutinee:Box::new(rewrite_expr(scrutinee,fields)?),
   arms:arms.iter().map(|arm|Ok(ucellc_parser::MatchArm{
    pattern:arm.pattern.clone(),body:rewrite_body(&arm.body,fields,1)?,
   })).collect::<Result<_>>()?,
  },
  Expr::MapLiteral(..)|Expr::BinaryLiteral(..)|Expr::Comprehension{..}=>
   return fail("Map/Binary/comprehensions are not supported in async Actor snapshots"),
  Expr::Field{base,name} if matches!(base.as_ref(),Expr::Variable(v) if v=="state")=>{
   if !fields.contains(name){return fail(format!("unknown async Actor state field: {name}"));}
   Expr::Variable(snapshot_name(name))
  },
  Expr::Field{..}=>return fail("async Actor only supports read-only state.field snapshot"),
  Expr::Variable(name) if name=="state"||name.starts_with("__ucell_async_snapshot_")=>
   return fail("async Actor code references reserved state identifier"),
  Expr::Group(inner)=>Expr::Group(Box::new(rewrite_expr(inner,fields)?)),
  Expr::Unary{operator,operand}=>Expr::Unary{
   operator:operator.clone(),operand:Box::new(rewrite_expr(operand,fields)?)
  },
  Expr::Binary{operator,left,right}=>{
   if matches!(operator.as_str(),"="|"+="|"-="|"*="|"/="|"%=")
    && state_assignment_target(left){
     return fail("async Actor cannot mutate grouped or direct state snapshot");
    }
   Expr::Binary{operator:operator.clone(),
    left:Box::new(rewrite_expr(left,fields)?),
    right:Box::new(rewrite_expr(right,fields)?),
   }
  },
  Expr::Call{callee,arguments}=>Expr::Call{
   callee:Box::new(rewrite_expr(callee,fields)?),
   arguments:arguments.iter().map(|a|rewrite_expr(a,fields)).collect::<Result<_>>()?,
  },
  Expr::Record{fields:values,..}=>{
   for (_,value) in values{rewrite_expr(value,fields)?;}
   return fail("async Actor does not support struct/enum values");
  }
  Expr::Array(values)=>{
   for value in values{rewrite_expr(value,fields)?;}
   return fail("async Actor does not support array/slice values");
  }
  Expr::Index{base,index}=>{
   rewrite_expr(base,fields)?;rewrite_expr(index,fields)?;
   return fail("async Actor does not support array/string indexing");
  }
  Expr::Slice{base,start,end}=>{
   rewrite_expr(base,fields)?;
   for bound in start.iter().chain(end){rewrite_expr(bound,fields)?;}
   return fail("async Actor does not support array/string slicing");
  }
  other=>other.clone(),
 })
}
fn rewrite_body(body:&[Statement],fields:&HashSet<String>,depth:usize)->Result<Vec<Statement>>{
 if depth>32{return fail("async Actor body nesting exceeds 32");}
 body.iter().map(|s|Ok(match s{
  Statement::Let{name,ty,value}=>{
   if name=="state"||name.starts_with("__ucell_async_snapshot_"){
    return fail("async Actor local shadows reserved state snapshot");
   }
   Statement::Let{name:name.clone(),ty:ty.clone(),
    value:rewrite_expr(value,fields)?}
  },
  Statement::Return(value)=>Statement::Return(
   value.as_ref().map(|v|rewrite_expr(v,fields)).transpose()?
  ),
  Statement::Expr(expr)=>Statement::Expr(rewrite_expr(expr,fields)?),
  Statement::Block(body)=>Statement::Block(rewrite_body(body,fields,depth+1)?),
  Statement::If{condition,then_body,else_body}=>Statement::If{
   condition:rewrite_expr(condition,fields)?,
   then_body:rewrite_body(then_body,fields,depth+1)?,
   else_body:rewrite_body(else_body,fields,depth+1)?,
  },
  Statement::While{condition,body}=>Statement::While{
   condition:rewrite_expr(condition,fields)?,
   body:rewrite_body(body,fields,depth+1)?,
  },
  Statement::For{..}=>return fail("for traversal is not supported by async Actor handlers"),
  Statement::Break=>Statement::Break,
  Statement::Continue=>Statement::Continue,
  Statement::Match{scrutinee,arms}=>Statement::Match{
   scrutinee:rewrite_expr(scrutinee,fields)?,
   arms:arms.iter().map(|arm|Ok(ucellc_parser::MatchArm{
    pattern:arm.pattern.clone(),
    body:rewrite_body(&arm.body,fields,depth+1)?,
   })).collect::<Result<Vec<_>>>()?,
  },
 })).collect()
}
/// A declared Host admission protocol. No state/message native pointer
/// can enter an async frame. This is deliberately an IMMUTABLE snapshot;
/// any state mutation after an await requires transactional Actor code.
#[derive(Clone,Debug)]
pub struct ActorAsyncContract{
 pub actor:String,
 pub handler:String,
 pub message_id:u32,
 pub schema:Schema,
 /// Actor fields in declaration order, not HashMap iteration order.
 pub snapshot_field_ids:Vec<u32>,
 pub message_types:Vec<Kind>,
}
impl ActorAsyncContract{
 pub fn manifest(&self)->Result<AsyncActorSnapshotContract>{
  let mut ordered=Vec::with_capacity(self.snapshot_field_ids.len());
  for id in &self.snapshot_field_ids{
   let field=self.schema.fields.iter().find(|field|field.id==*id)
    .ok_or_else(||Error(format!("unknown native Actor state field {id}")))?;
   ordered.push((*id,field.kind));
  }
  let contract=AsyncActorSnapshotContract{
   actor_type_id:self.schema.type_id,
   schema_version:self.schema.version,
   message_id:self.message_id,
   qualified_handler:format!("{}.{}",self.actor,self.handler),
   state_fields:ordered,
   argument_types:self.message_types.clone(),
  };
  contract.validate(&self.schema).map_err(|e|
   Error(format!("invalid Actor async manifest: {e:?}"))
  )?;
  Ok(contract)
 }
 pub fn make_start_frame(
  &self,instance:u32,state:&Value,message:&Value
 )->Result<Vec<u8>>{
  self.manifest()?.make_start_frame(
   &self.schema,instance,state,message
  ).map_err(|e|Error(format!("native Actor async admission: {e:?}")))
 }
}
pub struct LlvmActorAsync{
 pub guest:LlvmGuest,
 pub contract:ActorAsyncContract,
 /// Authenticated release metadata; Host decodes via ucell-schema.
 pub contract_bytes:Vec<u8>,
 /// Canonical patch metadata MUST be included in the signed ARB.
 /// Never load state patch actions from unsigned sidecars.
 pub state_patch:Option<AsyncStatePatchPlan>,
 pub state_patch_bytes:Option<Vec<u8>>,
}
pub fn generate(
 program:&Program,actor_name:&str,handler_name:&str,
 version:u32,root:&Path
)->Result<LlvmActorAsync>{
 if !program.types.is_empty(){return fail("async Actor does not support struct/enum declarations");}
 if version==0{return fail("async Actor schema version must be nonzero");}
 if !valid(actor_name)||!valid(handler_name){
  return fail("async Actor requires ASCII identifiers");
 }
 let actor=program.items.iter().find_map(|item|match item{
  Item::Actor(actor) if actor.name==actor_name=>Some(actor),_=>None,
 }).ok_or_else(||Error(format!("unknown async Actor: {actor_name}")))?;
 make(program,actor,handler_name,version,root)
}
fn make(program:&Program,actor:&Actor,handler_name:&str,version:u32,root:&Path)
 ->Result<LlvmActorAsync>{
 if !actor.params.is_empty(){
  return fail("native async Actor constructors require a spawn ABI");
 }
 // Dispatch IDs are Actor-wide, not specific to the async backend.
 // A duplicate sync/async ID would make a canonical wire message
 // ambiguous even if the selected Handler itself were valid.
 let mut handler_names=HashSet::new();
 let mut handler_ids=HashSet::new();
 for h in &actor.handlers{
  if !valid(&h.name)||!handler_names.insert(h.name.clone()){
   return fail("invalid or duplicate Actor handler name");
  }
  let id=h.message_id.filter(|id|*id>0)
   .ok_or_else(||Error("every Actor Handler needs nonzero @id".into()))?;
  if !handler_ids.insert(id){return fail("duplicate Actor Handler message ID");}
 }
 let handler=actor.handlers.iter().find(|handler|handler.name==handler_name)
  .ok_or_else(||Error(format!("unknown async Actor Handler: {handler_name}")))?;
 if !handler.is_async{return fail("async Actor Handler must use async on");}
 let message_id=handler.message_id
  .filter(|id|*id>0).ok_or_else(||Error("async Handler needs nonzero @id".into()))?;
 if actor.state.len()>256||handler.params.len()>64{
  return fail("native async Actor snapshot/argument limits exceeded");
 }
 let mut state_names=HashSet::new();
 let mut state_ids=HashSet::new();
 let mut fields=Vec::new();
 let mut parameters=Vec::new();
 let mut field_ids=Vec::new();
 for field in &actor.state{
  if !valid(&field.name)||!state_names.insert(field.name.clone()){
   return fail("invalid or duplicate Actor state field");
  }
  let id=field.id.filter(|id|*id>0)
   .ok_or_else(||Error("async Actor state requires nonzero @id".into()))?;
  if !state_ids.insert(id){return fail("duplicate async Actor state field ID");}
  let kind=scalar(&field.ty)?;
  let value=default(&field.initial,kind)?;
  fields.push(Field{id,name:field.name.clone(),kind,default:Some(value)});
  field_ids.push(id);
  parameters.push(Parameter{name:snapshot_name(&field.name),ty:field.ty.clone()});
 }
 let mut names=HashSet::new();
 let mut arguments=Vec::new();
 for param in &handler.params{
  if !valid(&param.name)||param.name=="state"||
     param.name.starts_with("__ucell_async_snapshot_")||
     state_names.contains(&param.name)||!names.insert(param.name.clone()){
   return fail("invalid or reserved async Actor argument");
  }
  arguments.push(scalar(&param.ty)?);
  parameters.push(param.clone());
 }
 let mut hasher=Sha256::new();
 hasher.update(b"ucell.Actor.type_id.v1\0");
 hasher.update(program.module.as_deref().unwrap_or("").as_bytes());
 hasher.update(b"\0");
 hasher.update(actor.name.as_bytes());
 let digest:[u8;32]=hasher.finalize().into();
 let type_id=u128::from_le_bytes(digest[..16].try_into().expect("SHA256 length"));
 let schema=Schema{type_id,version,fields};
 schema.validate_definition().map_err(|e|Error(format!("bad Actor schema: {e:?}")))?;
 let (cleaned,patch)=actor_post_await::split(handler,&schema,message_id)?;
 let body=rewrite_body(&cleaned.body,&state_names,0)?;
 let function=Function{
  name:format!("{}_{}_snapshot_async",actor.name,handler.name),
  is_async:true,public:false,message_id:Some(message_id),
  type_params:Vec::new(),type_bounds:Vec::new(),where_clause:vec![],params:parameters,output:handler.output.clone(),body
 };
 let mir=ucellc_async_mir::lower(&function).map_err(|e|Error(e.0))?;
 let qualified=format!("{}.{}",actor.name,handler.name);
 let mut guest=llvm_guest::generate(&mir,type_id,version,&qualified,root)?;
 let contract=ActorAsyncContract{
  actor:actor.name.clone(),handler:handler.name.clone(),message_id,
  schema,snapshot_field_ids:field_ids,message_types:arguments
 };
 guest.generated.description.push_str(&format!(
  "async_actor_snapshot=read-only\nmessage_id={}\nstate_field_ids={:?}\nmessage_types={:?}\nstart_frame=Record {{1:U64(instance),2:Array(state snapshot then message args)}}\n",
  message_id,contract.snapshot_field_ids,contract.message_types
 ));
 let contract_bytes=contract.manifest()?.encode()
  .map_err(|e|Error(format!("encode Actor async contract: {e:?}")))?;
 let state_patch_bytes=patch.as_ref().map(|plan|plan.encode(&contract.schema))
  .transpose().map_err(|e|Error(format!("encode state patch: {e:?}")))?;
 if let Some(bytes)=&state_patch_bytes{
  guest.generated.description.push_str(&format!(
   "post_await_state_patch=required-signed-metadata\\npatch_bytes={}\\n",
   bytes.len()
  ));
 }
 Ok(LlvmActorAsync{
  guest,contract,contract_bytes,
  state_patch:patch,state_patch_bytes,
 })
}

#[cfg(test)]
mod tests{
 use super::*;
 use std::collections::BTreeMap;
 use ucell_schema::decode;
 use ucellc_parser::parse;
 #[test]
 fn grouped_actor_state_lvalue_is_never_silently_compiled_as_snapshot_write(){
  let source="actor Bank { state { gold:u64=5 } async on Credit(n:u64)->u64 { received:u64=await fetch(n); (state.gold)+=received; return received; } }";
  let program=parse(source).unwrap();
  assert!(generate(
   &program,"Bank","Credit",2,Path::new("/tmp")
  ).is_err(),"parenthesized state mutation must never bypass signed StateTicket patch");
 }
 #[test]
 fn bool_if_patch_is_signed_and_yields_distinct_candidates(){
  use ucell_schema::{AsyncStatePatchPlan,PatchOp,PatchInput};
  let source="actor Bank { state { gold:u64=10 } async on Credit(n:u64)->bool { approved:bool=await authorize(n); if approved  -> begin  state.gold+=10;  end;   _ -> begin  state.gold+=1;  end end  return approved; } }";
  let ast=parse(source).unwrap();
  let output=generate(&ast,"Bank","Credit",2,Path::new("/tmp")).unwrap();
  let bytes=output.state_patch_bytes.as_ref().unwrap();
  let patch=AsyncStatePatchPlan::decode(bytes,&output.contract.schema).unwrap();
  assert_eq!(patch.changes.len(),1);
  assert_eq!(patch.changes[0].op,PatchOp::Add);
  assert_eq!(patch.changes[0].input,PatchInput::SelectBool{
   when_true:Value::U64(10),when_false:Value::U64(1)
  });
  let old=ucell_schema::encode(&Value::Record(BTreeMap::from([
   (1,Value::U64(10))
  ]))).unwrap();
  let yes=patch.candidate(&output.contract.schema,&old,&Value::Bool(true)).unwrap();
  let no=patch.candidate(&output.contract.schema,&old,&Value::Bool(false)).unwrap();
  assert_eq!(yes,Value::Record(BTreeMap::from([(1,Value::U64(20))])));
  assert_eq!(no,Value::Record(BTreeMap::from([(1,Value::U64(11))])));
  assert!(output.guest.llvm_ir.contains("ret"));
 }
 #[test]
 fn reordered_conditional_multi_field_writes_have_stable_sorted_ids(){
  use ucell_schema::{AsyncStatePatchPlan,PatchOp,PatchInput};
  let source="actor Bank { state { gold:u64=10, bonus:u64=5 } async on Credit(n:u64)->bool { approved:bool=await authorize(n); if approved  -> begin  state.bonus+=10; state.gold+=3;  end;   _ -> begin  state.gold+=1; state.bonus+=0;  end end  return approved; } }";
  let generated=generate(&parse(source).unwrap(),
   "Bank","Credit",2,Path::new("/tmp")).unwrap();
  let plan=AsyncStatePatchPlan::decode(
   generated.state_patch_bytes.as_ref().unwrap(),
   &generated.contract.schema
  ).unwrap();
  assert_eq!(plan.changes.iter().map(|p|p.id).collect::<Vec<_>>(),
   vec![1,2]);
  assert!(plan.changes.iter().all(|p|p.op==PatchOp::Add));
  assert_eq!(plan.changes[0].input,PatchInput::SelectBool{
   when_true:Value::U64(3),when_false:Value::U64(1)
  });
  assert_eq!(plan.changes[1].input,PatchInput::SelectBool{
   when_true:Value::U64(10),when_false:Value::U64(0)
  });
  let old=ucell_schema::encode(&Value::Record(BTreeMap::from([
   (1,Value::U64(10)),(2,Value::U64(5))
  ]))).unwrap();
  assert_eq!(plan.candidate(
   &generated.contract.schema,&old,&Value::Bool(true)
  ).unwrap(),Value::Record(BTreeMap::from([
   (1,Value::U64(13)),(2,Value::U64(15))
  ])));
  assert_eq!(plan.candidate(
   &generated.contract.schema,&old,&Value::Bool(false)
  ).unwrap(),Value::Record(BTreeMap::from([
   (1,Value::U64(11)),(2,Value::U64(5))
  ])));
 }
 #[test]
 fn bool_match_patches_must_cover_both_arms_and_matching_fields(){
  use ucell_schema::{AsyncStatePatchPlan,PatchInput};
  let good="actor Bank { state { gold:u64=10 } async on Credit(n:u64)->bool { allowed:bool=await authorize(n); case allowed of true -> begin state.gold+=15; end; false -> begin state.gold+=0; end end return allowed; } }";
  let output=generate(&parse(good).unwrap(),"Bank","Credit",2,Path::new("/tmp")).unwrap();
  let plan=AsyncStatePatchPlan::decode(
   output.state_patch_bytes.as_ref().unwrap(),&output.contract.schema
  ).unwrap();
  assert!(matches!(plan.changes[0].input,PatchInput::SelectBool{..}));
  let rejected=[
   "actor Bank { state { gold:u64=10 } async on Credit(n:u64)->bool { allowed:bool=await authorize(n); if allowed  -> begin  state.gold+=10;  end end  return allowed; } }",
   "actor Bank { state { gold:u64=10, bonus:u64=0 } async on Credit(n:u64)->bool { allowed:bool=await authorize(n); if allowed  -> begin  state.gold+=10;  end;   _ -> begin  state.bonus+=2;  end end  return allowed; } }",
   "actor Bank { state { gold:u64=10 } async on Credit(n:u64)->bool { allowed:bool=await authorize(n); case allowed of true -> begin state.gold+=10; end; _ -> begin state.gold+=0; end end return allowed; } }",
   "actor Bank { state { gold:u64=10 } async on Credit(n:u64)->bool { allowed:bool=await authorize(n); if allowed  -> begin  state.gold+=n;  end;   _ -> begin  state.gold+=0;  end end  return allowed; } }",
  ];
  for source in rejected{
   assert!(generate(&parse(source).unwrap(),"Bank","Credit",2,
    Path::new("/tmp")).is_err(),"unsafe conditional patch: {source}");
  }
 }
 #[test]
 fn post_await_ticket_patch_is_extracted_and_code_remains_readonly(){
  use ucell_schema::{AsyncStatePatchPlan,PatchOp,PatchInput};
  let source="actor Bank { state { gold:u64=10, enabled:bool=true } async on Add(n:u64)->u64 { amount:u64=await fetch(n); state.gold += amount; return amount; } }";
  let program=parse(source).unwrap();
  let output=generate(&program,"Bank","Add",2,Path::new("/tmp")).unwrap();
  let bytes=output.state_patch_bytes.as_ref().expect("signed patch artifact");
  let plan=AsyncStatePatchPlan::decode(bytes,&output.contract.schema).unwrap();
  assert_eq!(plan.message_id,1);
  assert_eq!(plan.changes.len(),1);
  assert_eq!(plan.changes[0].id,1);
  assert_eq!(plan.changes[0].op,PatchOp::Add);
  assert_eq!(plan.changes[0].input,PatchInput::AsyncResult);
  // The LLVM async core never writes Actor state: the Host is solely
  // responsible for building a candidate and submitting mailbox CAS.
  let snapshot=ucell_schema::encode(&Value::Record(BTreeMap::from([
   (1,Value::U64(10)),(2,Value::Bool(true))
  ]))).unwrap();
  let candidate=plan.candidate(&output.contract.schema,&snapshot,&Value::U64(7))
   .unwrap();
  assert_eq!(candidate,Value::Record(BTreeMap::from([
   (1,Value::U64(17)),(2,Value::Bool(true))
  ])));
 }
 #[test]
 fn post_await_rejects_unsafe_or_ambiguous_state_patch_sources(){
  let bad=[
   // Pre-await writes are not covered by an original resume ticket.
   "actor B { state { n:u64=0 } async on A(x:u64)->u64 { state.n += x; y:u64=await fetch(x); return y; } }",
   // Nested conditions cannot hide a state mutation.
   "actor B { state { n:u64=0 } async on A(x:u64)->u64 { y:u64=await fetch(x); if y>0  -> begin  state.n += y;  end end  return y; } }",
   // Wrong return expression cannot act as unambiguous mapper input.
   "actor B { state { n:u64=0 } async on A(x:u64)->u64 { y:u64=await fetch(x); state.n += y; return y+1; } }",
   // Return result and target field must share an exact scalar kind.
   "actor B { state { n:bool=true } async on A(x:u64)->u64 { y:u64=await fetch(x); state.n = y; return y; } }",
   // A patch cannot appear before the first await.
   "actor B { state { n:u64=0 } async on A(x:u64)->u64 { state.n += x; return x; } }",
  ];
  for source in bad{
   let program=parse(source).unwrap();
   assert!(generate(&program,"B","A",1,Path::new("/tmp")).is_err(),
    "unsafe post-await patch accepted: {source}");
  }
 }
 #[test]
 fn async_actor_snapshot_compiles_to_native_llvm_and_validates_start_frame(){
  let program=parse("module game; actor Bank { state { gold:u64=10, enabled:bool=true } async on Fetch(n:u64)->u64 { amount:u64=await fetch(state.gold+n); return amount; } }").unwrap();
  let output=generate(&program,"Bank","Fetch",3,Path::new("/tmp/ucell")).unwrap();
  assert_eq!(output.contract.message_id,1);
  assert_eq!(output.contract.schema.version,3);
  let contract=AsyncActorSnapshotContract::decode(&output.contract_bytes).unwrap();
  assert_eq!(contract.message_id,1);
  assert_eq!(contract.qualified_handler,"Bank.Fetch");
  assert_eq!(contract.state_fields,vec![(1,Kind::U64),(2,Kind::Bool)]);
  contract.validate(&output.contract.schema).unwrap();
  assert_eq!(output.guest.generated.actor_type_id,output.contract.schema.type_id);
  assert!(output.guest.llvm_ir.contains("define i32 @ucell_async_Bank_Fetch_snapshot_async_step"));
  let state=Value::Record(BTreeMap::from([(1,Value::U64(42))]));
  let message=Value::Record(BTreeMap::from([
   (0,Value::U64(1)),(1,Value::U64(8))
  ]));
  let frame=output.contract.make_start_frame(9,&state,&message).unwrap();
  assert_eq!(decode(&frame).unwrap(),Value::Record(BTreeMap::from([
   (1,Value::U64(9)),(2,Value::Array(vec![
    Value::U64(42),Value::Bool(true),Value::U64(8)
   ]))
  ])));
  assert!(output.contract.make_start_frame(0,&state,&message).is_err());
 }
 #[test]
 fn readonly_actor_snapshot_match_is_rewritten_across_await(){
  let source="actor Bank { state { gold:u64=10, enabled:bool=true } async on Fetch(n:u64)->u64 { amount:u64=await fetch(state.gold+n); case state.enabled of true -> begin amount+=state.gold; end; false -> begin amount+=0; end end return amount; } }";
  let program=parse(source).unwrap();
  let generated=generate(&program,"Bank","Fetch",2,Path::new("/tmp")).unwrap();
  assert_eq!(generated.contract.message_id,1);
  assert!(generated.guest.llvm_ir.contains("br i1"));
  let illegal=parse("actor Bank { state { gold:u64=10 } async on Bad(n:u64)->u64 { amount:u64=await fetch(n); case true of true -> begin state.gold+=amount; end; false -> begin state.gold+=0; end end return amount; } }").unwrap();
  assert!(generate(&illegal,"Bank","Bad",1,Path::new("/tmp")).is_err());
 }
 #[test]
 fn async_actor_snapshot_rejects_mutable_state_writes_and_wrong_message_id(){
  let program=parse("actor Bank { state { gold:u64=10 } async on Change(n:u64)->u64 { state.gold += n; return state.gold; } }").unwrap();
  assert!(generate(&program,"Bank","Change",1,Path::new("/tmp")).is_err());
  let program=parse("actor Bank { state { gold:u64=10 } async on Fetch(n:u64)->u64 { amount:u64=await fetch(n); return amount; } }").unwrap();
  let generated=generate(&program,"Bank","Fetch",1,Path::new("/tmp")).unwrap();
  let state=Value::Record(BTreeMap::from([(1,Value::U64(10))]));
  let wrong=Value::Record(BTreeMap::from([
   (0,Value::U64(2)),(1,Value::U64(3))
  ]));
  assert!(generated.contract.make_start_frame(1,&state,&wrong).is_err());
 }

 #[test]
 fn cannot_publish_ambiguous_sync_and_async_actor_message_ids(){
  let src="actor Bank { state { n:u64=0 } on Get()->u64 { return state.n; } async on Fetch()->u64 { n:u64=await load(); return n; } }";
  let mut program=parse(src).unwrap();
  let Item::Actor(actor)=&mut program.items[0]else{panic!("expected Actor");};
  actor.handlers[1].message_id=actor.handlers[0].message_id;
  assert!(generate(&program,"Bank","Fetch",1,Path::new("/tmp")).is_err());
 }
}
