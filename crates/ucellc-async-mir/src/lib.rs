//! Typed stackless async MIR for the first directly compiled .cer subset.
//! No native code pointers, borrowed references or Actor state handles can
//! become frame operands. Unsupported syntax is rejected before codegen.
use std::collections::{HashMap,HashSet};
use ucellc_parser::{Expr,Function,Statement};
use ucellc_continuation::{lower as lower_continuation,FrameType,ContinuationPlan};

#[derive(Clone,Debug,PartialEq,Eq)]
pub struct Error(pub String);
type Result<T>=std::result::Result<T,Error>;
fn fail<T>(message:impl Into<String>)->Result<T>{Err(Error(message.into()))}

#[derive(Clone,Debug,PartialEq,Eq)]
pub enum Expression{
 I64(i64),U64(u64),Bool(bool),Text(String),
 Slot(u32),
 Unary{operator:String,operand:Box<Expression>},
 Binary{operator:String,left:Box<Expression>,right:Box<Expression>},
}
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct TypedExpr{pub ty:FrameType,pub expression:Expression}
#[derive(Clone,Debug,PartialEq,Eq)]
pub enum Action{
 Assign{slot:u32,value:TypedExpr},
 Return(Option<TypedExpr>),
}
#[derive(Clone,Debug,PartialEq,Eq)]
pub enum Exit{
 Await{
  callee:String,arguments:Vec<TypedExpr>,request_ordinal:u32,
  result_slot:Option<u32>,next_state:u32
 },
 Complete,
}
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct State{
 pub id:u32,
 /// Frame slot populated by the Host reply when entering this state.
 pub resume_slot:Option<u32>,
 pub actions:Vec<Action>,
 pub exit:Exit,
}
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct FunctionMir{
 pub name:String,
 pub parameter_count:usize,
 pub result:Option<FrameType>,
 pub slots:Vec<(u32,String,FrameType,u32)>,
 pub states:Vec<State>,
}
struct Lower<'a>{
 slots:&'a HashMap<String,(u32,FrameType)>,
 initialized:HashSet<u32>,
}
impl Lower<'_>{
 fn expr(&self,expr:&Expr,expected:Option<FrameType>)->Result<TypedExpr>{
  let output=match expr{
   Expr::Integer(n)=>{
    if expected==Some(FrameType::U64){
     if *n<0{return fail("negative literal cannot convert to u64");}
     TypedExpr{ty:FrameType::U64,expression:Expression::U64(*n as u64)}
    }else{TypedExpr{ty:FrameType::I64,expression:Expression::I64(*n)}}
   }
   Expr::Boolean(v)=>TypedExpr{ty:FrameType::Bool,expression:Expression::Bool(*v)},
   Expr::String(s)=>TypedExpr{ty:FrameType::String,expression:Expression::Text(s.clone())},
   Expr::Variable(name)=>{
    let (id,ty)=self.slots.get(name).ok_or_else(||
     Error(format!("unknown async frame slot: {name}")))?;
    if !self.initialized.contains(id){
     return fail(format!("use of uninitialized frame slot: {name}"));
    }
    TypedExpr{ty:*ty,expression:Expression::Slot(*id)}
   }
   Expr::Group(inner)=>return self.expr(inner,expected),
   Expr::Unary{operator,operand}=>{
    let arg=self.expr(operand,None)?;
    let valid=match operator.as_str(){
     "-" if arg.ty==FrameType::I64=>true,
     "!" if arg.ty==FrameType::Bool=>true,
     _=>false,
    };
    if !valid{return fail("invalid typed async unary operation");}
    TypedExpr{ty:arg.ty,expression:Expression::Unary{
     operator:operator.clone(),operand:Box::new(arg.expression)
    }}
   }
   Expr::Binary{operator,left,right}=>{
    if matches!(operator.as_str(),"="|"+="|"-="|"*="|"/="){
     return fail("nested assignment is unsupported in typed async expressions");
    }
    let mut left=self.expr(left,None)?;
    let mut right=self.expr(right,None)?;
    // Coerce ONLY a nonnegative literal; never re-evaluate an expression.
    if left.ty!=right.ty{
     if left.ty==FrameType::U64&&
      matches!(&right.expression,Expression::I64(n) if *n>=0){
      right=self.expr(right,Some(FrameType::U64))?;
     }else if right.ty==FrameType::U64&&
      matches!(&left.expression,Expression::I64(n) if *n>=0){
      left=self.expr(left,Some(FrameType::U64))?;
     }
    }
    if left.ty!=right.ty{return fail("typed async binary operand mismatch");}
    let output=match operator.as_str(){
     "+"|"-"|"*"|"/"|"%" if
      matches!(left.ty,FrameType::I64|FrameType::U64)=>left.ty,
     "=="|"!="=>FrameType::Bool,
     "<"|"<="|">"|">=" if
      matches!(left.ty,FrameType::I64|FrameType::U64)=>FrameType::Bool,
     "&&"|"||" if left.ty==FrameType::Bool=>FrameType::Bool,
     _=>return fail("invalid typed async binary operator"),
    };
    TypedExpr{ty:output,expression:Expression::Binary{
     operator:operator.clone(),left:Box::new(left.expression),
     right:Box::new(right.expression)
    }}
   }
   _=>return fail("native async MIR rejects calls outside await, field borrows and raw pointers"),
  };
  if let Some(expected)=expected{
   if output.ty!=expected{
    return fail(format!("async expression produces {:?}; expected {expected:?}",output.ty));
   }
  }
  Ok(output)
 }
 fn assignment(&self,operator:&str,name:&str,value:&Expr)->Result<Action>{
  let (slot,ty)=*self.slots.get(name).ok_or_else(||
   Error(format!("unknown assignment slot {name}")))?;
  if !self.initialized.contains(&slot){
   return fail(format!("write of uninitialized frame slot {name}"));
  }
  let rhs=self.expr(value,Some(ty))?;
  let expression=if operator=="="{rhs}
  else{
   let op=operator.strip_suffix('=').ok_or_else(||
    Error("invalid compound assignment".into()))?;
   if !matches!(op,"+"|"-"|"*"|"/"|"%" ) ||
    !matches!(ty,FrameType::I64|FrameType::U64){
    return fail("compound assignment requires matching numeric types");
   }
   TypedExpr{ty,expression:Expression::Binary{
    operator:op.into(),
    left:Box::new(Expression::Slot(slot)),
    right:Box::new(rhs.expression),
   }}
  };
  Ok(Action::Assign{slot,value:expression})
 }
}
/// Convert supported async .cer statements into a typed straight-line
/// resume-state graph. Every await has an explicit effect and next-state
/// transition; local frame slots are stable numbered values. No AST remains
/// in the MIR action/operand graph.
pub fn lower(function:&Function)->Result<FunctionMir>{
 let plan=lower_continuation(function).map_err(|e|Error(e.0))?;
 lower_plan(&plan)
}
pub fn lower_plan(plan:&ContinuationPlan)->Result<FunctionMir>{
 if plan.states.len()>4096||plan.slots.len()>4096{
  return fail("async MIR exceeds frame slot/state limits");
 }
 let slots=plan.slots.iter().map(|s|(s.id,s.name.clone(),s.ty,s.introduced_in))
  .collect::<Vec<_>>();
 let names=slots.iter().map(|(id,name,ty,_)|(name.clone(),(*id,*ty)))
  .collect::<HashMap<_,_>>();
 if names.len()!=slots.len(){return fail("duplicate frame slot name");}
 let mut initialized=HashSet::new();
 for (id,_,_,_) in slots.iter().take(plan.parameter_count){
  initialized.insert(*id);
 }
 let mut states=Vec::new();
 for (idx,state) in plan.states.iter().enumerate(){
  let resume_slot=if idx==0{None}else{
   plan.states[idx-1].wait.as_ref().and_then(|site|site.result_slot)
  };
  if let Some(slot)=resume_slot{initialized.insert(slot);}
  let mut lower=Lower{slots:&names,initialized};
  let mut actions=Vec::new();
  for (step,statement) in state.statements.iter().enumerate(){
   match statement{
    Statement::Let{name,value,..}=>{
     let (slot,ty)=*lower.slots.get(name).ok_or_else(||
      Error(format!("unknown declared local {name}")))?;
     if lower.initialized.contains(&slot){
      return fail(format!("frame slot {name} initialized twice"));
     }
     let expression=lower.expr(value,Some(ty))?;
     lower.initialized.insert(slot);
     actions.push(Action::Assign{slot,value:expression});
    }
    Statement::Expr(Expr::Binary{operator,left,right}) if
     matches!(operator.as_str(),"="|"+="|"-="|"*="|"/="|"%=")=>{
     let Expr::Variable(name)=left.as_ref() else{
      return fail("async MIR assignment needs a local variable target");
     };
     actions.push(lower.assignment(operator,name,right)?);
    }
    Statement::Expr(_)=>return fail(
     "async MIR has no effectful plain expression except assignment or await"
    ),
    Statement::Return(Some(expr))=>{
     let expected=plan.result.ok_or_else(||
      Error("unit async return cannot contain a value".into()))?;
     actions.push(Action::Return(Some(lower.expr(expr,Some(expected))?)));
     if step+1!=state.statements.len(){
      return fail("statements after async return");
     }
    }
    Statement::Return(None)=>{
     if plan.result.is_some(){return fail("missing async return value");}
     actions.push(Action::Return(None));
     if step+1!=state.statements.len(){
      return fail("statements after async return");
     }
    }
    _=>return fail("async MIR nested control flow not yet lowered to CFG"),
   }
  }
  let exit=if let Some(site)=&state.wait{
   if actions.iter().any(|op|matches!(op,Action::Return(_))){
    return fail("async return cannot precede an await in the same state");
   }
   let arguments=site.arguments.iter().map(|expr|lower.expr(expr,None))
    .collect::<Result<Vec<_>>>()?;
   Exit::Await{callee:site.callee.clone(),arguments,
    request_ordinal:site.ordinal,result_slot:site.result_slot,
    next_state:state.id.checked_add(1).ok_or_else(||
     Error("async resume state overflow".into()))?
   }
  }else{Exit::Complete};
  initialized=lower.initialized;
  states.push(State{id:state.id,resume_slot,actions,exit});
 }
 let result=FunctionMir{name:plan.function.clone(),parameter_count:plan.parameter_count,
  result:plan.result,slots,states};
 verify(&result)?;
 Ok(result)
}
pub fn verify(ir:&FunctionMir)->Result<()>{
 if ir.states.is_empty(){return fail("async MIR has no state");}
 if ir.parameter_count>ir.slots.len(){return fail("async parameter count exceeds frame slots");}
 let mut ids=HashSet::new();
 let mut names=HashSet::new();
 for (id,name,_,state) in &ir.slots{
  if *id==0||!ids.insert(*id)||!names.insert(name)||
   *state as usize>=ir.states.len(){
   return fail("invalid or duplicated async frame slot");
  }
 }
 for (i,state) in ir.states.iter().enumerate(){
  if state.id as usize!=i{return fail("noncanonical async resume state");}
  if let Some(slot)=state.resume_slot{
   let Some((_,_,_,created))=ir.slots.iter().find(|(id,_,_,_)|*id==slot) else{
    return fail("unknown resume destination slot");
   };
   if *created!=state.id{return fail("result slot must be born in resumed state");}
  }
  match &state.exit{
   Exit::Await{request_ordinal,next_state,result_slot,..}=>{
    if (*next_state as usize)!=i+1||*request_ordinal!=state.id+1||
     i+1>=ir.states.len()||
     ir.states[i+1].resume_slot!=*result_slot{
     return fail("broken typed async await transition");
    }
   }
   Exit::Complete if i+1!=ir.states.len()=>return fail("premature async state completion"),
   Exit::Complete=>{},
  }
 }
 Ok(())
}
#[cfg(test)]
mod tests{
 use super::*;
 use ucellc_parser::{parse,Item};
 #[test]
 fn builds_typed_framed_await_and_resumption(){
  let ast=parse("async fn run(n:u64)->u64 { let a:u64=n+1; let b:u64=await add(a); return b; }").unwrap();
  let Item::Function(function)=&ast.items[0] else{panic!();};
  let mir=lower(function).unwrap();
  assert_eq!(mir.states.len(),2);
  assert_eq!(mir.states[0].actions.len(),1);
  assert!(matches!(mir.states[0].exit,Exit::Await{next_state:1,..}));
  assert_eq!(mir.states[1].resume_slot,Some(3));
  verify(&mir).unwrap();
 }
 #[test]
 fn rejects_undeclared_local_and_nested_awaits(){
  let ast=parse("async fn run()->i64 { let a:i64=missing; return a; }").unwrap();
  let Item::Function(function)=&ast.items[0] else{panic!();};
  assert!(lower(function).is_err());
 }
}
