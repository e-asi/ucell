//! Direct LLVM IR lowering of the typed, stackless scalar async MIR.
//!
//! This stage emits actual native LLVM arithmetic, state dispatch, await
//! arguments and state/ordinal outputs. It is not the completed C GuestAsyncV1
//! ABI: the Host must still own the canonical serialized frames, validate
//! reply types, populate the typed slot buffer, dispatch effects and guard
//! the signed CodeImage. No raw host/guest pointer survives an await.
use std::collections::{HashMap,HashSet};
use std::fmt::Write;
use ucellc_async_mir::{Action,Exit,Expression,FunctionMir,TypedExpr};
use ucellc_continuation::FrameType;

#[derive(Clone,Debug,PartialEq,Eq)]
pub struct Error(pub String);
type Result<T>=std::result::Result<T,Error>;
fn fail<T>(s:impl Into<String>)->Result<T>{Err(Error(s.into()))}

#[derive(Clone,Debug,PartialEq,Eq)]
pub struct EffectSignature{
 pub ordinal:u32,
 pub state:u32,
 pub callee:String,
 pub arguments:Vec<FrameType>,
 pub next_state:u32,
 pub result_slot:Option<u32>,
}
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct Module{
 pub llvm_ir:String,
 pub symbol:String,
 pub slots:Vec<(u32,FrameType)>,
 pub effects:Vec<EffectSignature>,
 pub result:Option<FrameType>,
}
fn scalar(t:FrameType)->Result<&'static str>{
 match t{
  FrameType::Bool=>Ok("i1"),
  FrameType::I64|FrameType::U64=>Ok("i64"),
  FrameType::String=>fail("direct LLVM scalar async backend does not support String frames"),
 }
}
fn symbol(name:&str)->Result<String>{
 if name.is_empty()||!name.as_bytes()[0].is_ascii_alphabetic()&&
  name.as_bytes()[0]!=b'_'||
  !name.bytes().all(|ch|ch.is_ascii_alphanumeric()||ch==b'_'){
  return fail(format!("invalid LLVM async function identifier: {name}"));
 }
 Ok(format!("ucell_async_{name}_step"))
}
struct Emitter<'a>{
 source:&'a FunctionMir,
 slots:HashMap<u32,(usize,FrameType)>,
 out:String,
 next:usize,
 current_block:String,
}
impl<'a> Emitter<'a>{
 fn new(ir:&'a FunctionMir)->Result<Self>{
  let mut slots=HashMap::new();
  for (index,(id,_,kind,_)) in ir.slots.iter().enumerate(){
   scalar(*kind)?;
   if slots.insert(*id,(index,*kind)).is_some(){
    return fail("duplicate LLVM async slot");
   }
  }
  Ok(Self{source:ir,slots,out:String::new(),next:0,current_block:String::new()})
 }
 fn line(&mut self,line:impl AsRef<str>){
  writeln!(&mut self.out,"  {}",line.as_ref()).unwrap();
 }
 fn label(&mut self,label:impl AsRef<str>){
  self.current_block=label.as_ref().to_string();
  writeln!(&mut self.out,"{}:",label.as_ref()).unwrap();
 }
 fn temp(&mut self)->String{
  let name=format!("%t{}",self.next);self.next+=1;name
 }
 fn branch_on_error(&mut self,condition:&str){
  let success=format!("good{}",self.next);self.next+=1;
  self.line(format!("br i1 {condition}, label %arith_error, label %{success}"));
  self.label(success);
 }
 fn slot_pointer(&mut self,id:u32)->Result<(String,FrameType)>{
  let (index,kind)=*self.slots.get(&id)
   .ok_or_else(||Error(format!("unknown async MIR frame slot {id}")))?;
  let ptr=self.temp();
  self.line(format!("{ptr} = getelementptr i64, ptr %slots, i64 {index}"));
  Ok((ptr,kind))
 }
 fn as_i64(&mut self,value:&str,kind:FrameType)->Result<String>{
  if kind==FrameType::Bool{
   let converted=self.temp();
   self.line(format!("{converted} = zext i1 {value} to i64"));
   Ok(converted)
  }else{scalar(kind)?;Ok(value.to_string())}
 }
 fn expression(&mut self,value:&Expression)->Result<(String,FrameType)>{
  match value{
   Expression::I64(n)=>Ok((n.to_string(),FrameType::I64)),
   Expression::U64(n)=>Ok(((*n as i64).to_string(),FrameType::U64)),
   Expression::Bool(v)=>Ok(((if *v{"true"}else{"false"}).to_string(),FrameType::Bool)),
   Expression::Text(_)=>fail("String is not yet scalar LLVM async"),
   Expression::Slot(id)=>{
    let (ptr,kind)=self.slot_pointer(*id)?;
    let value=self.temp();
    self.line(format!("{value} = load i64, ptr {ptr}"));
    if kind==FrameType::Bool{
     let flag=self.temp();
     self.line(format!("{flag} = icmp ne i64 {value}, 0"));
     Ok((flag,kind))
    }else{Ok((value,kind))}
   }
   Expression::Unary{operator,operand}=>{
    let (value,kind)=self.expression(operand)?;
    match (operator.as_str(),kind){
     ("!",FrameType::Bool)=>{
      let dst=self.temp();
      self.line(format!("{dst} = xor i1 {value}, true"));
      Ok((dst,kind))
     }
     ("-",FrameType::I64)=>{
      let value=self.checked("ssub","0",&value)?;
      Ok((value,kind))
     }
     _=>fail("invalid LLVM async unary operation"),
    }
   }
   Expression::Binary{operator,left,right}=>{
    if operator=="&&"||operator=="||"{
     // A checked arithmetic expression in the RHS may fail, so short
     // circuiting must be a real CFG diamond, not an eager LLVM and/or.
     let (lhs,kind)=self.expression(left)?;
     if kind!=FrameType::Bool{return fail("logical left operand must be bool");}
     let id=self.next;self.next+=1;
     let eval_label=format!("logic_eval{id}");
     let skip_label=format!("logic_skip{id}");
     let join_label=format!("logic_join{id}");
     if operator=="&&"{
      self.line(format!("br i1 {lhs}, label %{eval_label}, label %{skip_label}"));
     }else{
      self.line(format!("br i1 {lhs}, label %{skip_label}, label %{eval_label}"));
     }
     self.label(&eval_label);
     let (rhs,kind)=self.expression(right)?;
     if kind!=FrameType::Bool{return fail("logical right operand must be bool");}
     let rhs_end=self.current_block.clone();
     self.line(format!("br label %{join_label}"));
     self.label(&skip_label);
     self.line(format!("br label %{join_label}"));
     self.label(&join_label);
     let dst=self.temp();
     let short=if operator=="&&"{"false"}else{"true"};
     self.line(format!("{dst} = phi i1 [{rhs}, %{rhs_end}], [{short}, %{skip_label}]"));
     return Ok((dst,FrameType::Bool));
    }
    let (lhs,left_ty)=self.expression(left)?;
    let (rhs,right_ty)=self.expression(right)?;
    if left_ty!=right_ty{return fail("LLVM async operand type mismatch");}
    let kind=left_ty;
    let output=match operator.as_str(){
     "+"|"-"|"*" if matches!(kind,FrameType::I64|FrameType::U64)=>{
      let code=match operator.as_str(){"+"=>"add","-"=>"sub",_=>"mul"};
      let signed=if kind==FrameType::U64{"u"}else{"s"};
      (self.checked(&format!("{signed}{code}"),&lhs,&rhs)?,kind)
     }
     "/"|"%" if matches!(kind,FrameType::I64|FrameType::U64)=>{
      (self.divide(operator,&lhs,&rhs,kind==FrameType::U64)?,kind)
     }
     "=="|"!="=>{
      let op=if operator=="=="{"eq"}else{"ne"};
      let t=scalar(kind)?;
      let dst=self.temp();
      self.line(format!("{dst} = icmp {op} {t} {lhs}, {rhs}"));
      (dst,FrameType::Bool)
     }
     "<"|"<="|">"|">=" if matches!(kind,FrameType::I64|FrameType::U64)=>{
      let op=match operator.as_str(){"<"=>"lt","<="=>"le",">"=>"gt",_=>"ge"};
      let signed=if kind==FrameType::U64{"u"}else{"s"};
      let dst=self.temp();
      self.line(format!("{dst} = icmp {signed}{op} i64 {lhs}, {rhs}"));
      (dst,FrameType::Bool)
     }
     _=>return fail("invalid LLVM async binary operation"),
    };
    Ok(output)
   }
  }
 }
 fn checked(&mut self,op:&str,lhs:&str,rhs:&str)->Result<String>{
  let pair=self.temp();
  self.line(format!("{pair} = call {{ i64, i1 }} @llvm.{op}.with.overflow.i64(i64 {lhs}, i64 {rhs})"));
  let overflow=self.temp();
  self.line(format!("{overflow} = extractvalue {{ i64, i1 }} {pair}, 1"));
  self.branch_on_error(&overflow);
  let dst=self.temp();
  self.line(format!("{dst} = extractvalue {{ i64, i1 }} {pair}, 0"));
  Ok(dst)
 }
 fn divide(&mut self,operator:&str,lhs:&str,rhs:&str,unsigned:bool)->Result<String>{
  let zero=self.temp();
  self.line(format!("{zero} = icmp eq i64 {rhs}, 0"));
  let invalid=if unsigned{zero}else{
   let min=self.temp();
   self.line(format!("{min} = icmp eq i64 {lhs}, -9223372036854775808"));
   let neg=self.temp();
   self.line(format!("{neg} = icmp eq i64 {rhs}, -1"));
   let overflow=self.temp();
   self.line(format!("{overflow} = and i1 {min}, {neg}"));
   let combined=self.temp();
   self.line(format!("{combined} = or i1 {zero}, {overflow}"));
   combined
  };
  self.branch_on_error(&invalid);
  let dst=self.temp();
  let op=match (operator,unsigned){
   ("/",true)=>"udiv",("/",false)=>"sdiv",
   ("%",true)=>"urem",("%",false)=>"srem",
   _=>return fail("invalid LLVM async division operator"),
  };
  self.line(format!("{dst} = {op} i64 {lhs}, {rhs}"));
  Ok(dst)
 }
 fn typed(&mut self,expr:&TypedExpr)->Result<(String,FrameType)>{
  let (value,actual)=self.expression(&expr.expression)?;
  if actual!=expr.ty{return fail("incorrect scalar type annotation in async MIR");}
  Ok((value,actual))
 }
 fn store_slot(&mut self,id:u32,expr:&TypedExpr)->Result<()>{
  let (value,ty)=self.typed(expr)?;
  let (ptr,declared)=self.slot_pointer(id)?;
  if declared!=ty{return fail(format!("assignment type mismatch in slot {id}"));}
  let word=self.as_i64(&value,ty)?;
  self.line(format!("store i64 {word}, ptr {ptr}"));
  Ok(())
 }
 /// Finite, non-suspending branch. Shared frame slots are canonical
 /// storage, so both arms join without native pointers or Phi spills.
 fn emit_conditional(
  &mut self,condition:&TypedExpr,yes:&[Action],no:&[Action]
 )->Result<()>{
  let (flag,kind)=self.typed(condition)?;
  if kind!=FrameType::Bool{return fail("LLVM conditional must be bool");}
  let id=self.next;self.next+=1;
  let then_label=format!("if_then{id}");
  let else_label=format!("if_else{id}");
  let join_label=format!("if_join{id}");
  self.line(format!("br i1 {flag}, label %{then_label}, label %{else_label}"));
  self.label(&then_label);
  self.emit_branch_actions(yes)?;
  self.line(format!("br label %{join_label}"));
  self.label(&else_label);
  self.emit_branch_actions(no)?;
  self.line(format!("br label %{join_label}"));
  self.label(&join_label);
  Ok(())
 }
 fn emit_branch_actions(&mut self,actions:&[Action])->Result<()>{
  for action in actions{
   match action{
    Action::Assign{slot,value}=>self.store_slot(*slot,value)?,
    Action::Conditional{condition,when_true,when_false}=>
     self.emit_conditional(condition,when_true,when_false)?,
    Action::Return(_)=>return fail("LLVM conditional cannot contain return"),
   }
  }
  Ok(())
 }
 fn emit_state(&mut self,state:&ucellc_async_mir::State)->Result<()>{
  self.label(format!("state{}",state.id));
  for action in &state.actions{
   match action{
    Action::Assign{slot,value}=>self.store_slot(*slot,value)?,
    Action::Conditional{condition,when_true,when_false}=>
     self.emit_conditional(condition,when_true,when_false)?,
    Action::Return(value)=>{
     match (value,self.source.result){
      (Some(v),Some(declared))=>{
       let (word,actual)=self.typed(v)?;
       if declared!=actual{return fail("LLVM async return type mismatch");}
       let result=self.as_i64(&word,actual)?;
       self.line(format!("store i64 {result}, ptr %result"));
      }
      (None,None)=>self.line("store i64 0, ptr %result"),
      _=>return fail("invalid LLVM async return value"),
     }
     self.line("ret i32 2"); // Complete
     return Ok(());
    }
   }
  }
  match &state.exit{
   Exit::Complete=>{
    if self.source.result.is_some(){
     return fail("typed LLVM async function lacks required return");
    }
    self.line("store i64 0, ptr %result");
    self.line("ret i32 2");
   }
   Exit::Await{arguments,request_ordinal,next_state,..}=>{
    if arguments.len()>64{return fail("more than 64 LLVM async effect arguments");}
    for (index,arg) in arguments.iter().enumerate(){
     let (raw,kind)=self.typed(arg)?;
     let word=self.as_i64(&raw,kind)?;
     let ptr=self.temp();
     self.line(format!("{ptr} = getelementptr i64, ptr %effects, i64 {index}"));
     self.line(format!("store i64 {word}, ptr {ptr}"));
    }
    self.line(format!("store i32 {request_ordinal}, ptr %effect_ordinal"));
    self.line(format!("store i32 {next_state}, ptr %next_state"));
    self.line(format!("store i32 {}, ptr %effect_len",arguments.len()));
    self.line("ret i32 1"); // Await
   }
  }
  Ok(())
 }
}
pub fn emit(ir:&FunctionMir)->Result<Module>{
 ucellc_async_mir::verify(ir).map_err(|e|Error(e.0))?;
 if ir.states.len()>256||ir.slots.len()>256{return fail("LLVM async size limit: 256 slots/states");}
 if ir.parameter_count>ir.slots.len(){return fail("invalid LLVM async parameter count");}
 let name=symbol(&ir.name)?;
 let mut emitter=Emitter::new(ir)?;
 let mut effects=Vec::new();
 let mut seen_ordinals=HashSet::new();
 for state in &ir.states{
  if let Exit::Await{callee,arguments,request_ordinal,result_slot,next_state}=&state.exit{
   if !seen_ordinals.insert(*request_ordinal){
    return fail("duplicate LLVM async await ordinal");
   }
   if callee.is_empty()||!callee.bytes().all(|x|x.is_ascii_alphanumeric()||x==b'_'){
    return fail("invalid effect function name");
   }
   for arg in arguments{scalar(arg.ty)?;}
   effects.push(EffectSignature{ordinal:*request_ordinal,state:state.id,
    callee:callee.clone(),arguments:arguments.iter().map(|e|e.ty).collect(),
    next_state:*next_state,result_slot:*result_slot});
  }
 }
 writeln!(&mut emitter.out,"; direct typed scalar async LLVM state machine: {}",ir.name).unwrap();
 emitter.out.push_str("; i64 slots are canonical integer words; bool is 0/1.\n");
 emitter.out.push_str("; return 1=await, 2=complete, -1=invalid state, -2=arithmetic failure.\n");
 emitter.out.push_str("; Host must validate slot capacity/types and canonical frame before invocation.\n");
 for op in ["sadd","ssub","smul","uadd","usub","umul"]{
  writeln!(&mut emitter.out,"declare {{ i64, i1 }} @llvm.{op}.with.overflow.i64(i64, i64)").unwrap();
 }
 writeln!(&mut emitter.out,"define i32 @{name}(i32 %state, ptr %slots, ptr %result, ptr %effects, ptr %next_state, ptr %effect_ordinal, ptr %effect_len) {{").unwrap();
 emitter.label("entry");
 emitter.line("switch i32 %state, label %invalid_state [");
 for state in &ir.states{
  emitter.line(format!("  i32 {}, label %state{}",state.id,state.id));
 }
 emitter.line("]");
 emitter.label("invalid_state");
 emitter.line("ret i32 -1");
 emitter.label("arith_error");
 emitter.line("ret i32 -2");
 for state in &ir.states{emitter.emit_state(state)?;}
 emitter.out.push_str("}\n");
 Ok(Module{
  llvm_ir:emitter.out,
  symbol:name,
  slots:ir.slots.iter().map(|(id,_,ty,_)|(*id,*ty)).collect(),
  effects,result:ir.result,
 })
}
#[cfg(test)]
mod tests{
 use super::*;
 use ucellc_async_mir::lower;
 use ucellc_parser::{parse,Item};
 #[test]
 fn direct_llvm_emits_nested_if_else_before_checked_return(){
  let ast=parse(
   "async fn Work(n:i64)->i64 { x:i64=n; if n>0  -> begin  x+=1; if n>10  -> begin  x*=2;  end end   end;   _ -> begin  x-=1;  end end  return x; }"
  ).unwrap();
  let Item::Function(f)=&ast.items[0] else{panic!();};
  let llvm=emit(&lower(f).unwrap()).unwrap().llvm_ir;
  assert!(llvm.contains("if_then"));
  assert!(llvm.contains("if_else"));
  assert!(llvm.contains("if_join"));
  assert!(llvm.contains("@llvm.sadd.with.overflow.i64"));
  assert!(llvm.contains("ret i32 2"));
 }
 #[test]
 fn lowers_direct_native_checked_two_awaits(){
  let ast=parse("async fn Work(n:i64)->i64 { a:i64=n+1; b:i64=await twice(a); c:i64=await plus(b,1); return c; }").unwrap();
  let Item::Function(function)=&ast.items[0] else{panic!();};
  let generated=emit(&lower(function).unwrap()).unwrap();
  assert_eq!(generated.effects.len(),2);
  assert!(generated.llvm_ir.contains("switch i32 %state"));
  assert!(generated.llvm_ir.contains("@llvm.sadd.with.overflow.i64"));
  assert!(generated.llvm_ir.contains("store i32 1, ptr %next_state"));
  assert!(generated.llvm_ir.contains("store i32 2, ptr %next_state"));
  assert!(generated.llvm_ir.contains("ret i32 2"));
 }
 #[test]
 fn nested_short_circuit_uses_correct_phi_predecessors(){
  let ast=parse("async fn Work(a:bool,b:bool,c:bool)->bool { okay:bool=a andalso (b orelse c); return okay; }").unwrap();
  let Item::Function(f)=&ast.items[0] else{panic!();};
  let llvm=emit(&lower(f).unwrap()).unwrap().llvm_ir;
  assert_eq!(llvm.matches("phi i1").count(),2);
  assert!(llvm.contains("logic_join"));
  assert!(llvm.contains("logic_skip"));
 }
 #[test]
 fn short_circuit_skips_trapping_rhs_using_phi_blocks(){
  let ast=parse("async fn Work(n:i64)->bool { test:bool=false andalso (n/0>0); return test; }").unwrap();
  let Item::Function(f)=&ast.items[0] else{panic!();};
  let ir=emit(&lower(f).unwrap()).unwrap().llvm_ir;
  assert!(ir.contains("logic_skip"));
  assert!(ir.contains("logic_eval"));
  assert!(ir.contains("phi i1"));
  assert!(ir.contains("sdiv i64"));
  assert!(ir.contains("label %arith_error"));
 }
 #[test]
 fn preserves_unsigned_arithmetic_for_native_scalar_guests(){
  let ast=parse("async fn Work(n:u64)->u64 { a:u64=n+1; b:u64=await fetch(a); return b; }").unwrap();
  let Item::Function(f)=&ast.items[0] else{panic!();};
  let native=emit(&lower(f).unwrap()).unwrap();
  assert!(native.llvm_ir.contains("@llvm.uadd.with.overflow.i64"));
  assert_eq!(native.result,Some(FrameType::U64));
 }
}
