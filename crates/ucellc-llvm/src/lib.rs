//! Small textual LLVM IR lowering for the checked i64 function subset.
//! Actor handlers, async, ownership, structs and suspension are intentionally
//! rejected until their ABIs are frozen. No silent miscompilation fallback.
use std::collections::{HashMap,HashSet};
use ucellc_parser::{Expr,Function,Item,Program,Statement};

#[derive(Debug,Clone,PartialEq,Eq)]
pub struct CodegenError(pub String);
type Result<T>=std::result::Result<T,CodegenError>;
fn fail<T>(msg:impl Into<String>)->Result<T>{Err(CodegenError(msg.into()))}
fn symbol(name:&str)->Result<String>{
 if name.is_empty()||!name.bytes().all(|c|c.is_ascii_alphanumeric()||c==b'_')||
 name.as_bytes()[0].is_ascii_digit(){return fail(format!("LLVM backend cannot emit identifier {name}"));}
 Ok(format!("ucell_{name}"))
}

struct Emitter<'a>{
 next:usize,
 lines:Vec<String>,
 locals:HashMap<String,String>,
 signatures:&'a HashMap<String,usize>,
 finished:bool,
}
impl<'a> Emitter<'a>{
 fn new(signatures:&'a HashMap<String,usize>)->Self{
  Self{next:0,lines:Vec::new(),locals:HashMap::new(),signatures,finished:false}
 }
 fn temporary(&mut self)->String{
  let name=format!("%t{}",self.next);self.next+=1;name
 }
 fn line(&mut self,line:impl Into<String>){self.lines.push(format!("  {}",line.into()));}
 fn trap_if(&mut self,condition:&str){
  let id=self.next;self.next+=1;
  self.line(format!("br i1 {condition}, label %trap{id}, label %ok{id}"));
  self.lines.push(format!("trap{id}:"));
  self.line("call void @llvm.trap()");
  self.line("unreachable");
  self.lines.push(format!("ok{id}:"));
 }
 fn checked_binary(&mut self,opcode:&str,lhs:&str,rhs:&str)->String{
  let intrinsic=match opcode{"+"=>"sadd","-"=>"ssub","*"=>"smul",_=>unreachable!()};
  let pair=self.temporary();
  self.line(format!("{pair} = call {{i64, i1}} @llvm.{intrinsic}.with.overflow.i64(i64 {lhs}, i64 {rhs})"));
  let value=self.temporary();self.line(format!("{value} = extractvalue {{i64, i1}} {pair}, 0"));
  let overflow=self.temporary();self.line(format!("{overflow} = extractvalue {{i64, i1}} {pair}, 1"));
  self.trap_if(&overflow);
  value
 }
 fn expr(&mut self,expr:&Expr)->Result<String>{
  match expr{
   Expr::Integer(v)=>Ok(v.to_string()),
   Expr::Group(e)=>self.expr(e),
   Expr::Variable(name)=>self.locals.get(name).cloned().ok_or_else(||CodegenError(format!("unbound local {name}"))),
   Expr::Unary{operator,operand}=>{
    if operator!="-" {return fail("LLVM i64 subset only supports unary minus");}
    let rhs=self.expr(operand)?;
    Ok(self.checked_binary("-","0",&rhs))
   }
   Expr::Call{callee,arguments}=>{
    let Expr::Variable(name)=callee.as_ref() else{return fail("indirect calls unsupported");};
    let arity=self.signatures.get(name).copied().ok_or_else(||CodegenError(format!("unknown function {name}")))?;
    if arity!=arguments.len(){return fail(format!("wrong argument count for {name}"));}
    let mut args=Vec::new();
    for value in arguments{args.push(format!("i64 {}",self.expr(value)?));}
    let dest=self.temporary();
    self.line(format!("{dest} = call i64 @{}({})",symbol(name)?,args.join(", ")));
    Ok(dest)
   }
   Expr::Binary{operator,left,right}=>{
    if operator=="="{
     let Expr::Variable(name)=left.as_ref() else{return fail("only local assignments supported");};
     if !self.locals.contains_key(name){return fail(format!("unknown local {name}"));}
     let value=self.expr(right)?;
     self.locals.insert(name.clone(),value.clone());
     return Ok(value);
    }
    if matches!(operator.as_str(),"+="|"-="|"*="|"/="){
     let Expr::Variable(name)=left.as_ref() else{return fail("compound assignment needs a local");};
     let old=self.locals.get(name).cloned().ok_or_else(||CodegenError(format!("unknown local {name}")))?;
     let rhs=self.expr(right)?;
     let op=&operator[0..1];
     let value=self.op(op,&old,&rhs)?;
     self.locals.insert(name.clone(),value.clone());
     return Ok(value);
    }
    let lhs=self.expr(left)?;
    let rhs=self.expr(right)?;
    self.op(operator,&lhs,&rhs)
   }
   _=>fail("expression unsupported by initial LLVM backend"),
  }
 }
 fn op(&mut self,op:&str,lhs:&str,rhs:&str)->Result<String>{
  match op{
   "+"|"-"|"*"=>Ok(self.checked_binary(op,lhs,rhs)),
   "/"|"%"=>{
    let divzero=self.temporary();
    self.line(format!("{divzero} = icmp eq i64 {rhs}, 0"));
    let minval=self.temporary();
    self.line(format!("{minval} = icmp eq i64 {lhs}, -9223372036854775808"));
    let minusone=self.temporary();
    self.line(format!("{minusone} = icmp eq i64 {rhs}, -1"));
    let overflow=self.temporary();
    self.line(format!("{overflow} = and i1 {minval}, {minusone}"));
    let invalid=self.temporary();
    self.line(format!("{invalid} = or i1 {divzero}, {overflow}"));
    self.trap_if(&invalid);
    let value=self.temporary();
    let opcode=if op=="/"{"sdiv"}else{"srem"};
    self.line(format!("{value} = {opcode} i64 {lhs}, {rhs}"));
    Ok(value)
   }
   _=>fail(format!("operator {op} unsupported by initial LLVM backend")),
  }
 }
 fn stmt(&mut self,stmt:&Statement,last:bool)->Result<()>{
  match stmt{
   Statement::Let{name,ty,value}=>{
    if ty.as_ref().is_some_and(|t|t.name!="i64"||!t.arguments.is_empty()){
     return fail("LLVM backend supports only i64 locals");
    }
    let value=self.expr(value)?;
    if self.locals.insert(name.clone(),value).is_some(){return fail(format!("duplicate local {name}"));}
   }
   Statement::Return(value)=>{
    let Some(value)=value else{return fail("i64 function requires returned value");};
    let value=self.expr(value)?;self.line(format!("ret i64 {value}"));self.finished=true;
   }
   Statement::Expr(expr)=>{
    let value=self.expr(expr)?;
    if last{self.line(format!("ret i64 {value}"));self.finished=true;}
   }
   _=>return fail("control flow/blocks not lowered in initial LLVM subset"),
  }
  Ok(())
 }
 fn function(&mut self,f:&Function)->Result<String>{
  if f.is_async{return fail("async lowering requires continuation ABI");}
  if f.output.as_ref().is_none_or(|t|t.name!="i64"||!t.arguments.is_empty()){
   return fail("initial LLVM backend requires explicit i64 return type");
  }
  for param in &f.params{
   if param.ty.name!="i64"||!param.ty.arguments.is_empty(){
    return fail("initial LLVM backend only supports i64 parameters");
   }
  }
  let sym=symbol(&f.name)?;
  let params=f.params.iter().enumerate()
   .map(|(i,_)|format!("i64 %arg{i}")).collect::<Vec<_>>().join(", ");
  self.lines.push(format!("define i64 @{sym}({params}) {{"));
  self.lines.push("entry:".into());
  for (i,param) in f.params.iter().enumerate(){
   self.locals.insert(param.name.clone(),format!("%arg{i}"));
  }
  for (i,s) in f.body.iter().enumerate(){
   if self.finished{return fail("unreachable code after return");}
   self.stmt(s,i+1==f.body.len())?;
  }
  if !self.finished{return fail(format!("fn {} has no i64 return",f.name));}
  self.lines.push("}".into());
  Ok(self.lines.join("\n"))
 }
}

