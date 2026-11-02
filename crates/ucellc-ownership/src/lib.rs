//! Conservative v0.1 ownership checks for source AST.
//! A fully sound borrow checker requires typed MIR region/liveness analysis;
//! this pass MUST NOT be advertised as a Rust-equivalent ownership proof.
use std::collections::HashMap;
use ucellc_parser::{Actor,Expr,Function,Item,Parameter,Program,Statement,Type};
#[derive(Debug,Clone,PartialEq,Eq)]
pub struct Diagnostic{pub code:&'static str,pub message:String}
#[derive(Debug,Copy,Clone,PartialEq,Eq)]
enum Kind{Copy,Owned,Borrow}
#[derive(Clone)]
struct Binding{kind:Kind,moved:bool}
struct Scanner{bindings:HashMap<String,Binding>,errors:Vec<Diagnostic>}
impl Scanner{
 fn new()->Self{Self{bindings:HashMap::new(),errors:Vec::new()}}
 fn diagnose(&mut self,code:&'static str,message:impl Into<String>){
  self.errors.push(Diagnostic{code,message:message.into()});
 }
 fn ty(ty:&Type)->Kind{
  match ty.name.as_str(){
   "bool"|"i8"|"i16"|"i32"|"i64"|"u8"|"u16"|"u32"|"u64"|
   "f32"|"f64"=>Kind::Copy,
   name if name.starts_with('&')=>Kind::Borrow,
   _=>Kind::Owned,
  }
 }
 fn parameters(&mut self,params:&[Parameter]){
  for parameter in params{
   self.bindings.insert(parameter.name.clone(),
    Binding{kind:Self::ty(&parameter.ty),moved:false});
  }
 }
 /// Detect a temporary or pre-existing borrow passed into a suspended
 /// await call. Earlier checks only noticed already-bound &locals and
 /// missed newly created await send(&local) arguments.
 fn contains_borrow(&self,expr:&Expr)->bool{
  match expr{
   Expr::Variable(name)=>self.bindings.get(name)
    .is_some_and(|binding|binding.kind==Kind::Borrow&&!binding.moved),
   Expr::Unary{operator,operand}=>operator=="&"||self.contains_borrow(operand),
   Expr::Group(inner)|Expr::Field{base:inner,..}=>self.contains_borrow(inner),
   Expr::Binary{left,right,..}=>self.contains_borrow(left)||self.contains_borrow(right),
   Expr::Call{callee,arguments}=>self.contains_borrow(callee)||
    arguments.iter().any(|arg|self.contains_borrow(arg)),
   Expr::Integer(_)|Expr::Boolean(_)|Expr::String(_)=>false,
  }
 }
 /// Actor state is a versioned transactional resource, not an ordinary
 /// serializable parameter to an arbitrary external async operation.
 fn contains_actor_state(expr:&Expr)->bool{
  match expr{
   Expr::Variable(name)=>name=="state",
   Expr::Unary{operand,..}|Expr::Group(operand)|
   Expr::Field{base:operand,..}=>Self::contains_actor_state(operand),
   Expr::Binary{left,right,..}=>Self::contains_actor_state(left)||
    Self::contains_actor_state(right),
   Expr::Call{callee,arguments}=>Self::contains_actor_state(callee)||
    arguments.iter().any(Self::contains_actor_state),
   Expr::Integer(_)|Expr::Boolean(_)|Expr::String(_)=>false,
  }
 }
 fn expr(&mut self,expression:&Expr,consume:bool)->Kind{
  match expression{
   Expr::Integer(_)|Expr::Boolean(_)=>Kind::Copy,
   Expr::String(_)=>Kind::Owned,
   Expr::Variable(name)=>{
    let Some(binding)=self.bindings.get_mut(name) else{
     // Names resolved by the HIR checker (including builtins).
     return Kind::Owned;
    };
    if binding.moved{
     self.diagnose("UseAfterMove",format!("use of moved value: {name}"));
     return Kind::Owned;
    }
    let kind=binding.kind;
    if consume&&kind==Kind::Owned{binding.moved=true;}
    kind
   }
   Expr::Field{base,..}=>{
    // Field-level move/borrow analysis remains a typed MIR task.
    self.expr(base,false);Kind::Owned
   }
   Expr::Group(inner)=>self.expr(inner,consume),
   Expr::Unary{operator,operand}=>{
    match operator.as_str(){
     "&"=>{self.expr(operand,false);Kind::Borrow}
     "await"=>{
      if self.bindings.values().any(|value|value.kind==Kind::Borrow&&!value.moved){
       self.diagnose("BorrowAcrossSuspend",
        "borrowed references cannot survive an await suspension");
      }
      if self.contains_borrow(operand){
       self.diagnose("BorrowIntoAwait",
        "await effect arguments cannot retain temporary or captured references");
      }
      if Self::contains_actor_state(operand){
       self.diagnose("ActorStateAcrossSuspend",
        "Actor state must be read into canonical owned values before await");
      }
      self.expr(operand,true);Kind::Owned
     }
     _=>{self.expr(operand,false);Kind::Copy}
    }
   }
   Expr::Call{callee,arguments}=>{
    let unsafe_send=matches!(callee.as_ref(),
     Expr::Variable(name) if name=="send"||name=="spawn");
    if !matches!(callee.as_ref(),Expr::Variable(_)){self.expr(callee,false);}
    for argument in arguments{
     let kind=self.expr(argument,true);
     if unsafe_send&&kind==Kind::Borrow{
      self.diagnose("NotSend","borrowed references cannot cross an Actor boundary");
     }
    }
    Kind::Owned
   }
   Expr::Binary{operator,left,right}=>{
    if matches!(operator.as_str(),"="|"+="|"-="|"*="|"/="){
     let rhs=self.expr(right,true);
     if let Expr::Variable(name)=left.as_ref(){
      if let Some(existing)=self.bindings.get_mut(name){
       if operator!="="&&existing.moved{
        self.diagnose("UseAfterMove",format!("compound assignment to moved value {name}"));
       }else{
        existing.kind=rhs;existing.moved=false;
       }
      }
     }else{self.expr(left,false);}
     return rhs;
    }
    self.expr(left,false);self.expr(right,false);
    if matches!(operator.as_str(),"=="|"!="|"<"|">"|"<="|">="|"&&"|"||"){
     Kind::Copy
    }else{Kind::Owned}
   }
  }
 }
 fn merge(&mut self,other:HashMap<String,Binding>){
  for (name,binding) in &mut self.bindings{
   if let Some(after)=other.get(name){
    binding.moved|=after.moved;
    if after.kind==Kind::Borrow{binding.kind=Kind::Borrow;}
   }
  }
 }
 fn block(&mut self,body:&[Statement]){
  let original=self.bindings.clone();
  for statement in body{self.statement(statement);}
  let after=self.bindings.clone();
  self.bindings=original;
  self.merge(after);
 }
 fn statement(&mut self,statement:&Statement){
  match statement{
   Statement::Let{name,ty,value}=>{
    let inferred=self.expr(value,true);
    let declared=ty.as_ref().map(Self::ty).unwrap_or(inferred);
    let kind=if inferred==Kind::Borrow{Kind::Borrow}else{declared};
    if self.bindings.contains_key(name){
     self.diagnose("DuplicateBinding",format!("shadowing requires an explicit scope: {name}"));
    }
    self.bindings.insert(name.clone(),Binding{kind,moved:false});
   }
   Statement::Return(value)=>{
    if let Some(value)=value{
     let kind=self.expr(value,true);
     if kind==Kind::Borrow{
      self.diagnose("EscapingBorrow","cannot return an Actor-local borrowed reference");
     }
    }
   }
   Statement::Expr(expression)=>{self.expr(expression,false);}
   Statement::Block(body)=>self.block(body),
   Statement::If{condition,then_body,else_body}=>{
    self.expr(condition,false);
    let original=self.bindings.clone();
    self.block(then_body);
    let then_result=self.bindings.clone();
    self.bindings=original.clone();
    self.block(else_body);
    let else_result=self.bindings.clone();
    self.bindings=original;
    self.merge(then_result);self.merge(else_result);
   }
   Statement::While{condition,body}=>{
    self.expr(condition,false);
    self.block(body);
   }
   Statement::Break|Statement::Continue=>{},
   Statement::Match{scrutinee,arms}=>{
    self.expr(scrutinee,false);
    let original=self.bindings.clone();
    let mut branches=Vec::with_capacity(arms.len());
    for arm in arms{
     self.bindings=original.clone();
     self.block(&arm.body);
     branches.push(self.bindings.clone());
    }
    self.bindings=original;
    // Conservative union of all possible arm moves. A value moved
    // in ONE reachable arm is considered moved after the match.
    for branch in branches{self.merge(branch);}
   }
  }
 }
}
fn scan_fn(f:&Function)->Vec<Diagnostic>{
 let mut scanner=Scanner::new();
 scanner.parameters(&f.params);
 for stmt in &f.body{scanner.statement(stmt);}
 scanner.errors
}
fn scan_actor(actor:&Actor)->Vec<Diagnostic>{
 let mut result=Vec::new();
 for handler in &actor.handlers{result.extend(scan_fn(handler));}
 for upgrade in &actor.upgrades{
  let mut scanner=Scanner::new();
  scanner.bindings.insert(upgrade.old_parameter.clone(),Binding{kind:Kind::Owned,moved:false});
  for statement in &upgrade.body{scanner.statement(statement);}
  result.extend(scanner.errors);
 }
 result
}
pub fn check(program:&Program)->Vec<Diagnostic>{
 let mut result=Vec::new();
 for item in &program.items{
  match item{
   Item::Function(function)=>result.extend(scan_fn(function)),
   Item::Actor(actor)=>result.extend(scan_actor(actor)),
  }
 }
 result
}
#[cfg(test)]
mod tests{
 use super::*;
 use ucellc_parser::parse;
 #[test]
 fn match_branches_propagate_ownership_moves(){
  let ast=parse("fn main(flag:bool) { let value:String = \"hello\"; match flag { true => { print(value); }, false => { let taken = value; } } print(value); }").unwrap();
  assert!(check(&ast).iter().any(|d|d.code=="UseAfterMove"));
 }
 #[test]
 fn use_after_move(){
  let ast=parse("fn main() { let a:String = \"abc\"; let b = a; print(a); }").unwrap();
  assert!(check(&ast).iter().any(|error|error.code=="UseAfterMove"));
 }
 #[test]
 fn rejects_temporaries_and_actor_state_captured_during_await(){
  let borrowed=parse("async fn main() { let a:String=\"abc\"; await write(&a); }").unwrap();
  assert!(check(&borrowed).iter().any(|e|e.code=="BorrowIntoAwait"));
  let state=parse("async fn main() { await update(state.count); }").unwrap();
  assert!(check(&state).iter().any(|e|e.code=="ActorStateAcrossSuspend"));
 }
 #[test]
 fn borrow_across_await(){
  let ast=parse("async fn main() { let a:String = \"abc\"; let r = &a; await other(); }").unwrap();
  assert!(check(&ast).iter().any(|error|error.code=="BorrowAcrossSuspend"));
 }
}
