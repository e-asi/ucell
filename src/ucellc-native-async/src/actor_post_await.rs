//! Extremely restricted .cer Actor post-await state mutation lowering.
//! This module NEVER edits live Actor state. It emits an authenticated
//! metadata candidate recipe consumed by AsyncCommitSession + the
//! ORIGINAL StateTicket mailbox CAS. Nothing may mutate state during
//! native continuation execution.
use std::collections::{BTreeMap,HashMap};
use ucell_schema::{
 AsyncStatePatchPlan,FieldPatch,PatchOp,PatchInput,Kind,Schema,Value
};
use ucellc_parser::{Expr,Function,Statement,Pattern};
use super::{Error,Result};
fn error(message:&str)->Error{Error(message.into())}
fn awaited(stmt:&Statement)->bool{
 fn has(expr:&Expr)->bool{
  match expr{
   Expr::Case{scrutinee,arms}=>has(scrutinee)||arms.iter().any(|arm|arm.body.iter().any(awaited)),
   Expr::MapLiteral(..)|Expr::BinaryLiteral(..)|Expr::Comprehension{..}=>
    ucellc_parser::comprehension::children(expr).into_iter().any(has),
   Expr::Unary{operator,operand}=>operator=="await"||has(operand),
   Expr::Binary{left,right,..}=>has(left)||has(right),
   Expr::Call{callee,arguments}=>has(callee)||arguments.iter().any(has),
   Expr::Field{base,..}|Expr::Group(base)=>has(base),
   Expr::Record{fields,..}=>fields.iter().any(|(_,value)|has(value)),
   Expr::Array(values)=>values.iter().any(has),
   Expr::Index{base,index}=>has(base)||has(index),
   Expr::Slice{base,start,end}=>has(base)||start.iter().chain(end).any(|bound|has(bound)),
   _=>false
  }
 }
 match stmt{
  Statement::Let{value,..}|Statement::Expr(value)=>has(value),
  Statement::Return(Some(value))=>has(value),
  Statement::If{condition,then_body,else_body}=>has(condition)||
   then_body.iter().any(awaited)||else_body.iter().any(awaited),
  Statement::While{condition,body}=>has(condition)||body.iter().any(awaited),
  Statement::For{iterable,body,..}=>has(iterable)||body.iter().any(awaited),
  Statement::Match{scrutinee,arms}=>has(scrutinee)||
   arms.iter().any(|arm|arm.body.iter().any(awaited)),
  Statement::Block(body)=>body.iter().any(awaited),
  Statement::Return(None)|Statement::Break|Statement::Continue=>false,
 }
}
fn field_write(stmt:&Statement)->Option<(&str,&str,&Expr)>{
 let Statement::Expr(Expr::Binary{operator,left,right})=stmt else{
  return None;
 };
 let Expr::Field{base,name}=left.as_ref() else{return None;};
 if !matches!(base.as_ref(),Expr::Variable(state) if state=="state"){
  return None;
 }
 Some((name,operator,right))
}
fn value(expr:&Expr,kind:Kind,result_name:&str)->Result<PatchInput>{
 if matches!(expr,Expr::Variable(name) if name==result_name){
  return Ok(PatchInput::AsyncResult);
 }
 let literal=match (kind,expr){
  (Kind::Bool,Expr::Boolean(v))=>Value::Bool(*v),
  (Kind::I64,Expr::Integer(n))=>Value::I64(*n),
  (Kind::U64,Expr::Integer(n)) if *n>=0=>Value::U64(*n as u64),
  (Kind::U64,Expr::UnsignedInteger(n))=>Value::U64(*n),
  (Kind::I64,Expr::Unary{operator,operand}) if operator=="-"=>match operand.as_ref(){
   Expr::Integer(n)=>Value::I64(n.checked_neg()
    .ok_or_else(||error("post-await literal overflow"))?),
   _=>return Err(error("post-await patch requires scalar literal or returned value"))
  },
  _=>return Err(error("post-await patch requires scalar literal or returned value")),
 };
 Ok(PatchInput::Constant(literal))
}
/// Split trailing state writes out of native async code, leaving the
/// final return of the EXACT value to be consumed by the mapper.
/// The only accepted layout is:
///   ... await ...;
///   state.field += result;  // one or more distinct fields
///   return result;
/// No conditionals, borrow captures, native calls or new await inside
/// state-patch expressions. This avoids unsound mid-suspension writes.
/// Recognize one complete, exhaustive bool decision. Every
/// conditional patch branch must update the SAME set of unique
/// scalar fields in the SAME order, with the SAME operator, using
/// literal constants only. Arbitrary CFG and nested await are rejected.
fn decision_arms<'a>(
 stmt:&'a Statement,result_name:&str
)->Result<Option<(&'a [Statement],&'a [Statement])>>{
 match stmt{
  Statement::If{condition,then_body,else_body}=>{
   if !then_body.iter().chain(else_body.iter())
      .any(|stmt|field_write(stmt).is_some()){
    return Ok(None);
   }
   if !matches!(condition,Expr::Variable(name) if name==result_name){
    return Err(error("post-await patch if must test returned bool result"));
   }
   if then_body.is_empty()||else_body.is_empty(){
    return Err(error("post-await conditional requires both nonempty arms"));
   }
   Ok(Some((then_body,else_body)))
  }
  Statement::Match{scrutinee,arms}=>{
   if !arms.iter().flat_map(|arm|arm.body.iter())
      .any(|stmt|field_write(stmt).is_some()){
    return Ok(None);
   }
   if !matches!(scrutinee,Expr::Variable(name) if name==result_name)||
      arms.len()!=2{
    return Err(error("post-await match must cover returned bool exactly"));
   }
   let mut yes=None;let mut no=None;
   for arm in arms{
    match &arm.pattern{
     Pattern::Bool(true) if yes.is_none()=>yes=Some(arm.body.as_slice()),
     Pattern::Bool(false) if no.is_none()=>no=Some(arm.body.as_slice()),
     _=>return Err(error("post-await match needs true/false arms")),
    }
   }
   match (yes,no){
    (Some(yes),Some(no)) if !yes.is_empty()&&!no.is_empty()=>
     Ok(Some((yes,no))),
    _=>Err(error("nonexhaustive post-await bool match")),
   }
  }
  _=>Ok(None),
 }
}
fn reject_for(body:&[Statement])->Result<()>{
 for statement in body{
  match statement{
   Statement::For{..}=>return Err(error("for traversal is not supported by post-await Actor patches")),
   Statement::Block(body)|Statement::While{body,..}=>reject_for(body)?,
   Statement::If{then_body,else_body,..}=>{reject_for(then_body)?;reject_for(else_body)?;},
   Statement::Match{arms,..}=>for arm in arms{reject_for(&arm.body)?;},
   _=>{},
  }
 }
 Ok(())
}
pub fn split(
 handler:&Function,schema:&Schema,message_id:u32
)->Result<(Function,Option<AsyncStatePatchPlan>)>{
 if !handler.is_async{return Err(error("post-await patch requires async Actor handler"));}
 reject_for(&handler.body)?;
 let mut rewritten=handler.clone();
 let len=rewritten.body.len();
 let Some(Statement::Return(Some(Expr::Variable(result_name))))=
  rewritten.body.last() else{
  return Ok((rewritten,None));
 };
 let result_name=result_name.clone();
 let mut start=len-1;
 while start>0&&field_write(&rewritten.body[start-1]).is_some(){
  start-=1;
 }
 let choice=if start==len-1&&len>=2{
  decision_arms(&rewritten.body[len-2],&result_name)?
 }else{None};
 if start==len-1&&choice.is_none(){return Ok((rewritten,None));}
 if choice.is_some(){start=len-2;}
 // This profile requires an await in a preceding top-level statement,
 // not merely an await buried inside a branch that might not run.
 if !rewritten.body[..start].iter().any(|stmt|
  matches!(stmt,Statement::Let{..}|Statement::Expr(_))&&
  awaited(stmt)
 ){
  return Err(error("Actor state patches require a preceding top-level await"));
 }
 let kind=match handler.output.as_ref().map(|t|t.name.as_str()){
  Some("i64")=>Kind::I64,Some("u64")=>Kind::U64,
  Some("bool")=>Kind::Bool,
  _=>return Err(error("Actor patch requires scalar async result")),
 };
 let fields=schema.fields.iter().map(|f|
  (f.name.as_str(),(f.id,f.kind))
 ).collect::<HashMap<_,_>>();
 let mut patches=Vec::new();
 if let Some((true_arm,false_arm))=choice{
  if kind!=Kind::Bool{
   return Err(error("conditional post-await patch requires bool result"));
  }
  if true_arm.len()!=false_arm.len()||true_arm.len()>64{
   return Err(error("conditional state patch arms must cover same fields"));
  }
  // Each arm may mention independent fields in a different order.
  // Resolve by STABLE field IDs and sort deterministically; reject
  // duplicates, mismatched operations, nonliteral operands and any
  // field not written on BOTH paths before emitting one signed plan.
  let build_arm=|body:&[Statement]|->Result<BTreeMap<u32,(PatchOp,Value)>>{
   let mut writes=BTreeMap::new();
   for statement in body{
    let (name,operator,rhs)=field_write(statement)
     .ok_or_else(||error("conditional patch arms may contain only field writes"))?;
    let (id,field_kind)=*fields.get(name).ok_or_else(||
     error("unknown Actor state patch field")
    )?;
    let op=match operator{
     "="=>PatchOp::Set,"+="=>PatchOp::Add,"-="=>PatchOp::Subtract,
     _=>return Err(error("post-await conditional supports only = += -=")),
    };
    let PatchInput::Constant(constant)=value(
     rhs,field_kind,"__ucell_conditional_literal_only"
    )? else{
     return Err(error("conditional patch operand must be a literal constant"));
    };
    if writes.insert(id,(op,constant)).is_some(){
     return Err(error("duplicate Actor field write in conditional arm"));
    }
   }
   Ok(writes)
  };
  let yes=build_arm(true_arm)?;
  let no=build_arm(false_arm)?;
  if yes.is_empty()||yes.len()!=no.len(){
   return Err(error("conditional Actor patches require both full branches"));
  }
  for (id,(op,when_true)) in yes{
   let Some((false_op,when_false))=no.get(&id) else{
    return Err(error("conditional patch arms must write same field IDs"));
   };
   if op!=*false_op{
    return Err(error("conditional patch arms must use identical operators"));
   }
   patches.push(FieldPatch{
    id,op,input:PatchInput::SelectBool{
     when_true,when_false:when_false.clone()
    }
   });
  }
 }else{
  for stmt in &rewritten.body[start..len-1]{
   let (name,operator,rhs)=field_write(stmt)
    .ok_or_else(||error("invalid trailing patch"))?;
   let (id,field_kind)=*fields.get(name).ok_or_else(||
    error("unknown Actor state patch field")
   )?;
   let op=match operator{
    "="=>PatchOp::Set,"+="=>PatchOp::Add,"-="=>PatchOp::Subtract,
    _=>return Err(error("Actor patch supports only = += -="))
   };
   let input=value(rhs,field_kind,&result_name)?;
   if matches!(input,PatchInput::AsyncResult)&&field_kind!=kind{
    return Err(error("Actor patch result type differs from target field"));
   }
   patches.push(FieldPatch{id,op,input});
  }
 }
 let plan=AsyncStatePatchPlan{
  actor_type_id:schema.type_id,schema_version:schema.version,
  message_id,result_kind:kind,changes:patches,
 };
 plan.validate(schema).map_err(|e|Error(format!(
  "invalid signed Actor state patch: {e:?}"
 )))?;
 // Remove ONLY validated trailing writes. The compiled Guest returns
 // one bool/scalar and remains incapable of direct state mutations.
 rewritten.body.drain(start..len-1);
 Ok((rewritten,Some(plan)))
}