/// Lower a static scalar subset to textual LLVM IR. This is a real native
/// backend input for clang, not a complete implementation of .cer.
pub fn emit_ir(program:&Program)->Result<String>{
 let mut signatures=HashMap::new();let mut functions=Vec::new();
 let mut names=HashSet::new();
 for item in &program.items{
  match item{
   Item::Function(f)=>{
    if !names.insert(f.name.clone()){return fail("duplicate function");}
    signatures.insert(f.name.clone(),f.params.len());functions.push(f);
   }
   Item::Actor(_)=>return fail("Actor codegen is pending stackless/guest ABI lowering"),
  }
 }
 let main=functions.iter().find(|f|f.name=="main")
  .ok_or_else(||CodegenError("no main function".into()))?;
 if !main.params.is_empty(){return fail("main must have no parameters");}
 let mut lines=vec![
  "; ucell v0.1 early LLVM scalar-only prototype".into(),
  "declare void @llvm.trap()".into(),
  "declare {i64,i1} @llvm.sadd.with.overflow.i64(i64,i64)".into(),
  "declare {i64,i1} @llvm.ssub.with.overflow.i64(i64,i64)".into(),
  "declare {i64,i1} @llvm.smul.with.overflow.i64(i64,i64)".into(),
 ];
 for f in functions{lines.push(Emitter::new(&signatures).function(f)?);}
 lines.push("define i32 @main() {".into());
 lines.push("entry:".into());
 lines.push("  %exit = call i64 @ucell_main()".into());
 lines.push("  %status = trunc i64 %exit to i32".into());
 lines.push("  ret i32 %status".into());
 lines.push("}".into());
 Ok(lines.join("\n")+"\n")
}
#[cfg(test)]
mod tests{
 use super::*;
 use ucellc_parser::parse;
 #[test]
 fn native_llvm_contains_checked_math(){
  let p=parse("fn sum(a:i64,b:i64)->i64 { return a+b; } fn main()->i64 { return sum(20,22); }").unwrap();
  let ir=emit_ir(&p).unwrap();
  assert!(ir.contains("@llvm.sadd.with.overflow.i64"));
  assert!(ir.contains("call i64 @ucell_sum"));
 }
}
