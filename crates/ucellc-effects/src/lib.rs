//! Conservative compile-time effect analysis for the M0 language subset.
//! Failing closed is deliberate: purity and suspension are safety contracts.
use ucellc_parser::{Actor,Expr,Function,Item,Program,Statement};
#[derive(Debug,Clone,PartialEq,Eq)]
pub struct Diagnostic{pub code:&'static str,pub message:String}
fn diag(code:&'static str,message:impl Into<String>)->Diagnostic{
 Diagnostic{code,message:message.into()}
}
#[derive(Copy,Clone)]
enum Context{Sync,Async,Upgrade}
impl Context{
 fn allows_await(self)->bool{matches!(self,Context::Async)}
 fn is_upgrade(self)->bool{matches!(self,Context::Upgrade)}
}
fn inspect_expr(expr:&Expr,context:Context,diags:&mut Vec<Diagnostic>){
 match expr{
  Expr::Unary{operator,operand}=>{
   if operator=="await"&&!context.allows_await(){
    diags.push(diag("AwaitOutsideAsync","await requires an async function or handler"));
   }
   if context.is_upgrade()&&operator=="await"{
    diags.push(diag("UpgradeHasExternalEffect","upgrade migration may not await"));
   }
   inspect_expr(operand,context,diags);
  }
  Expr::Binary{operator,left,right}=>{
   if context.is_upgrade()&&matches!(operator.as_str(),"="|"+="|"-="|"*="|"/="){
    diags.push(diag("UpgradeHasExternalEffect",
     "migration expressions cannot mutate borrowed state"));
   }
   inspect_expr(left,context,diags);
   inspect_expr(right,context,diags);
  }
  Expr::Call{callee,arguments}=>{
   // Until effect signatures/call graph are frozen, all calls in the
   // canonical migration language are conservatively rejected.
   if context.is_upgrade(){
    diags.push(diag("UpgradeHasExternalEffect",
     "migration calls are denied until pure-effect signatures are verified"));
   }
   inspect_expr(callee,context,diags);
   for argument in arguments{inspect_expr(argument,context,diags);}
  }
  Expr::Field{base,..}|Expr::Group(base)=>inspect_expr(base,context,diags),
  Expr::Integer(_)|Expr::UnsignedInteger(_)|Expr::Boolean(_)|Expr::String(_)|Expr::Variable(_)=>{}
 }
}
fn inspect_stmt(stmt:&Statement,context:Context,diags:&mut Vec<Diagnostic>){
 match stmt{
  Statement::Let{value,..}|Statement::Expr(value)=>inspect_expr(value,context,diags),
  Statement::Return(Some(value))=>inspect_expr(value,context,diags),
  Statement::Return(None)=>{},
  Statement::Block(body)=>inspect_body(body,context,diags),
  Statement::If{condition,then_body,else_body}=>{
   inspect_expr(condition,context,diags);
   inspect_body(then_body,context,diags);
   inspect_body(else_body,context,diags);
  }
  Statement::While{condition,body}=>{
   if context.is_upgrade(){
    diags.push(diag("UpgradeUnboundedWork","unbounded while loop is prohibited inside upgrade"));
   }
   inspect_expr(condition,context,diags);inspect_body(body,context,diags);
  }
  Statement::Break|Statement::Continue=>{},
  Statement::Match{scrutinee,arms}=>{
   inspect_expr(scrutinee,context,diags);
   // Every arm is traversed: an unreachable/effectful arm cannot
   // smuggle an external call into an upgrade migration.
   for arm in arms{inspect_body(&arm.body,context,diags);}
  }
 }
}
fn inspect_body(body:&[Statement],context:Context,diags:&mut Vec<Diagnostic>){
 for stmt in body{inspect_stmt(stmt,context,diags);}
}
fn inspect_fn(function:&Function,diags:&mut Vec<Diagnostic>){
 let context=if function.is_async{Context::Async}else{Context::Sync};
 inspect_body(&function.body,context,diags);
}
fn inspect_actor(actor:&Actor,diags:&mut Vec<Diagnostic>){
 for handler in &actor.handlers{inspect_fn(handler,diags);}
 for upgrade in &actor.upgrades{inspect_body(&upgrade.body,Context::Upgrade,diags);}
}
pub fn check(program:&Program)->Vec<Diagnostic>{
 let mut diagnostics=Vec::new();
 for item in &program.items{
  match item{
   Item::Function(function)=>inspect_fn(function,&mut diagnostics),
   Item::Actor(actor)=>inspect_actor(actor,&mut diagnostics),
  }
 }
 diagnostics
}
#[cfg(test)]
mod tests{
 use super::*;
 use ucellc_parser::parse;
 #[test]
 fn match_arms_cannot_hide_effects_inside_upgrade(){
  let ast=ucellc_parser::parse(
   "actor X { upgrade from 1 to 2 (old: State) { match true { true => { print(old); }, false => { return old; } } } }"
  ).unwrap();
  assert!(check(&ast).iter().any(|d|d.code=="UpgradeHasExternalEffect"));
 }
 #[test]
 fn await_inside_match_requires_async_handler(){
  let ast=ucellc_parser::parse(
   "fn sync(flag:bool) { match flag { true => { await fetch(); }, false => { return; } } }"
  ).unwrap();
  assert!(check(&ast).iter().any(|d|d.code=="AwaitOutsideAsync"));
 }
 #[test]
 fn rejects_effectful_upgrade(){
  let source="actor X { upgrade from 1 to 2 (old: State) { print(old); } }";
  let ast=parse(source).unwrap();
  assert!(check(&ast).iter().any(|e|e.code=="UpgradeHasExternalEffect"));
 }
 #[test]
 fn rejects_await_in_sync(){
  let ast=parse("fn main() -> i64 { return await foo(); }").unwrap();
  assert!(check(&ast).iter().any(|e|e.code=="AwaitOutsideAsync"));
 }
}
