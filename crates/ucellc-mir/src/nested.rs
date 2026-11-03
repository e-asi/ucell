//! Typed, bounded SSA CFG for dynamically constructed recursive sums.
//!
//! This is a separate opt-in native profile, preserving the old shallow
//! tagged ABI. Every register carries an exact ValueShape. Extraction
//! is always checked at the native instruction before reading payloads.
//! The current source profile supports typed let, immutable values,
//! variable assignments, returning if/match arms and synchronous calls;
//! loops, arithmetic, ownership and async/Actor are not yet lowered.
use std::collections::{HashMap,HashSet};
use ucellc_parser::{Program,Item,Expr,Statement,Pattern,MatchArm};
use crate::sum_layout::{ValueShape,Value,SumVariant};

#[derive(Clone,Debug,PartialEq,Eq)]
pub struct Error(pub String);
pub type Result<T>=std::result::Result<T,Error>;
fn fail<T>(msg:impl Into<String>)->Result<T>{Err(Error(msg.into()))}
#[derive(Clone,Copy,Debug,PartialEq,Eq,Hash)]
pub struct Reg(pub usize);
#[derive(Clone,Copy,Debug,PartialEq,Eq,Hash)]
pub struct Block(pub usize);
#[derive(Clone,Debug,PartialEq,Eq)]
pub enum Op{
 Const{dest:Reg,value:Value},
 Make{dest:Reg,variant:SumVariant,payload:Option<Reg>},
 Test{dest:Reg,source:Reg,variant:SumVariant},
 Extract{dest:Reg,source:Reg,variant:SumVariant},
 Equal{dest:Reg,left:Reg,right:Reg},
 Call{dest:Reg,name:String,args:Vec<Reg>},
 CallUnit{name:String,args:Vec<Reg>},
 Phi{dest:Reg,sources:Vec<(Block,Reg)>},
}
#[derive(Clone,Debug,PartialEq,Eq)]
pub enum Exit{
 Return(Reg),ReturnUnit,Jump(Block),
 Branch{condition:Reg,yes:Block,no:Block},Trap,
}
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct BasicBlock{pub operations:Vec<Op>,pub exit:Option<Exit>}
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct Signature{
 pub parameters:Vec<ValueShape>,
 pub result:Option<ValueShape>,
}
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct Function{
 pub name:String,
 pub signature:Signature,
 pub parameters:Vec<Reg>,
 pub kinds:Vec<ValueShape>,
 pub blocks:Vec<BasicBlock>,
}
fn shape(ty:&ucellc_parser::Type)->Result<ValueShape>{
 ValueShape::parse(ty).map_err(|e|Error(e.0))
}
fn variant(name:&str)->Result<SumVariant>{
 match name{
  "Some"=>Ok(SumVariant::Some),"None"=>Ok(SumVariant::None),
  "Ok"=>Ok(SumVariant::Ok),"Err"=>Ok(SumVariant::Err),
  _=>fail(format!("unknown nested sum constructor or pattern: {name}")),
 }
}
fn slot(shape:&ValueShape,which:SumVariant)
 ->Result<Option<ValueShape>>{
 shape.variant_slot(which).map(|s|s.payload.cloned())
  .map_err(|e|Error(e.0))
}
fn signature_table(program:&Program)->Result<HashMap<String,Signature>>{
 if !program.imports.is_empty(){return fail("nested native program has unresolved imports");}
 let mut table=HashMap::new();
 for item in &program.items{
  let Item::Function(f)=item else{
   return fail("nested native profile does not support Actor declarations");
  };
  if f.is_async||!f.type_params.is_empty(){
   return fail("nested native profile requires concrete synchronous functions");
  }
  let parameters=f.params.iter().map(|p|shape(&p.ty))
   .collect::<Result<Vec<_>>>()?;
  let result=f.output.as_ref().map(shape).transpose()?;
  if table.insert(f.name.clone(),Signature{parameters,result}).is_some(){
   return fail(format!("duplicate nested native function {}",f.name));
  }
 }
 Ok(table)
}
struct Lower<'a>{
 name:String,signature:Signature,all:&'a HashMap<String,Signature>,
 kinds:Vec<ValueShape>,parameters:Vec<Reg>,
 blocks:Vec<BasicBlock>,current:Block,locals:HashMap<String,Reg>,
}
impl Lower<'_>{
 fn reg(&mut self,kind:ValueShape)->Reg{
  let id=self.kinds.len();self.kinds.push(kind);Reg(id)
 }
 fn block(&mut self)->Block{
  let id=self.blocks.len();
  self.blocks.push(BasicBlock{operations:Vec::new(),exit:None});
  Block(id)
 }
 fn op(&mut self,op:Op){self.blocks[self.current.0].operations.push(op);}
 fn exit(&mut self,exit:Exit)->Result<()>{
  let block=&mut self.blocks[self.current.0];
  if block.exit.is_some(){return fail("nested native block already terminated");}
  block.exit=Some(exit);Ok(())
 }
 fn kind(&self,r:Reg)->Result<&ValueShape>{
  self.kinds.get(r.0).ok_or_else(||Error("missing typed nested register".into()))
 }
 fn expr(&mut self,expr:&Expr,expected:&ValueShape)->Result<Reg>{
  match expr{
   Expr::Group(inner)=>self.expr(inner,expected),
   Expr::Integer(n)=>match expected{
    ValueShape::I64=>{
     let dest=self.reg(expected.clone());
     self.op(Op::Const{dest,value:Value::I64(*n)});Ok(dest)
    }
    ValueShape::U64 if *n>=0=>{
     let dest=self.reg(expected.clone());
     self.op(Op::Const{dest,value:Value::U64(*n as u64)});Ok(dest)
    }
    _=>fail("integer literal does not match expected nested type"),
   },
   Expr::UnsignedInteger(n) if *expected==ValueShape::U64=>{
    let dest=self.reg(expected.clone());
    self.op(Op::Const{dest,value:Value::U64(*n)});Ok(dest)
   }
   Expr::Boolean(v) if *expected==ValueShape::Bool=>{
    let dest=self.reg(expected.clone());
    self.op(Op::Const{dest,value:Value::Bool(*v)});Ok(dest)
   }
   Expr::Variable(name)=>{
    let r=*self.locals.get(name).ok_or_else(||
     Error(format!("unknown nested native local {name}"))
    )?;
    if self.kind(r)?!=expected{
     return fail(format!("nested native local {name} has wrong type"));
    }
    Ok(r)
   }
   Expr::Call{callee,arguments}=>{
    let Expr::Variable(name)=callee.as_ref() else{
     return fail("nested native call needs a statically known function name");
    };
    if matches!(name.as_str(),"Some"|"None"|"Ok"|"Err"){
     let which=variant(name)?;
     let child=slot(expected,which)?;
     if child.is_some()!= (arguments.len()==1){
      return fail("nested native constructor payload arity mismatch");
     }
     let payload=match (child,arguments.as_slice()){
      (Some(child),[expr])=>Some(self.expr(expr,&child)?),
      (None,[])=>None,
      _=>return fail("invalid nested native constructor"),
     };
     let dest=self.reg(expected.clone());
     self.op(Op::Make{dest,variant:which,payload});
     return Ok(dest);
    }
    let sig=self.all.get(name).ok_or_else(||
     Error(format!("unknown nested native function {name}"))
    )?.clone();
    let result=sig.result.ok_or_else(||
     Error("unit native function cannot be used as an expression".into())
    )?;
    if &result!=expected||sig.parameters.len()!=arguments.len(){
     return fail(format!("nested native call type/arity mismatch: {name}"));
    }
    let args=arguments.iter().zip(&sig.parameters).map(|(e,k)|
     self.expr(e,k)
    ).collect::<Result<Vec<_>>>()?;
    let dest=self.reg(result);
    self.op(Op::Call{dest,name:name.clone(),args});
    Ok(dest)
   }
   _=>fail("unsupported dynamic nested expression in this native profile"),
  }
 }
 fn infer(&self,expr:&Expr)->Result<ValueShape>{
  match expr{
   Expr::Group(inner)=>self.infer(inner),
   Expr::Integer(_)=>Ok(ValueShape::I64),
   Expr::UnsignedInteger(_)=>Ok(ValueShape::U64),
   Expr::Boolean(_)=>Ok(ValueShape::Bool),
   Expr::Variable(name)=>{
    let r=self.locals.get(name).ok_or_else(||
     Error(format!("unknown nested native local {name}"))
    )?;
    Ok(self.kind(*r)?.clone())
   }
   Expr::Call{callee,..}=>{
    let Expr::Variable(name)=callee.as_ref() else{
     return fail("native nested indirect calls are unsupported");
    };
    self.all.get(name).and_then(|s|s.result.clone()).ok_or_else(||
     Error(format!("cannot infer nested constructor or unit function {name}"))
    )
   }
   _=>fail("cannot infer nested expression type; add explicit local type"),
  }
 }
 fn match_condition(&mut self,source:Reg,pattern:&Pattern)->Result<Option<Reg>>{
  let source_kind=self.kind(source)?.clone();
  match pattern{
   Pattern::Wildcard=>Ok(None),
   Pattern::Variant{name,..}=>{
    let which=variant(name)?;
    slot(&source_kind,which)?;
    let dest=self.reg(ValueShape::Bool);
    self.op(Op::Test{dest,source,variant:which});
    Ok(Some(dest))
   }
   Pattern::Bool(v) if source_kind==ValueShape::Bool=>{
    let probe=self.expr(&Expr::Boolean(*v),&source_kind)?;
    let dest=self.reg(ValueShape::Bool);
    self.op(Op::Equal{dest,left:source,right:probe});Ok(Some(dest))
   }
   Pattern::Integer(n) if source_kind==ValueShape::I64||
      (source_kind==ValueShape::U64&&*n>=0)=>{
    let probe=self.expr(&Expr::Integer(*n),&source_kind)?;
    let dest=self.reg(ValueShape::Bool);
    self.op(Op::Equal{dest,left:source,right:probe});Ok(Some(dest))
   }
   Pattern::UnsignedInteger(n) if source_kind==ValueShape::U64=>{
    let probe=self.expr(&Expr::UnsignedInteger(*n),&source_kind)?;
    let dest=self.reg(ValueShape::Bool);
    self.op(Op::Equal{dest,left:source,right:probe});Ok(Some(dest))
   }
   _=>fail("nested match pattern incompatible with scrutinee type"),
  }
 }
 fn match_statement(&mut self,scrutinee:&Expr,arms:&[MatchArm])->Result<()>{
  let source_kind=self.infer(scrutinee)?;
  let source=self.expr(scrutinee,&source_kind)?;
  if arms.is_empty(){return fail("nested native match requires arms");}
  let mut tags=HashSet::new();
  let mut bools=HashSet::new();
  let mut wildcard=false;
  for (i,arm) in arms.iter().enumerate(){
   match &arm.pattern{
    Pattern::Wildcard=>{
     if i+1!=arms.len(){return fail("nested wildcard must be final");}
     wildcard=true;
    }
    Pattern::Variant{name,binding}=>{
     let v=variant(name)?;
     let child=slot(&source_kind,v)?;
     if child.is_some()!=binding.is_some(){
      return fail("nested match binding arity mismatch");
     }
     if !tags.insert(v as u8){return fail("duplicate nested match variant");}
    }
    Pattern::Bool(b)=>{
     if source_kind!=ValueShape::Bool||!bools.insert(*b){
      return fail("invalid or duplicate nested bool pattern");
     }
    }
    Pattern::Integer(_)|Pattern::UnsignedInteger(_)=>{}
   }
  }
  let exhaustive=match source_kind{
   ValueShape::Option(_)|ValueShape::Result(_,_)=>tags.len()==2,
   ValueShape::Bool=>bools.len()==2,
   ValueShape::I64|ValueShape::U64=>false,
  };
  if !exhaustive&&!wildcard{
   return fail("nonexhaustive nested match requires final wildcard");
  }
  if exhaustive&&wildcard{
   return fail("unreachable nested wildcard after exhaustive match");
  }
  let original=self.locals.clone();
  let mut after=None;
  for arm in arms{
   let body_block=self.block();
   let alternative=match &arm.pattern{
    Pattern::Wildcard=>{
     self.exit(Exit::Jump(body_block))?;None
    }
    _=>{
     let cond=self.match_condition(source,&arm.pattern)?
      .ok_or_else(||Error("missing nested pattern condition".into()))?;
     let next=self.block();
     self.exit(Exit::Branch{condition:cond,yes:body_block,no:next})?;
     Some(next)
    }
   };
   self.current=body_block;
   self.locals=original.clone();
   if let Pattern::Variant{name,binding:Some(binding)}=&arm.pattern{
    let which=variant(name)?;
    let inner=slot(&source_kind,which)?.ok_or_else(||
     Error("nested variant has no bindable payload".into())
    )?;
    let dest=self.reg(inner);
    self.op(Op::Extract{dest,source,variant:which});
    if self.locals.insert(binding.clone(),dest).is_some(){
     return fail("nested match binding shadows an existing local");
    }
   }
   self.body(&arm.body)?;
   if self.blocks[self.current.0].exit.is_none(){
    return fail("nested native match arm must terminate");
   }
   after=alternative;
   if let Some(next)=after{self.current=next;}
  }
  if let Some(next)=after{
   self.current=next;self.exit(Exit::Trap)?;
  }
  self.locals=original;
  Ok(())
 }
 fn if_statement(&mut self,condition:&Expr,yes:&[Statement],no:&[Statement])
  ->Result<()>{
  let condition=self.expr(condition,&ValueShape::Bool)?;
  let y=self.block();let n=self.block();
  self.exit(Exit::Branch{condition,yes:y,no:n})?;
  let outer=self.locals.clone();
  self.current=y;self.locals=outer.clone();
  self.body(yes)?;
  let end_yes=self.current;
  let yes_open=self.blocks[end_yes.0].exit.is_none();
  let yes_locals=self.locals.clone();
  self.current=n;self.locals=outer.clone();
  self.body(no)?;
  let end_no=self.current;
  let no_open=self.blocks[end_no.0].exit.is_none();
  let no_locals=self.locals.clone();
  self.locals=outer.clone();
  if yes_open||no_open{
   let join=self.block();
   if yes_open{self.current=end_yes;self.exit(Exit::Jump(join))?;}
   if no_open{self.current=end_no;self.exit(Exit::Jump(join))?;}
   self.current=join;
   let mut names=outer.keys().cloned().collect::<Vec<_>>();
   names.sort();
   for name in names{
    let left=yes_locals.get(&name).copied().ok_or_else(||
     Error("missing live nested branch local".into())
    )?;
    let right=no_locals.get(&name).copied().ok_or_else(||
     Error("missing live nested branch local".into())
    )?;
    let chosen=match (yes_open,no_open){
     (true,false)=>left,(false,true)=>right,
     (true,true) if left==right=>left,
     (true,true)=>{
      let ty=self.kind(left)?.clone();
      if self.kind(right)?!=&ty{
       return fail("nested SSA join has incompatible local types");
      }
      let dest=self.reg(ty);
      self.op(Op::Phi{dest,sources:vec![(end_yes,left),(end_no,right)]});
      dest
     }
     (false,false)=>unreachable!(),
    };
    self.locals.insert(name,chosen);
   }
  }else{
   // No live successor: leave the current block terminated.
   self.current=end_no;
  }
  Ok(())
 }
 fn statement(&mut self,statement:&Statement)->Result<()>{
  match statement{
   Statement::Let{name,ty:Some(ty),value}=>{
    if self.locals.contains_key(name){
     return fail("nested native local shadows an existing binding");
    }
    let expected=shape(ty)?;
    let v=self.expr(value,&expected)?;
    self.locals.insert(name.clone(),v);Ok(())
   }
   Statement::Let{ty:None,..}=>fail("nested native local requires explicit type"),
   Statement::Expr(Expr::Binary{operator,left,right}) if operator=="="=>{
    let Expr::Variable(name)=left.as_ref() else{
     return fail("nested native assignment target must be a local");
    };
    let old=*self.locals.get(name).ok_or_else(||
     Error(format!("undeclared nested native assignment {name}"))
    )?;
    let expected=self.kind(old)?.clone();
    let new=self.expr(right,&expected)?;
    self.locals.insert(name.clone(),new);
    Ok(())
   }
   Statement::Expr(Expr::Call{callee,arguments})=>{
    let Expr::Variable(name)=callee.as_ref() else{
     return fail("nested native statement requires direct call");
    };
    let sig=self.all.get(name).ok_or_else(||
     Error(format!("unknown nested native call: {name}"))
    )?.clone();
    if arguments.len()!=sig.parameters.len(){
     return fail("nested native statement call arity mismatch");
    }
    let args=arguments.iter().zip(&sig.parameters).map(|(e,k)|
     self.expr(e,k)
    ).collect::<Result<Vec<_>>>()?;
    if let Some(result)=sig.result{
     let dest=self.reg(result);
     self.op(Op::Call{dest,name:name.clone(),args});
    }else{self.op(Op::CallUnit{name:name.clone(),args});}
    Ok(())
   }
   Statement::Return(Some(expr))=>{
    let expected=self.signature.result.clone().ok_or_else(||
     Error("unit nested function cannot return a value".into())
    )?;
    let reg=self.expr(expr,&expected)?;
    self.exit(Exit::Return(reg))
   }
   Statement::Return(None)=>{
    if self.signature.result.is_some(){
     return fail("nonunit nested function must return a value");
    }
    self.exit(Exit::ReturnUnit)
   }
   Statement::If{condition,then_body,else_body}=>
    self.if_statement(condition,then_body,else_body),
   Statement::Match{scrutinee,arms}=>self.match_statement(scrutinee,arms),
   _=>fail("unsupported statement in nested native profile"),
  }
 }
 fn body(&mut self,body:&[Statement])->Result<()>{
  for statement in body{
   if self.blocks[self.current.0].exit.is_some(){
    return fail("unreachable nested native statement");
   }
   self.statement(statement)?;
  }
  Ok(())
 }
}
pub fn lower(program:&Program)->Result<Vec<Function>>{
 let has_templates=program.items.iter().any(|item|matches!(item,
  Item::Function(f) if !f.type_params.is_empty()
 ));
 let expanded=if has_templates{
  Some(crate::monomorphize::specialize(program).map_err(|e|Error(e.0))?)
 }else{None};
 let program=expanded.as_ref().unwrap_or(program);
 let signatures=signature_table(program)?;
 let mut result=Vec::new();
 for item in &program.items{
  let Item::Function(f)=item else{unreachable!()};
  let signature=signatures.get(&f.name).expect("indexed signature").clone();
  let mut builder=Lower{
   name:f.name.clone(),signature:signature.clone(),all:&signatures,
   parameters:Vec::new(),kinds:Vec::new(),
   blocks:vec![BasicBlock{operations:Vec::new(),exit:None}],
   current:Block(0),locals:HashMap::new(),
  };
  for (p,ty) in f.params.iter().zip(&signature.parameters){
   let r=builder.reg(ty.clone());
   builder.parameters.push(r);
   if builder.locals.insert(p.name.clone(),r).is_some(){
    return fail("duplicate nested native parameter");
   }
  }
  builder.body(&f.body)?;
  if builder.blocks[builder.current.0].exit.is_none(){
   if signature.result.is_none(){
    builder.exit(Exit::ReturnUnit)?;
   }else{return fail("nested native function has missing return path");}
  }
  let lowered=Function{
   name:f.name.clone(),signature,
   parameters:builder.parameters,kinds:builder.kinds,blocks:builder.blocks,
  };
  verify(&lowered,&signatures)?;
  result.push(lowered);
 }
 Ok(result)
}
