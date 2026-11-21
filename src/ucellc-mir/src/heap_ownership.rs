//! Reference-counting obligations for verified typed MIR.
//!
//! This plan classifies managed SSA definitions and function exits. It is
//! not a borrow checker, a move proof, or permission to expose raw pointers.
//! The native backend zero-initializes every managed slot at entry, retains
//! borrowed replacements before releasing old contents, and adopts fresh
//! producer references. A loop reuses its slots instead of leaking per turn.
//! Phi definitions are a parallel group: retain every incoming managed value
//! before releasing any old Phi slot, including mutually swapped references.
use std::collections::HashSet;
use crate::nested::{Block,Error,Exit,Function,Op,Reg,defined_registers};
use crate::sum_layout::ValueShape;

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum DefinitionMode{Adopt,Retain}
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct ManagedDefinition{
 pub register:Reg,
 pub mode:DefinitionMode,
}
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct OperationOwnership{
 pub block:Block,
 pub operation:usize,
 pub definitions:Vec<ManagedDefinition>,
}
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct ExitCleanup{
 pub block:Block,
 /// Retain the returned values before releasing any managed local slot.
 pub retain_return:Vec<Reg>,
 pub release:Vec<Reg>,
}
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct OwnershipPlan{
 /// Allocate and zero one managed slot per register, at function entry.
 pub managed:Vec<Reg>,
 /// Parameters are caller-borrowed and need entry retains in the callee.
 pub parameters:Vec<Reg>,
 pub operations:Vec<OperationOwnership>,
 pub exits:Vec<ExitCleanup>,
}
pub fn contains_heap(shape:&ValueShape)->bool{shape.contains_heap()}

fn mode(op:&Op,register:Reg,shape:&ValueShape)->DefinitionMode{
 match op{
  Op::Const{..}|Op::Call{..}|Op::VecNew{..}|Op::VecFrom{..}|
  Op::VecPush{..}|Op::VecInsert{..}|Op::VecReserve{..}|Op::VecClear{..}|
  Op::VecExtend{..}|Op::VecTruncate{..}|Op::VecReverse{..}|Op::VecSwap{..}|
  Op::VecClone{..}|Op::TextConcat{..}|Op::TextClone{..}|
  Op::TextSplice{..}|Op::TextTruncate{..}|Op::MapNew{..}|Op::MapPut{..}|
  Op::BinaryNew{..}|Op::BinaryPush{..}|Op::BinaryConcat{..}=>DefinitionMode::Adopt,
  Op::MapGet{..}=>DefinitionMode::Retain,
  Op::VecPop{updated,..}|Op::VecRemove{updated,..}|Op::MapRemove{updated,..} if *updated==register=>DefinitionMode::Adopt,
  // Extraction results still borrow the original buffer's active child;
  // retaining them gives Owned elements an independent managed reference.
  Op::VecPop{..}|Op::VecRemove{..}|Op::MapRemove{..}=>DefinitionMode::Retain,
  // A general clone shares the same value tree and retains its active
  // heap references; typed layout and source value remain unchanged.
  Op::Clone{..}=>DefinitionMode::Retain,
  Op::Slice{..} if matches!(shape,ValueShape::HeapText|ValueShape::Vector(_)|ValueShape::Binary)=>DefinitionMode::Adopt,
  Op::WithIndex{..} if matches!(shape,ValueShape::Vector(_))=>DefinitionMode::Adopt,
  _=>DefinitionMode::Retain,
 }
}

/// Build runtime RC obligations after typed MIR verification. Structural
/// checks here prevent a malformed definition table from silently omitting
/// a managed result; full type/dominance checks remain in nested::verify.
pub fn plan(function:&Function)->Result<OwnershipPlan,Error>{
 let kind=|register:Reg|function.kinds.get(register.0)
  .ok_or_else(||Error("ownership plan register is out of bounds".into()));
 let managed=function.kinds.iter().enumerate()
  .filter(|(_,shape)|contains_heap(shape)).map(|(index,_)|Reg(index)).collect::<Vec<_>>();
 let mut parameters=Vec::new();
 let mut defined=HashSet::new();
 for &parameter in &function.parameters{
  let shape=kind(parameter)?;
  if !defined.insert(parameter){return Err(Error("ownership plan has duplicate parameter definitions".into()));}
  if contains_heap(shape){parameters.push(parameter);}
 }
 let mut operations=Vec::new();
 let mut exits=Vec::new();
 for (block,body) in function.blocks.iter().enumerate(){
  for (operation,op) in body.operations.iter().enumerate(){
   let mut definitions=Vec::new();
   for register in defined_registers(op){
    let shape=kind(register)?;
    if !defined.insert(register){return Err(Error("ownership plan has duplicate SSA definitions".into()));}
    if contains_heap(shape){definitions.push(ManagedDefinition{register,mode:mode(op,register,shape)});}
   }
   if !definitions.is_empty(){operations.push(OperationOwnership{
    block:Block(block),operation,definitions,
   });}
  }
  let exit=body.exit.as_ref().ok_or_else(||Error("ownership plan has an unterminated block".into()))?;
  let returned=match exit{
   Exit::Return(value)=>vec![*value],
   Exit::ReturnCaptured{reply,values}=>reply.iter().chain(values).copied().collect(),
   Exit::ReturnUnit|Exit::Trap=>Vec::new(),
   Exit::Jump(_)|Exit::Branch{..}=>continue,
  };
  let mut retain_return=Vec::new();
  for register in returned{
   if contains_heap(kind(register)?){retain_return.push(register);}
  }
  exits.push(ExitCleanup{block:Block(block),retain_return,release:managed.clone()});
 }
 if (0..function.kinds.len()).any(|index|!defined.contains(&Reg(index))){
  return Err(Error("ownership plan register has no SSA definition".into()));
 }
 Ok(OwnershipPlan{managed,parameters,operations,exits})
}
