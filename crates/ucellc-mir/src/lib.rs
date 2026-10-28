//! Early control-flow MIR for scalar .cer functions.
//! Explicit blocks, local slots, checked arithmetic, calls, branch/loop edges
//! and poll markers. This is NOT a suspendable continuation-frame lowering.
use std::collections::HashMap;
use ucellc_parser::{Expr,Function,Statement};
#[derive(Clone,Copy,Debug,PartialEq,Eq,Hash)]
pub struct BlockId(pub usize);
#[derive(Clone,Copy,Debug,PartialEq,Eq,Hash)]
pub struct Register(pub usize);
#[derive(Clone,Copy,Debug,PartialEq,Eq,Hash)]
pub struct Slot(pub usize);
#[derive(Clone,Debug,PartialEq,Eq)]
pub enum ValueType{I64,Bool}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum BinaryOp{
 AddChecked,SubtractChecked,MultiplyChecked,DivideChecked,RemainderChecked,
 Equal,NotEqual,Less,LessEqual,Greater,GreaterEqual,
 LogicalAnd,LogicalOr,
}
#[derive(Clone,Debug,PartialEq,Eq)]
pub enum Instruction{
 ConstantI64{dest:Register,value:i64},
 ConstantBool{dest:Register,value:bool},
 Read{dest:Register,slot:Slot},
 Write{slot:Slot,src:Register},
 UnaryNegateChecked{dest:Register,src:Register},
 Not{dest:Register,src:Register},
 Binary{dest:Register,op:BinaryOp,lhs:Register,rhs:Register},
 Call{dest:Register,name:String,args:Vec<Register>},
 PollBudget,
}
#[derive(Clone,Debug,PartialEq,Eq)]
pub enum Terminator{
 Return(Option<Register>),
 Jump(BlockId),
 Branch{condition:Register,then_block:BlockId,else_block:BlockId},
 Trap,
}
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct BasicBlock{
 pub id:BlockId,pub instructions:Vec<Instruction>,pub terminator:Option<Terminator>,
}
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct MirFunction{
 pub name:String,pub blocks:Vec<BasicBlock>,pub slots:Vec<ValueType>,
 pub parameter_slots:Vec<Slot>,pub register_types:Vec<ValueType>,
 pub result:Option<ValueType>,pub may_suspend:bool,
}
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct Error{pub message:String}
type Result<T>=std::result::Result<T,Error>;
fn fail<T>(s:impl Into<String>)->Result<T>{Err(Error{message:s.into()})}

