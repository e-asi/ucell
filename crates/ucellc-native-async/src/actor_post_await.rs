//! Extremely restricted .cer Actor post-await state mutation lowering.
//! This module NEVER edits live Actor state. It emits an authenticated
//! metadata candidate recipe consumed by AsyncCommitSession + the
//! ORIGINAL StateTicket mailbox CAS. Nothing may mutate state during
//! native continuation execution.
use std::collections::HashMap;
use ucell_schema::{
 AsyncStatePatchPlan,FieldPatch,PatchOp,PatchInput,Kind,Schema,Value
};
use ucellc_parser::{Expr,Function,Statement};
use super::{Error,Result};
fn error(message:&str)->Error{Error(message.into())}
fn awaited(stmt:&Statement)->bool{
 fn has(expr:&Expr)->bool{
  match expr{
   Expr::Unary{operator,operand}=>operator=="await"||has(operand),
   Expr::Binary{left,right,..}=>has(left)||has(right),
   Expr::Call{callee,arguments}=>has(callee)||arguments.iter().any(has),
   Expr::Field{base,..}|Expr::Group(base)=>has(base),
   _=>false
  }
 }
 match stmt{
  Statement::Let{value,..}|Statement::Expr(value)=>has(value),
  Statement::Return(Some(value))=>has(value),
  Statement::If{condition,then_body,else_body}=>has(condition)||
   then_body.iter().any(awaited)||else_body.iter().any(awaited),
  Statement::While{condition,body}=>has(condition)||body.iter().any(awaited),
  Statement::Match{scrutinee,arms}=>has(scrutinee)||
   arms.iter().any(|arm|arm.body.iter().any(awaited)),
  Statement::Block(body)=>body.iter().any(awaited),
  Statement::Return(None)=>false,
 }
}
fn field_write<'a>(stmt:&'a Statement)->Option<(&'a str,&'a str,&'a Expr)>{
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
pub fn split(
 handler:&Function,schema:&Schema,message_id:u32
)->Result<(Function,Option<AsyncStatePatchPlan>)>{
 if !handler.is_async{return Err(error("post-await patch requires async Actor handler"));}
 let mut rewritten=handler.clone();
 let len=rewritten.body.len();
 let Some(Statement::Return(Some(Expr::Variable(result_name))))=
  rewritten.body.last() else{
  // No trailing result binding => no patch can be committed by this
  // limited profile, but the normal async guest is still permitted.
  return Ok((rewritten,None));
 };
 let result_name=result_name.clone();
 let mut start=len-1;
 while start>0&&field_write(&rewritten.body[start-1]).is_some(){
  start-=1;
 }
 if start==len-1{return Ok((rewritten,None));}
 if !rewritten.body[..start].iter().any(awaited){
  return Err(error("Actor state patches must follow an await"));
 }
 let kind=match handler.output.as_ref().map(|t|t.name.as_str()){
  Some("i64")=>Kind::I64,Some("u64")=>Kind::U64,
  Some("bool")=>Kind::Bool,
  _=>return Err(error("Actor patch requires scalar async result")),
 };
 let map=schema.fields.iter().map(|f|(f.name.as_str(),(f.id,f.kind)))
  .collect::<HashMap<_,_>>();
 let mut patches=Vec::new();
 for stmt in &rewritten.body[start..len-1]{
  let (name,operator,rhs)=field_write(stmt)
   .ok_or_else(||error("invalid trailing patch"))?;
  let (field_id,field_kind)=*map.get(name).ok_or_else(||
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
  patches.push(FieldPatch{id:field_id,op,input});
 }
 let plan=AsyncStatePatchPlan{
  actor_type_id:schema.type_id,schema_version:schema.version,
  message_id,result_kind:kind,changes:patches,
 };
 plan.validate(schema).map_err(|e|Error(format!(
  "invalid signed Actor state patch: {e:?}"
 )))?;
 // Remove only the trailing patch actions. The native guest computes
 // result exactly once; no second native call/effect is performed by
 // the candidate mapper.
 rewritten.body.drain(start..len-1);
 Ok((rewritten,Some(plan)))
}
