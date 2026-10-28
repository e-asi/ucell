//! Source-level stackless continuation executor for the early async subset.
//! It demonstrates real suspension/resume without blocking an Actor worker.
//! No native guest coroutine ABI or live Actor scheduler dispatch is wired yet.
use std::collections::HashMap;
use std::sync::{Arc,Mutex,MutexGuard};
use ucell_coro::{Budget,Continuation,Event,Step};
use ucell_schema::{decode,encode,Value};
use ucellc_continuation::{verify,ContinuationPlan,FrameType};
use ucellc_parser::{Expr,Statement};

#[derive(Clone,Debug,PartialEq,Eq)]
pub struct AwaitRequest{
 pub request_id:u64,
 pub callee:String,
 pub arguments:Vec<Value>,
}
#[derive(Clone)]
pub struct RequestOutbox(Arc<Mutex<Option<AwaitRequest>>>);
impl RequestOutbox{
 pub fn take(&self)->Option<AwaitRequest>{
  self.0.lock().unwrap_or_else(|p|p.into_inner()).take()
 }
}
fn lock<T>(mutex:&Mutex<T>)->MutexGuard<'_,T>{
 mutex.lock().unwrap_or_else(|p|p.into_inner())
}
fn type_matches(value:&Value,ty:FrameType)->bool{
 matches!((value,ty),
  (Value::I64(_),FrameType::I64)|
  (Value::U64(_),FrameType::U64)|
  (Value::Bool(_),FrameType::Bool)|
  (Value::Text(_),FrameType::String))
}
fn numeric(op:&str,left:&Value,right:&Value)->Result<Value,String>{
 match (left,right){
  (Value::I64(a),Value::I64(b))=>{
   let result=match op{
    "+"=>a.checked_add(*b),"-"=>a.checked_sub(*b),
    "*"=>a.checked_mul(*b),"/"=>a.checked_div(*b),
    "%"=>a.checked_rem(*b),_=>None,
   }.ok_or_else(||format!("invalid/overflowing i64 operation {op}"))?;
   Ok(Value::I64(result))
  }
  (Value::U64(a),Value::U64(b))=>{
   let result=match op{
    "+"=>a.checked_add(*b),"-"=>a.checked_sub(*b),
    "*"=>a.checked_mul(*b),"/"=>a.checked_div(*b),
    "%"=>a.checked_rem(*b),_=>None,
   }.ok_or_else(||format!("invalid/overflowing u64 operation {op}"))?;
   Ok(Value::U64(result))
  }
  _=>Err("arithmetic needs matching i64 or u64 operands".into()),
 }
}
/// A single continuation instance. Every local is an owned canonical Value;
/// no pointer into an Actor state object survives suspension.
pub struct PlanMachine{
 plan:Arc<ContinuationPlan>,
 locals:HashMap<String,Value>,
 state:usize,offset:usize,
 pending:Option<(u64,Option<u32>)>,
 instance:u32,
 outbox:RequestOutbox,
}
impl PlanMachine{
 pub fn new(
  plan:Arc<ContinuationPlan>,instance:u32,parameters:Vec<Value>
 )->Result<(Self,RequestOutbox),String>{
  verify(&plan).map_err(|e|e.0)?;
  if instance==0{return Err("instance must be nonzero".into());}
  if parameters.len()!=plan.parameter_count{return Err("invalid argument count".into());}
  // The early interpreter has no branch/loop frame for nested statements.
  // Reject them up front instead of silently dropping or replaying effects.
  for state in &plan.states{
   for statement in &state.statements{
    if matches!(statement,Statement::Block(_)|Statement::If{..}|Statement::While{..}){
     return Err("nested async control flow needs CFG continuation lowering".into());
    }
   }
  }
  let mut locals=HashMap::new();
  for (slot,value) in plan.slots.iter().take(plan.parameter_count).zip(parameters){
   if !type_matches(&value,slot.ty){
    return Err(format!("wrong parameter type for {}",slot.name));
   }
   locals.insert(slot.name.clone(),value);
  }
  let outbox=RequestOutbox(Arc::new(Mutex::new(None)));
  Ok((Self{plan,locals,state:0,offset:0,pending:None,instance,
   outbox:outbox.clone()},outbox))
 }
 fn eval(&mut self,expr:&Expr)->Result<Value,String>{
  match expr{
   Expr::Integer(n)=>Ok(Value::I64(*n)),
   Expr::Boolean(v)=>Ok(Value::Bool(*v)),
   Expr::String(v)=>Ok(Value::Text(v.clone())),
   Expr::Variable(name)=>self.locals.get(name).cloned().ok_or_else(||
    format!("unknown local {name}")),
   Expr::Group(inner)=>self.eval(inner),
   Expr::Unary{operator,operand}=>{
    let value=self.eval(operand)?;
    match (operator.as_str(),value){
     ("-",Value::I64(n))=>n.checked_neg().map(Value::I64)
      .ok_or_else(||"integer negation overflow".into()),
     ("!",Value::Bool(n))=>Ok(Value::Bool(!n)),
     _=>Err("unsupported unary operation in async scalar VM".into()),
    }
   }
   Expr::Binary{operator,left,right}=>{
    if matches!(operator.as_str(),"="|"+="|"-="|"*="|"/="){
     let Expr::Variable(name)=left.as_ref() else{
      return Err("assignment target must be a local".into());
     };
     let rhs=self.eval(right)?;
     let result=if operator=="="{rhs}else{
      let lhs=self.locals.get(name).ok_or_else(||format!("unknown local {name}"))?;
      numeric(&operator[..1],lhs,&rhs)?
     };
     if !self.locals.contains_key(name){return Err("assignment to unbound local".into());}
     self.locals.insert(name.clone(),result.clone());
     return Ok(result);
    }
    let lhs=self.eval(left)?;
    if operator=="&&"{
     let Value::Bool(value)=lhs else{return Err("&& needs bool".into());};
     if !value{return Ok(Value::Bool(false));}
     let Value::Bool(rhs)=self.eval(right)? else{return Err("&& needs bool".into());};
     return Ok(Value::Bool(rhs));
    }
    if operator=="||"{
     let Value::Bool(value)=lhs else{return Err("|| needs bool".into());};
     if value{return Ok(Value::Bool(true));}
     let Value::Bool(rhs)=self.eval(right)? else{return Err("|| needs bool".into());};
     return Ok(Value::Bool(rhs));
    }
    let rhs=self.eval(right)?;
    match operator.as_str(){
     "+"|"-"|"*"|"/"|"%"=>numeric(operator,&lhs,&rhs),
     "=="=>Ok(Value::Bool(lhs==rhs)),
     "!="=>Ok(Value::Bool(lhs!=rhs)),
     "<"|"<="|">"|">="=>{
      let compare=match (&lhs,&rhs){
       (Value::I64(a),Value::I64(b))=>a.cmp(b),
       (Value::U64(a),Value::U64(b))=>a.cmp(b),
       _=>return Err("ordering requires matching integer types".into()),
      };
      let good=match operator.as_str(){
       "<"=>compare.is_lt(),"<="=>compare.is_le(),
       ">"=>compare.is_gt(),_=>compare.is_ge(),
      };
      Ok(Value::Bool(good))
     }
     _=>Err("unsupported binary operator in async VM".into()),
    }
   }
   Expr::Call{..}|Expr::Field{..}=>Err("call/field outside await is not supported".into()),
  }
 }
 fn statement(&mut self,stmt:&Statement)->Result<Option<Value>,String>{
  match stmt{
   Statement::Let{name,ty:_,value}=>{
    let value=self.eval(value)?;
    let expected=self.plan.slots.iter().find(|slot|slot.name==*name)
     .ok_or_else(||format!("unknown frame slot {name}"))?;
    if !type_matches(&value,expected.ty){
     return Err(format!("frame slot {name} initialized with wrong type"));
    }
    self.locals.insert(name.clone(),value);Ok(None)
   }
   Statement::Expr(expr)=>{self.eval(expr)?;Ok(None)}
   Statement::Return(value)=>{
    let value=match value{Some(expr)=>self.eval(expr)?,None=>Value::Null};
    if let Some(expected)=self.plan.result{
     if !type_matches(&value,expected){return Err("invalid async return type".into());}
    }else if value!=Value::Null{return Err("unit async return must be Null".into());}
    Ok(Some(value))
   }
   _=>Err("nested async statement not supported".into()),
  }
 }
 fn advance(&mut self,budget:&mut Budget)->Step{
  loop{
   if self.state>=self.plan.states.len(){
    return Step::Failed("continuation state out of range".into());
   }
   let count=self.plan.states[self.state].statements.len();
   while self.offset<count{
    if !budget.poll(){return Step::Yield;}
    let statement=self.plan.states[self.state].statements[self.offset].clone();
    match self.statement(&statement){
     Ok(Some(result))=>return match encode(&result){
      Ok(bytes)=>Step::Complete(bytes),Err(err)=>Step::Failed(format!("{err:?}")),
     },
     Ok(None)=>self.offset+=1,
     Err(err)=>return Step::Failed(err),
    }
   }
   if !budget.poll(){return Step::Yield;}
   let site=self.plan.states[self.state].wait.clone();
   let Some(site)=site else{
    if self.plan.result.is_some(){
     return Step::Failed("missing explicit async return".into());
    }
    return match encode(&Value::Null){
     Ok(bytes)=>Step::Complete(bytes),Err(err)=>Step::Failed(format!("{err:?}")),
    };
   };
   let mut arguments=Vec::new();
   for arg in &site.arguments{
    match self.eval(arg){
     Ok(value)=>arguments.push(value),
     Err(err)=>return Step::Failed(err),
    }
   }
   let request_id=((self.instance as u64)<<32)|(site.ordinal as u64);
   let request=AwaitRequest{request_id,callee:site.callee,arguments};
   // One outstanding effect per continuation. The Host MUST drain this
   // outbox after resume() returns and schedule any result asynchronously.
   *lock(&self.outbox.0)=Some(request);
   self.pending=Some((request_id,site.result_slot));
   return Step::Waiting{request_id};
  }
 }
}
impl Continuation for PlanMachine{
 fn resume(&mut self,event:Event,budget:&mut Budget)->Step{
  match event{
   Event::Reply{request_id,body}=>{
    let Some((expected,slot))=self.pending.take() else{
     return Step::Failed("reply without awaited request".into());
    };
    if request_id!=expected{
     return Step::Failed("correlation mismatch".into());
    }
    let result=match decode(&body){
     Ok(value)=>value,Err(e)=>return Step::Failed(format!("invalid reply: {e:?}")),
    };
    if let Some(id)=slot{
     let Some(field)=self.plan.slots.iter().find(|field|field.id==id) else{
      return Step::Failed("invalid resumed frame slot".into());
     };
     if !type_matches(&result,field.ty){
      return Step::Failed("await result type mismatch".into());
     }
     self.locals.insert(field.name.clone(),result);
    }
    self.state+=1;self.offset=0;
   }
   Event::Timeout{..}=>return Step::Failed("await timeout".into()),
   Event::Cancel=>{self.on_cancel();return Step::Failed("cancelled".into());}
   Event::Start|Event::Continue=>{
    if self.pending.is_some(){return Step::Failed("await still pending".into());}
   }
  }
  self.advance(budget)
 }
 fn on_cancel(&mut self){
  self.pending=None;
  *lock(&self.outbox.0)=None;
 }
}
#[cfg(test)]
mod tests{
 use super::*;
 use ucellc_parser::{parse,Item};
 use ucellc_continuation::lower;
 use ucell_code_lifetime::CodeImage;
 use ucell_coro::Frame;
 #[test]
 fn nonblocking_await_reply_resume(){
  let ast=parse("async fn work(id:i64)->i64 { let answer:i64=await fetch(id); return answer; }").unwrap();
  let Item::Function(function)=&ast.items[0] else{panic!();};
  let plan=Arc::new(lower(function).unwrap());
  let (machine,outbox)=PlanMachine::new(plan,7,vec![Value::I64(5)]).unwrap();
  let frame=Frame::new(Arc::new(CodeImage::new(1,[1;32],1,())),machine);
  let request_id=((7u64)<<32)|1;
  assert_eq!(frame.resume(Event::Start,5).unwrap(),Step::Waiting{request_id});
  let effect=outbox.take().unwrap();
  assert_eq!(effect.callee,"fetch");
  assert_eq!(effect.arguments,vec![Value::I64(5)]);
  let body=encode(&Value::I64(42)).unwrap();
  assert_eq!(frame.resume(Event::Reply{request_id,body:body.clone()},5).unwrap(),
   Step::Complete(body));
 }
}