struct Builder{
 name:String,blocks:Vec<BasicBlock>,current:BlockId,
 slots:Vec<ValueType>,register_types:Vec<ValueType>,
 parameters:Vec<Slot>,bindings:HashMap<String,Slot>,result:Option<ValueType>,
}
impl Builder{
 fn new(function:&Function)->Result<Self>{
  if function.is_async{return fail("async functions require continuation lowering");}
  let result=match function.output.as_ref().map(|t|t.name.as_str()){
   Some("i64")=>Some(ValueType::I64),None=>None,
   _=>return fail("early MIR supports only i64 or unit return types"),
  };
  let mut builder=Self{name:function.name.clone(),blocks:vec![BasicBlock{
   id:BlockId(0),instructions:vec![],terminator:None}],current:BlockId(0),
   slots:vec![],register_types:vec![],parameters:vec![],bindings:HashMap::new(),result};
  for parameter in &function.params{
   if parameter.ty.name!="i64"{return fail("early MIR supports only i64 parameters");}
   let slot=builder.add_slot(ValueType::I64);
   if builder.bindings.insert(parameter.name.clone(),slot).is_some(){
    return fail("duplicate parameter name");
   }
   builder.parameters.push(slot);
  }
  Ok(builder)
 }
 fn add_slot(&mut self,kind:ValueType)->Slot{
  let id=Slot(self.slots.len());self.slots.push(kind);id
 }
 fn reg(&mut self,ty:ValueType)->Register{
  let reg=Register(self.register_types.len());self.register_types.push(ty);reg
 }
 fn emit(&mut self,op:Instruction){
  self.blocks[self.current.0].instructions.push(op);
 }
 fn make_block(&mut self)->BlockId{
  let id=BlockId(self.blocks.len());
  self.blocks.push(BasicBlock{id,instructions:Vec::new(),terminator:None});
  id
 }
 fn terminate(&mut self,term:Terminator)->Result<()>{
  let block=&mut self.blocks[self.current.0];
  if block.terminator.is_some(){return fail("terminator already set");}
  block.terminator=Some(term);Ok(())
 }
 fn kind(&self,reg:Register)->Result<ValueType>{
  self.register_types.get(reg.0).cloned().ok_or(Error{message:"invalid register".into()})
 }
 fn expect_kind(&self,reg:Register,kind:ValueType)->Result<()>{
  if self.kind(reg)?!=kind{return fail("incompatible MIR expression types");}
  Ok(())
 }
 fn expr(&mut self,expr:&Expr)->Result<Register>{
  match expr{
   Expr::Integer(value)=>{
    let dest=self.reg(ValueType::I64);
    self.emit(Instruction::ConstantI64{dest,value:*value});Ok(dest)
   }
   Expr::Boolean(value)=>{
    let dest=self.reg(ValueType::Bool);
    self.emit(Instruction::ConstantBool{dest,value:*value});Ok(dest)
   }
   Expr::Variable(name)=>{
    let slot=*self.bindings.get(name).ok_or(Error{message:format!("unbound {name}")})?;
    let dest=self.reg(self.slots[slot.0].clone());
    self.emit(Instruction::Read{dest,slot});Ok(dest)
   }
   Expr::Group(inner)=>self.expr(inner),
   Expr::Unary{operator,operand}=>{
    let src=self.expr(operand)?;
    let (kind,op)=match operator.as_str(){
     "-"=>{self.expect_kind(src,ValueType::I64)?;(ValueType::I64,false)}
     "!"=>{self.expect_kind(src,ValueType::Bool)?;(ValueType::Bool,true)}
     _=>return fail("unsupported unary operator in scalar MIR"),
    };
    let dest=self.reg(kind);
    if op{self.emit(Instruction::Not{dest,src});}
    else{self.emit(Instruction::UnaryNegateChecked{dest,src});}
    Ok(dest)
   }
   Expr::Binary{operator,left,right}=>{
    let is_assign=matches!(operator.as_str(),"="|"+="|"-="|"*="|"/=");
    if is_assign{
     let Expr::Variable(name)=left.as_ref() else{return fail("assignment needs local variable");};
     let slot=*self.bindings.get(name).ok_or(Error{message:"unknown local".into()})?;
     let rhs=self.expr(right)?;
     let next=if operator=="="{rhs}else{
      let lhs=self.reg(self.slots[slot.0].clone());
      self.emit(Instruction::Read{dest:lhs,slot});
      let operation=match operator.as_str(){
       "+="=>BinaryOp::AddChecked,"-="=>BinaryOp::SubtractChecked,
       "*="=>BinaryOp::MultiplyChecked,"/="=>BinaryOp::DivideChecked,
       _=>return fail("invalid assignment operator"),
      };
      self.expect_kind(lhs,ValueType::I64)?;
      self.expect_kind(rhs,ValueType::I64)?;
      let dest=self.reg(ValueType::I64);
      self.emit(Instruction::Binary{dest,op:operation,lhs,rhs});
      dest
     };
     self.expect_kind(next,self.slots[slot.0].clone())?;
     self.emit(Instruction::Write{slot,src:next});return Ok(next);
    }
    let lhs=self.expr(left)?;
    let rhs=self.expr(right)?;
    let (op,in_ty,out_ty)=match operator.as_str(){
     "+"=>(BinaryOp::AddChecked,ValueType::I64,ValueType::I64),
     "-"=>(BinaryOp::SubtractChecked,ValueType::I64,ValueType::I64),
     "*"=>(BinaryOp::MultiplyChecked,ValueType::I64,ValueType::I64),
     "/"=>(BinaryOp::DivideChecked,ValueType::I64,ValueType::I64),
     "%"=>(BinaryOp::RemainderChecked,ValueType::I64,ValueType::I64),
     "=="=>(BinaryOp::Equal,self.kind(lhs)?,ValueType::Bool),
     "!="=>(BinaryOp::NotEqual,self.kind(lhs)?,ValueType::Bool),
     "<"=>(BinaryOp::Less,ValueType::I64,ValueType::Bool),
     "<="=>(BinaryOp::LessEqual,ValueType::I64,ValueType::Bool),
     ">"=>(BinaryOp::Greater,ValueType::I64,ValueType::Bool),
     ">="=>(BinaryOp::GreaterEqual,ValueType::I64,ValueType::Bool),
     "&&"=>(BinaryOp::LogicalAnd,ValueType::Bool,ValueType::Bool),
     "||"=>(BinaryOp::LogicalOr,ValueType::Bool,ValueType::Bool),
     _=>return fail("unknown binary operator"),
    };
    self.expect_kind(lhs,in_ty.clone())?;
    self.expect_kind(rhs,in_ty)?;
    // Short-circuit operators require CFG lowering; deliberately reject
    // before emitting eagerly evaluated logical operations.
    if matches!(op,BinaryOp::LogicalAnd|BinaryOp::LogicalOr){
     return fail("logical short-circuit CFG lowering not implemented");
    }
    let dest=self.reg(out_ty);
    self.emit(Instruction::Binary{dest,op,lhs,rhs});Ok(dest)
   }
   Expr::Call{callee,arguments}=>{
    let Expr::Variable(name)=callee.as_ref() else{return fail("indirect call unsupported");};
    let mut args=Vec::new();
    for expression in arguments{
     let reg=self.expr(expression)?;
     self.expect_kind(reg,ValueType::I64)?;
     args.push(reg);
    }
    let dest=self.reg(ValueType::I64);
    self.emit(Instruction::Call{dest,name:name.clone(),args});
    Ok(dest)
   }
   Expr::Field{..}|Expr::String(_)=>fail("field/string lowering requires aggregate MIR"),
  }
 }
 fn statements(&mut self,statements:&[Statement])->Result<()>{
  for statement in statements{
   if self.blocks[self.current.0].terminator.is_some(){
    return fail("unreachable statement after terminator");
   }
   self.statement(statement)?;
  }
  Ok(())
 }
 fn statement(&mut self,statement:&Statement)->Result<()>{
  match statement{
   Statement::Let{name,ty,value}=>{
    let reg=self.expr(value)?;
    let kind=self.kind(reg)?;
    if ty.as_ref().is_some_and(|t|t.name!=match &kind{ValueType::I64=>"i64",ValueType::Bool=>"bool"}){
     return fail("local type mismatch");
    }
    if self.bindings.contains_key(name){return fail("binding shadowing awaits scopes");}
    let slot=self.add_slot(kind);
    self.bindings.insert(name.clone(),slot);
    self.emit(Instruction::Write{slot,src:reg});
   }
   Statement::Expr(expr)=>{self.expr(expr)?;}
   Statement::Return(result)=>{
    let value=result.as_ref().map(|expr|self.expr(expr)).transpose()?;
    match (value,self.result.clone()){
     (Some(reg),Some(expected))=>self.expect_kind(reg,expected)?,
     (None,None)=>{},
     _=>return fail("return type mismatch"),
    }
    self.terminate(Terminator::Return(value))?;
   }
   Statement::Block(statements)=>{
    let saved=self.bindings.clone();
    self.statements(statements)?;
    self.bindings=saved;
   }
   Statement::If{condition,then_body,else_body}=>{
    let condition=self.expr(condition)?;
    self.expect_kind(condition,ValueType::Bool)?;
    let yes=self.make_block();let no=self.make_block();let after=self.make_block();
    self.terminate(Terminator::Branch{condition,then_block:yes,else_block:no})?;
    let original=self.bindings.clone();
    self.current=yes;self.statements(then_body)?;
    let yes_terminal=self.blocks[self.current.0].terminator.is_some();
    if !yes_terminal{self.terminate(Terminator::Jump(after))?;}
    self.bindings=original.clone();
    self.current=no;self.statements(else_body)?;
    let no_terminal=self.blocks[self.current.0].terminator.is_some();
    if !no_terminal{self.terminate(Terminator::Jump(after))?;}
    self.bindings=original;self.current=after;
    if yes_terminal&&no_terminal{
     self.terminate(Terminator::Trap)?;
    }
   }
   Statement::While{condition,body}=>{
    let header=self.make_block();let body_block=self.make_block();let end=self.make_block();
    self.terminate(Terminator::Jump(header))?;
    self.current=header;
    self.emit(Instruction::PollBudget);
    let test=self.expr(condition)?;
    self.expect_kind(test,ValueType::Bool)?;
    self.terminate(Terminator::Branch{condition:test,then_block:body_block,else_block:end})?;
    let original=self.bindings.clone();
    self.current=body_block;self.statements(body)?;
    if self.blocks[self.current.0].terminator.is_none(){
     self.terminate(Terminator::Jump(header))?;
    }
    self.bindings=original;self.current=end;
   }
  }
  Ok(())
 }
 fn finish(mut self)->Result<MirFunction>{
  if self.blocks[self.current.0].terminator.is_none(){
   if self.result.is_some(){return fail("missing return at end of function");}
   self.terminate(Terminator::Return(None))?;
  }
  let function=MirFunction{
   name:self.name,blocks:self.blocks,slots:self.slots,parameter_slots:self.parameters,
   register_types:self.register_types,result:self.result,may_suspend:false,
  };
  verify(&function)?;
  Ok(function)
 }
}
pub fn lower_function(function:&Function)->Result<MirFunction>{
 let mut builder=Builder::new(function)?;
 builder.statements(&function.body)?;
 builder.finish()
}
pub fn verify(function:&MirFunction)->Result<()>{
 if function.blocks.is_empty(){return fail("MIR has no entry block");}
 for (index,block) in function.blocks.iter().enumerate(){
  if block.id!=BlockId(index){return fail("noncanonical block ordering");}
  let Some(term)=&block.terminator else{return fail("block missing terminator");};
  let check_block=|id:BlockId|if id.0<function.blocks.len(){Ok(())}
   else{fail("branch targets invalid block")};
  match term{
   Terminator::Jump(next)=>check_block(*next)?,
   Terminator::Branch{then_block,else_block,condition}=>{
    check_block(*then_block)?;check_block(*else_block)?;
    if function.register_types.get(condition.0)!=Some(&ValueType::Bool){
     return fail("branch must have bool condition");
    }
   }
   Terminator::Return(reg)=>{
    if let Some(reg)=reg{
     if function.register_types.get(reg.0)!=function.result.as_ref(){
      return fail("return MIR type mismatch");
     }
    }else if function.result.is_some(){return fail("required return missing");}
   }
   Terminator::Trap=>{},
  }
  for op in &block.instructions{
   if let Instruction::Read{slot,..}|Instruction::Write{slot,..}=op{
    if slot.0>=function.slots.len(){return fail("invalid local slot");}
   }
  }
 }
 Ok(())
}
#[cfg(test)]
mod tests{
 use super::*;
 use ucellc_parser::{parse,Item};
 #[test]
 fn lowers_if_while_with_budget(){
  let ast=parse("fn main()->i64 { let n:i64 = 0; while n < 3 { n += 1; } if n == 3 { return n; } else { return 0; } }").unwrap();
  let Item::Function(f)=&ast.items[0] else{panic!();};
  let mir=lower_function(f).unwrap();
  assert!(mir.blocks.iter().any(|b|b.instructions.iter().any(
   |i|matches!(i,Instruction::PollBudget))));
  assert!(verify(&mir).is_ok());
 }
}
