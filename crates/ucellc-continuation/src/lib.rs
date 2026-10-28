//! Restricted async/await lowering into an explicit stackless state graph.
//! This compiler plan is NOT executable native guest lowering yet.
use std::collections::{HashMap,HashSet};
use ucellc_parser::{Expr,Function,Statement,Type};
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct Error(pub String);
type Result<T>=std::result::Result<T,Error>;
fn fail<T>(message:impl Into<String>)->Result<T>{Err(Error(message.into()))}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum FrameType{I64,U64,Bool,String}
impl FrameType{
 fn from_type(ty:&Type)->Result<Self>{
  if !ty.arguments.is_empty(){return fail("generic frame type not supported");}
  match ty.name.as_str(){
   "i64"=>Ok(Self::I64),"u64"=>Ok(Self::U64),"bool"=>Ok(Self::Bool),
   "String"=>Ok(Self::String),
   _=>fail(format!("unsupported frame type: {}",ty.name)),
  }
 }
}
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct FrameSlot{
 pub id:u32,pub name:String,pub ty:FrameType,pub introduced_in:u32,
}
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct AwaitSite{
 pub callee:String,pub arguments:Vec<Expr>,
 pub result_slot:Option<u32>,pub ordinal:u32,
}
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct ResumeState{
 pub id:u32,pub statements:Vec<Statement>,pub wait:Option<AwaitSite>,
}
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct ContinuationPlan{
 pub function:String,pub result:Option<FrameType>,
 pub parameter_count:usize,
 pub slots:Vec<FrameSlot>,pub states:Vec<ResumeState>,
}
fn has_await(value:&Expr)->bool{
 match value{
  Expr::Unary{operator,operand}=>operator=="await"||has_await(operand),
  Expr::Binary{left,right,..}=>has_await(left)||has_await(right),
  Expr::Call{callee,arguments}=>has_await(callee)||arguments.iter().any(has_await),
  Expr::Field{base,..}|Expr::Group(base)=>has_await(base),
  _=>false,
 }
}
fn contains_await(statement:&Statement)->bool{
 match statement{
  Statement::Let{value,..}|Statement::Expr(value)=>has_await(value),
  Statement::Return(Some(v))=>has_await(v),
  Statement::Return(None)=>false,
  Statement::Block(body)=>body.iter().any(contains_await),
  Statement::If{condition,then_body,else_body}=>has_await(condition)||
   then_body.iter().any(contains_await)||else_body.iter().any(contains_await),
  Statement::While{condition,body}=>has_await(condition)||
   body.iter().any(contains_await),
 }
}
fn infer(expr:&Expr,known:&HashMap<String,FrameType>)->Result<FrameType>{
 match expr{
  Expr::Integer(_)=>Ok(FrameType::I64),
  Expr::Boolean(_)=>Ok(FrameType::Bool),
  Expr::String(_)=>Ok(FrameType::String),
  Expr::Variable(name)=>known.get(name).copied().ok_or_else(||
   Error(format!("unknown frame local: {name}"))),
  Expr::Group(inner)=>infer(inner,known),
  _=>fail("async frame local needs explicit type"),
 }
}
fn await_target(expr:&Expr)->Result<(String,Vec<Expr>)>{
 let Expr::Unary{operator,operand}=expr else{return fail("expected await");};
 if operator!="await"{return fail("expected await");}
 let Expr::Call{callee,arguments}=operand.as_ref() else{
  return fail("await currently requires a call");
 };
 let Expr::Variable(name)=callee.as_ref() else{
  return fail("await callee must be a named function");
 };
 if arguments.iter().any(has_await){return fail("nested await not yet lowered");}
 Ok((name.clone(),arguments.clone()))
}
/// Top-level await points produce one state each. All live top-level scalar
/// locals are conservatively retained in the frame. Their lifetime must be
/// bound to the old CodeImage until the frame has reached a terminal state.
pub fn lower(function:&Function)->Result<ContinuationPlan>{
 if !function.is_async{return fail("expected async function/handler");}
 let result=function.output.as_ref().map(FrameType::from_type).transpose()?;
 let mut names=HashMap::new();
 let mut slots=Vec::new();
 for param in &function.params{
  if param.name=="state"||names.contains_key(&param.name){return fail("duplicate/reserved parameter");}
  let ty=FrameType::from_type(&param.ty)?;
  let id=u32::try_from(slots.len()+1).map_err(|_|Error("too many frame slots".into()))?;
  slots.push(FrameSlot{id,name:param.name.clone(),ty,introduced_in:0});
  names.insert(param.name.clone(),ty);
 }
 let mut states=Vec::new();
 let mut current=Vec::new();
 let mut ordinal=0u32;
 let mut returned=false;
 for statement in &function.body{
  if returned{return fail("unreachable code after return");}
  let awaiting=match statement{
   Statement::Let{name,ty,value} if matches!(value,Expr::Unary{operator,..} if operator=="await")=>{
    let (callee,args)=await_target(value)?;
    if name=="state"||names.contains_key(name){return fail("duplicate/reserved frame local");}
    let Some(ty)=ty else{return fail("await binding requires explicit type");};
    let ty=FrameType::from_type(ty)?;
    let next=ordinal.checked_add(1).ok_or_else(||Error("await site overflow".into()))?;
    let id=u32::try_from(slots.len()+1).map_err(|_|Error("too many frame slots".into()))?;
    slots.push(FrameSlot{id,name:name.clone(),ty,introduced_in:next});
    names.insert(name.clone(),ty);
    Some((callee,args,Some(id)))
   }
   Statement::Expr(value) if matches!(value,Expr::Unary{operator,..} if operator=="await")=>{
    let (callee,args)=await_target(value)?;
    Some((callee,args,None))
   }
   _=>None,
  };
  if let Some((callee,arguments,result_slot))=awaiting{
   ordinal=ordinal.checked_add(1).ok_or_else(||Error("await site overflow".into()))?;
   states.push(ResumeState{id:ordinal-1,
    statements:std::mem::take(&mut current),
    wait:Some(AwaitSite{callee,arguments,result_slot,ordinal})});
   continue;
  }
  if contains_await(statement){
   return fail("nested await in control flow/return/expression requires future CFG lowering");
  }
  if let Statement::Let{name,ty,value}=statement{
   if name=="state"||names.contains_key(name){return fail("duplicate/reserved frame local");}
   let kind=match ty{
    Some(ty)=>FrameType::from_type(ty)?,
    None=>infer(value,&names)?,
   };
   let id=u32::try_from(slots.len()+1).map_err(|_|Error("too many frame slots".into()))?;
   slots.push(FrameSlot{id,name:name.clone(),ty:kind,introduced_in:ordinal});
   names.insert(name.clone(),kind);
  }
  if matches!(statement,Statement::Return(_)){returned=true;}
  current.push(statement.clone());
 }
 states.push(ResumeState{id:ordinal,statements:current,wait:None});
 if result.is_some()&&!returned{
  return fail("non-unit async function requires explicit final top-level return");
 }
 let plan=ContinuationPlan{function:function.name.clone(),result,
  parameter_count:function.params.len(),slots,states};
 verify(&plan)?;
 Ok(plan)
}
pub fn verify(plan:&ContinuationPlan)->Result<()>{
 if plan.states.is_empty(){return fail("empty continuation");}
 if plan.parameter_count>plan.slots.len(){return fail("invalid parameter frame size");}
 let mut slot_ids=HashSet::new();
 for slot in &plan.slots{
  if slot.id==0||!slot_ids.insert(slot.id){return fail("duplicate frame slot");}
  if slot.introduced_in as usize>=plan.states.len(){
   return fail("invalid frame slot state");
  }
 }
 for (i,state) in plan.states.iter().enumerate(){
  if state.id as usize!=i{return fail("noncanonical resume order");}
  match &state.wait{
   Some(site)=>{
    if i+1>=plan.states.len()||site.ordinal!=state.id+1{
     return fail("await site must resume in next state");
    }
    if let Some(id)=site.result_slot{
     if !slot_ids.contains(&id){return fail("unknown await result slot");}
    }
   }
   None if i+1!=plan.states.len()=>return fail("only final state can terminate"),
   None=>{},
  }
 }
 Ok(())
}
#[cfg(test)]
mod tests{
 use super::*;
 use ucellc_parser::{parse,Item};
 #[test]
 fn splits_async_into_resume_sites(){
  let ast=parse("async fn work(id:i64)->i64 { let n:i64 = await fetch(id); let x:i64=n; await flush(x); return x; }").unwrap();
  let Item::Function(f)=&ast.items[0] else{panic!();};
  let plan=lower(f).unwrap();
  assert_eq!(plan.states.len(),3);
  assert_eq!(plan.states[0].wait.as_ref().unwrap().callee,"fetch");
  assert_eq!(plan.states[1].wait.as_ref().unwrap().callee,"flush");
  verify(&plan).unwrap();
 }
 #[test]
 fn refuses_nested_suspension(){
  let ast=parse("async fn run()->i64 { if true { await fetch(); } return 0; }").unwrap();
  let Item::Function(f)=&ast.items[0] else{panic!();};
  assert!(lower(f).is_err());
 }
}
