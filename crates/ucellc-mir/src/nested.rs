//! Typed, bounded SSA CFG for dynamically constructed recursive sums.
//!
//! This is a separate opt-in native profile, preserving the old shallow
//! tagged ABI. Every register carries an exact ValueShape. Extraction
//! is always checked at the native instruction before reading payloads.
//! The synchronous source profile supports typed locals, scalar
//! arithmetic, loops, match and private Actor state captures at every
//! return. Captured fields form a private multi-value native ABI;
//! async continuations, ownership and cross-CodeImage ABI are separate.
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
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Binary{
 Add,Subtract,Multiply,Divide,Remainder,
 Less,LessEqual,Greater,GreaterEqual,NotEqual,
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Unary{Neg,Not}
#[derive(Clone,Debug,PartialEq,Eq)]
pub enum Op{
 Const{dest:Reg,value:Value},
 Make{dest:Reg,variant:SumVariant,payload:Option<Reg>},
 Test{dest:Reg,source:Reg,variant:SumVariant},
 Extract{dest:Reg,source:Reg,variant:SumVariant},
 Equal{dest:Reg,left:Reg,right:Reg},
 Binary{dest:Reg,op:Binary,left:Reg,right:Reg},
 Unary{dest:Reg,op:Unary,value:Reg},
 Call{dest:Reg,name:String,args:Vec<Reg>},
 CallUnit{name:String,args:Vec<Reg>},
 Phi{dest:Reg,sources:Vec<(Block,Reg)>},
}
#[derive(Clone,Debug,PartialEq,Eq)]
pub enum Exit{
 Return(Reg),ReturnUnit,
 /// Captures the reply and every live Actor state-field register at
 /// the same return point, for one native execution and staged commit.
 ReturnCaptured{reply:Option<Reg>,values:Vec<Reg>},
 Jump(Block),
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
 /// Private native ABI outputs in stable state-field ID order.
 pub captures:Vec<ValueShape>,
 /// Actor-only profile: status-bearing private LLVM result, optional
 /// state captures, and a per-invocation basic-block execution budget.
 pub recoverable:bool,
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
  if matches!(f.name.as_str(),"Some"|"None"|"Ok"|"Err"){
   return fail("nested native constructors are reserved function names");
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
struct LoopFrame{
 header:Block,after:Block,
 header_phis:Vec<(String,Reg)>,
 continue_edges:Vec<(Block,HashMap<String,Reg>)>,
 break_edges:Vec<(Block,HashMap<String,Reg>)>,
}
struct Lower<'a>{
 name:String,signature:Signature,all:&'a HashMap<String,Signature>,
 kinds:Vec<ValueShape>,parameters:Vec<Reg>,
 blocks:Vec<BasicBlock>,current:Block,locals:HashMap<String,Reg>,
 loops:Vec<LoopFrame>,capture_names:Vec<String>,recoverable:bool,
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
   Expr::Unary{operator,operand}=>{
    let op=match operator.as_str(){
     "-" if *expected==ValueShape::I64=>Unary::Neg,
     "!" if *expected==ValueShape::Bool=>Unary::Not,
     _=>return fail("invalid nested unary operation or expected type"),
    };
    let value=self.expr(operand,expected)?;
    let dest=self.reg(expected.clone());
    self.op(Op::Unary{dest,op,value});
    Ok(dest)
   }
   Expr::Binary{operator,left,right} if operator=="&&"||operator=="||"=>{
    if *expected!=ValueShape::Bool{
     return fail("boolean short circuit requires bool result");
    }
    let lhs=self.expr(left,&ValueShape::Bool)?;
    let evaluate=self.block();let skip=self.block();
    let (yes,no)=if operator=="&&"{(evaluate,skip)}else{(skip,evaluate)};
    self.exit(Exit::Branch{condition:lhs,yes,no})?;
    self.current=skip;
    let skipped=self.reg(ValueShape::Bool);
    self.op(Op::Const{dest:skipped,value:Value::Bool(operator=="||")});
    let skip_end=self.current;
    self.current=evaluate;
    let rhs=self.expr(right,&ValueShape::Bool)?;
    let eval_end=self.current;
    let join=self.block();
    self.current=skip_end;self.exit(Exit::Jump(join))?;
    self.current=eval_end;self.exit(Exit::Jump(join))?;
    self.current=join;
    let dest=self.reg(ValueShape::Bool);
    self.op(Op::Phi{dest,sources:vec![(skip_end,skipped),(eval_end,rhs)]});
    Ok(dest)
   }
   Expr::Binary{operator,left,right}=>{
    let (opcode,operand_kind)=match operator.as_str(){
     "+"|"-"|"*"|"/"|"%"=>{
      if !matches!(expected,ValueShape::I64|ValueShape::U64){
       return fail("nested arithmetic requires integer return kind");
      }
      (match operator.as_str(){
       "+"=>Binary::Add,"-"=>Binary::Subtract,
       "*"=>Binary::Multiply,"/"=>Binary::Divide,
       _=>Binary::Remainder
      },expected.clone())
     }
     "=="|"!="|"<"|"<="|">"|">="=>{
      if *expected!=ValueShape::Bool{
       return fail("nested comparison must return bool");
      }
      let left_kind=self.infer(left).ok();
      let right_kind=self.infer(right).ok();
      let kind=if Self::positive_literal(left){
       right_kind.or(left_kind)
      }else{left_kind.or(right_kind)}
       .ok_or_else(||Error("cannot infer nested comparison operands".into()))?;
      if !matches!(kind,ValueShape::I64|ValueShape::U64|ValueShape::Bool){
       return fail("nested comparison operands must be scalar");
      }
      if !matches!(operator.as_str(),"=="|"!=")&&kind==ValueShape::Bool{
       return fail("nested ordered comparison requires integer operands");
      }
      (match operator.as_str(){
       "=="=>Binary::NotEqual, // rewritten below as explicit Equal
       "!="=>Binary::NotEqual,
       "<"=>Binary::Less,"<="=>Binary::LessEqual,
       ">"=>Binary::Greater,_=>Binary::GreaterEqual,
      },kind)
     }
     _=>return fail("unsupported nested binary operator"),
    };
    let lhs=self.expr(left,&operand_kind)?;
    let rhs=self.expr(right,&operand_kind)?;
    let dest=self.reg(expected.clone());
    if operator=="=="{
     self.op(Op::Equal{dest,left:lhs,right:rhs});
    }else{
     self.op(Op::Binary{dest,op:opcode,left:lhs,right:rhs});
    }
    Ok(dest)
   }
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
 fn positive_literal(expr:&Expr)->bool{
  match expr{
   Expr::Integer(n)=>*n>=0,
   Expr::Group(inner)=>Self::positive_literal(inner),
   _=>false,
  }
 }
 /// Infer the concrete operand family without silently converting
 /// a variable's i64 into u64. Only nonnegative literal constants
 /// may accept the other operand's u64 type.
 fn numeric_kind(&self,left:&Expr,right:&Expr)->Result<ValueShape>{
  let left_kind=self.infer(left);
  let right_kind=self.infer(right);
  let chosen=if Self::positive_literal(left){
   right_kind.or(left_kind)
  }else{left_kind.or(right_kind)}?;
  if !matches!(chosen,ValueShape::I64|ValueShape::U64){
   return fail("numeric expression requires signed/unsigned integer");
  }
  Ok(chosen)
 }
 fn infer(&self,expr:&Expr)->Result<ValueShape>{
  match expr{
   Expr::Group(inner)=>self.infer(inner),
   Expr::Unary{operator,operand}=>match operator.as_str(){
    "!"=>Ok(ValueShape::Bool),
    "-"=>self.infer(operand),
    _=>fail("cannot infer nested unary expression"),
   },
   Expr::Binary{operator,left,right}=>match operator.as_str(){
    "=="|"!="|"<"|"<="|">"|">="|"&&"|"||"=>
     Ok(ValueShape::Bool),
    "+"|"-"|"*"|"/"|"%"=>
     self.numeric_kind(left,right),
    _=>fail("cannot infer nested binary expression type"),
   },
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
  let mut integers=HashSet::new();
  let mut wide_integers=HashSet::new();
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
    Pattern::Integer(n)=>{
     if !matches!(&source_kind,ValueShape::I64|ValueShape::U64)||
       matches!(&source_kind,ValueShape::U64)&&*n<0||
       !integers.insert(*n)||
       matches!(&source_kind,ValueShape::U64)&&
        wide_integers.contains(&(*n as u64)){
      return fail("invalid or duplicate nested signed integer pattern");
     }
    }
    Pattern::UnsignedInteger(n)=>{
     if source_kind!=ValueShape::U64||!wide_integers.insert(*n)||
       *n<=i64::MAX as u64&&integers.contains(&(*n as i64)){
      return fail("invalid or duplicate nested unsigned integer pattern");
     }
    }
   }
  }
  let exhaustive=match &source_kind{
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
 /// Loop-carried SSA values: the header owns one Phi for every local
 /// visible before the loop. All ordinary and explicit continue edges
 /// feed that Phi; normal condition-false and break edges merge at the
 /// after-loop block. Each edge uses its own actual CFG predecessor.
 fn while_statement(&mut self,condition:&Expr,body:&[Statement])->Result<()>{
  let preheader=self.current;
  let outer=self.locals.clone();
  let header=self.block();
  self.exit(Exit::Jump(header))?;
  self.current=header;
  let mut names=outer.keys().cloned().collect::<Vec<_>>();
  names.sort();
  let mut header_phis=Vec::new();
  for name in &names{
   let prior=outer[name];
   let dest=self.reg(self.kind(prior)?.clone());
   self.op(Op::Phi{dest,sources:vec![(preheader,prior)]});
   self.locals.insert(name.clone(),dest);
   header_phis.push((name.clone(),dest));
  }
  let cond=self.expr(condition,&ValueShape::Bool)?;
  let body_start=self.block();
  let after=self.block();
  self.exit(Exit::Branch{condition:cond,yes:body_start,no:after})?;
  let condition_end=self.current;
  let header_locals=self.locals.clone();
  self.loops.push(LoopFrame{
   header,after,header_phis,
   continue_edges:Vec::new(),break_edges:Vec::new(),
  });
  self.current=body_start;
  self.locals=header_locals.clone();
  self.body(body)?;
  if self.blocks[self.current.0].exit.is_none(){
   let tail=self.current;
   let values=self.locals.clone();
   self.exit(Exit::Jump(header))?;
   self.loops.last_mut().expect("nested loop stack")
    .continue_edges.push((tail,values));
  }
  let frame=self.loops.pop().expect("balanced nested while lowering");
  for (name,dest) in &frame.header_phis{
   let phi=self.blocks[header.0].operations.iter_mut()
    .find(|op|matches!(op,Op::Phi{dest:r,..} if *r==*dest))
    .expect("loop header Phi exists");
   let Op::Phi{sources,..}=phi else{unreachable!()};
   for (edge,locals) in &frame.continue_edges{
    sources.push((*edge,*locals.get(name)
     .expect("loop continue retains all incoming locals")));
   }
  }
  self.current=after;
  self.locals=header_locals.clone();
  let mut exits=vec![(condition_end,header_locals)];
  exits.extend(frame.break_edges);
  for name in names{
   let sources=exits.iter().map(|(edge,locals)|{
    (*edge,*locals.get(&name).expect("loop exit contains outer local"))
   }).collect::<Vec<_>>();
   let first=sources[0].1;
   let dest=if sources.len()==1{
    first
   }else{
    let kind=self.kind(first)?.clone();
    if sources.iter().any(|(_,r)|self.kind(*r).ok()!=Some(&kind)){
     return fail("loop exit has incompatible nested local types");
    }
    let dest=self.reg(kind);
    self.op(Op::Phi{dest,sources});
    dest
   };
   self.locals.insert(name,dest);
  }
  Ok(())
 }
 fn ret(&mut self,reply:Option<Reg>)->Result<()>{
  if !self.recoverable{
   return self.exit(match reply{
    Some(r)=>Exit::Return(r),None=>Exit::ReturnUnit
   });
  }
  let mut values=Vec::with_capacity(self.capture_names.len());
  for name in &self.capture_names{
   values.push(*self.locals.get(name).ok_or_else(||
    Error(format!("missing live Actor state register {name}"))
   )?);
  }
  self.exit(Exit::ReturnCaptured{reply,values})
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
   Statement::Expr(Expr::Binary{operator,left,right})
      if matches!(operator.as_str(),"="|"+="|"-="|"*="|"/=")=>{
    let Expr::Variable(name)=left.as_ref() else{
     return fail("nested native assignment target must be a local");
    };
    let old=*self.locals.get(name).ok_or_else(||
     Error(format!("undeclared nested native assignment {name}"))
    )?;
    let expected=self.kind(old)?.clone();
    let rhs=self.expr(right,&expected)?;
    let updated=if operator=="="{rhs}else{
     if !matches!(expected,ValueShape::I64|ValueShape::U64){
      return fail("nested compound assignment requires integer local");
     }
     let opcode=match operator.as_str(){
      "+="=>Binary::Add,"-="=>Binary::Subtract,
      "*="=>Binary::Multiply,"/="=>Binary::Divide,
      _=>unreachable!(),
     };
     let dest=self.reg(expected);
     self.op(Op::Binary{dest,op:opcode,left:old,right:rhs});
     dest
    };
    self.locals.insert(name.clone(),updated);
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
    self.ret(Some(reg))
   }
   Statement::Return(None)=>{
    if self.signature.result.is_some(){
     return fail("nonunit nested function must return a value");
    }
    self.ret(None)
   }
   Statement::If{condition,then_body,else_body}=>
    self.if_statement(condition,then_body,else_body),
   Statement::Match{scrutinee,arms}=>self.match_statement(scrutinee,arms),
   Statement::While{condition,body}=>self.while_statement(condition,body),
   Statement::Break=>{
    let after=self.loops.last().map(|frame|frame.after).ok_or_else(||
     Error("break outside nested while".into())
    )?;
    let edge=self.current;
    let values=self.locals.clone();
    self.exit(Exit::Jump(after))?;
    self.loops.last_mut().expect("checked while")
     .break_edges.push((edge,values));
    Ok(())
   }
   Statement::Continue=>{
    let header=self.loops.last().map(|frame|frame.header).ok_or_else(||
     Error("continue outside nested while".into())
    )?;
    let edge=self.current;
    let values=self.locals.clone();
    self.exit(Exit::Jump(header))?;
    self.loops.last_mut().expect("checked while")
     .continue_edges.push((edge,values));
    Ok(())
   }
   Statement::Block(statements)=>{
    let outer=self.locals.clone();
    self.body(statements)?;
    let inner=self.locals.clone();
    self.locals=outer.clone();
    for name in outer.keys(){
     if let Some(value)=inner.get(name){
      self.locals.insert(name.clone(),*value);
     }
    }
    Ok(())
   }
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
/// Enforce closed-world signatures, typed SSA, reachability and
/// predecessor-edge dominance. Extract is a CHECKED operation: native
/// code must trap if the requested tag is not active before reading
/// payloads, so static must-tag reasoning is not required for safety.
pub fn verify(function:&Function,all:&HashMap<String,Signature>)->Result<()>{
 if all.get(&function.name)!=Some(&function.signature){
  return fail("nested native function signature differs from symbol table");
 }
 const MAX_BLOCKS:usize=4096;
 const MAX_REGS:usize=16384;
 const MAX_OPS:usize=65536;
 let len=function.blocks.len();
 if len==0||len>MAX_BLOCKS||function.kinds.len()>MAX_REGS{
  return fail("invalid nested native MIR size");
 }
 let mut count=0usize;
 for block in &function.blocks{
  count=count.checked_add(block.operations.len())
   .ok_or_else(||Error("nested MIR instruction overflow".into()))?;
  if count>MAX_OPS{return fail("nested MIR instruction budget exceeded");}
 }
 if function.parameters.len()!=function.signature.parameters.len(){
  return fail("nested function parameter count mismatch");
 }
 let kind=|r:Reg|function.kinds.get(r.0).ok_or_else(||
  Error(format!("nested register {} out of bounds",r.0))
 );
 let mut preds=vec![Vec::<usize>::new();len];
 let mut successors=vec![Vec::<usize>::new();len];
 for (i,block) in function.blocks.iter().enumerate(){
  let exit=block.exit.as_ref().ok_or_else(||
   Error("unterminated nested native block".into())
  )?;
  let targets=match exit{
   Exit::Return(_)|Exit::ReturnUnit|Exit::ReturnCaptured{..}|Exit::Trap=>vec![],
   Exit::Jump(b)=>vec![b.0],
   Exit::Branch{yes,no,..}=>{
    if yes==no{return fail("nested branch targets must be distinct");}
    vec![yes.0,no.0]
   }
  };
  for j in targets{
   if j>=len{return fail("nested branch target out of bounds");}
   successors[i].push(j);preds[j].push(i);
  }
 }
 let mut reachable=vec![false;len];
 let mut work=vec![0usize];reachable[0]=true;
 while let Some(i)=work.pop(){
  for &j in &successors[i]{
   if !reachable[j]{reachable[j]=true;work.push(j);}
  }
 }
 if reachable.iter().any(|b|!*b){
  return fail("unreachable nested native basic block");
 }
 // All parameter registers are definitions in the entry block;
 // no instruction is permitted to redefine them.
 let mut definitions=vec![None::<(usize,Option<usize>)>;function.kinds.len()];
 for (index,(&reg,expected)) in function.parameters.iter()
  .zip(&function.signature.parameters).enumerate(){
  if reg.0!=index||kind(reg)?!=expected{
   return fail("nested function parameter order or type mismatch");
  }
  definitions[reg.0]=Some((0,None));
 }
 for (i,block) in function.blocks.iter().enumerate(){
  let mut seen_non_phi=false;
  for (pos,op) in block.operations.iter().enumerate(){
   if matches!(op,Op::Phi{..}){
    if seen_non_phi{return fail("nested SSA phi must precede ordinary operations");}
   }else{seen_non_phi=true;}
   let dest=match op{
    Op::Const{dest,..}|Op::Make{dest,..}|Op::Test{dest,..}|
    Op::Extract{dest,..}|Op::Equal{dest,..}|
    Op::Binary{dest,..}|Op::Unary{dest,..}|
    Op::Call{dest,..}|Op::Phi{dest,..}=>Some(*dest),
    Op::CallUnit{..}=>None,
   };
   if let Some(r)=dest{
    let entry=definitions.get_mut(r.0).ok_or_else(||
     Error("nested SSA definition destination out of range".into())
    )?;
    if entry.is_some(){return fail("nested SSA register defined multiple times");}
    *entry=Some((i,Some(pos)));
   }
  }
 }
 if definitions.iter().any(|d|d.is_none()){
  return fail("nested SSA register has no definition");
 }
 // Standard iterative dominance. Source CFG uses no arbitrary goto,
 // but this also verifies externally built MIR containing backedges.
 let mut dom=vec![vec![true;len];len];
 dom[0]=vec![false;len];dom[0][0]=true;
 let mut changed=true;
 while changed{
  changed=false;
  for i in 1..len{
   let first=*preds[i].first().ok_or_else(||
    Error("reachable nested block is missing predecessors".into())
   )?;
   let mut next=dom[first].clone();
   for &p in &preds[i][1..]{
    for (a,b) in next.iter_mut().zip(&dom[p]){*a &= *b;}
   }
   next[i]=true;
   if next!=dom[i]{dom[i]=next;changed=true;}
  }
 }
 let check_use=|r:Reg,block:usize,pos:Option<usize>|->Result<()>{
  let (where_defined,at)=definitions.get(r.0).and_then(|d|*d)
   .ok_or_else(||Error("nested SSA use has no definition".into()))?;
  if !dom[block][where_defined]{
   return fail("nested SSA use not dominated by definition");
  }
  if where_defined==block&&at.is_some_and(|p|
   pos.is_some_and(|limit|p>=limit)
  ){
   return fail("nested SSA use precedes same-block definition");
  }
  Ok(())
 };
 for (i,block) in function.blocks.iter().enumerate(){
  for (pos,op) in block.operations.iter().enumerate(){
   let mut used=Vec::new();
   match op{
    Op::Const{dest,value}=>{
     let expected=kind(*dest)?;
     if !matches!(value,Value::I64(_)|Value::U64(_)|Value::Bool(_))||
        expected.encode(value).is_err(){
      return fail("nested constant has wrong scalar register type");
     }
    }
    Op::Make{dest,variant,payload}=>{
     let child=slot(kind(*dest)?,*variant)?;
     if child.is_some()!=payload.is_some(){
      return fail("nested constructor payload arity mismatch");
     }
     if let (Some(child),Some(reg))=(child,payload){
      if kind(*reg)?!=&child{return fail("nested constructor payload type mismatch");}
      used.push(*reg);
     }
    }
    Op::Test{dest,source,variant}=>{
     if kind(*dest)?!=&ValueShape::Bool{
      return fail("nested tag test must return bool");
     }
     slot(kind(*source)?,*variant)?;
     used.push(*source);
    }
    Op::Extract{dest,source,variant}=>{
     let expected=slot(kind(*source)?,*variant)?.ok_or_else(||
      Error("nested extraction requires a payload-bearing variant".into())
     )?;
     if kind(*dest)?!=&expected{return fail("nested extraction type mismatch");}
     used.push(*source);
    }
    Op::Equal{dest,left,right}=>{
     if kind(*dest)?!=&ValueShape::Bool||kind(*left)?!=kind(*right)?||
       !matches!(kind(*left)?,ValueShape::I64|ValueShape::U64|ValueShape::Bool){
      return fail("nested equality requires matching scalar types");
     }
     used.extend([*left,*right]);
    }
    Op::Binary{dest,op,left,right}=>{
     let lhs=kind(*left)?;
     let rhs=kind(*right)?;
     if lhs!=rhs{return fail("nested binary arguments have different types");}
     let result=kind(*dest)?;
     match op{
      Binary::Add|Binary::Subtract|Binary::Multiply|
      Binary::Divide|Binary::Remainder=>{
       if !matches!(lhs,ValueShape::I64|ValueShape::U64)||result!=lhs{
        return fail("nested arithmetic must preserve integer type");
       }
      }
      Binary::Less|Binary::LessEqual|Binary::Greater|Binary::GreaterEqual=>{
       if !matches!(lhs,ValueShape::I64|ValueShape::U64)||
          result!=&ValueShape::Bool{
        return fail("nested ordering requires same-type integer operands");
       }
      }
      Binary::NotEqual=>{
       if !matches!(lhs,ValueShape::I64|ValueShape::U64|ValueShape::Bool)||
          result!=&ValueShape::Bool{
        return fail("nested inequality requires same-type scalars");
       }
      }
     }
     used.extend([*left,*right]);
    }
    Op::Unary{dest,op,value}=>{
     let input=kind(*value)?;
     let output=kind(*dest)?;
     match op{
      Unary::Neg if input==&ValueShape::I64&&output==input=>{},
      Unary::Not if input==&ValueShape::Bool&&output==input=>{},
      _=>return fail("invalid nested unary operation types"),
     }
     used.push(*value);
    }
    Op::Call{name,args,..}|Op::CallUnit{name,args}=>{
     let sig=all.get(name).ok_or_else(||
      Error("unknown nested call signature".into())
     )?;
     if args.len()!=sig.parameters.len(){
      return fail("nested call argument count mismatch");
     }
     match op{
      Op::Call{dest,..} if sig.result.as_ref()!=Some(kind(*dest)?)=>
       return fail("nested call return type mismatch"),
      Op::CallUnit{..} if sig.result.is_some()=>
       return fail("nested unit call has a value return"),
      _=>{}
     }
     for (&arg,expected) in args.iter().zip(&sig.parameters){
      if kind(arg)?!=expected{
       return fail("nested call argument type mismatch");
      }
      used.push(arg);
     }
    }
    Op::Phi{dest,sources}=>{
     let mut received=HashSet::new();
     if sources.len()!=preds[i].len()||sources.is_empty(){
      return fail("nested phi must cover each predecessor exactly once");
     }
     for &(predecessor,value) in sources{
      if !preds[i].contains(&predecessor.0)||
         !received.insert(predecessor.0){
       return fail("nested phi incoming predecessor mismatch");
      }
      if kind(value)?!=kind(*dest)?{
       return fail("nested phi incoming type mismatch");
      }
      check_use(value,predecessor.0,None)?;
     }
    }
   }
   for reg in used{check_use(reg,i,Some(pos))?;}
  }
  match block.exit.as_ref().expect("checked terminator"){
   Exit::Return(r)=>{
    if function.recoverable||!function.captures.is_empty()||
       function.signature.result.as_ref()!=Some(kind(*r)?){
     return fail("nested function return kind mismatch");
    }
    check_use(*r,i,None)?;
   }
   Exit::ReturnUnit=>{
    if function.signature.result.is_some()||function.recoverable||
       !function.captures.is_empty(){
     return fail("invalid uncaptured unit return");
    }
   }
   Exit::ReturnCaptured{reply,values}=>{
    if !function.recoverable||
       values.len()!=function.captures.len()||
       reply.as_ref().map(|r|kind(*r)).transpose()?!=
        function.signature.result.as_ref(){
     return fail("native Actor captured return signature mismatch");
    }
    if let Some(r)=reply{check_use(*r,i,None)?;}
    for (r,expected) in values.iter().zip(&function.captures){
     if kind(*r)?!=expected{
      return fail("native Actor state capture kind mismatch");
     }
     check_use(*r,i,None)?;
    }
   }
   Exit::Branch{condition,..}=>{
    if kind(*condition)?!=&ValueShape::Bool{
     return fail("nested branch condition must be bool");
    }
    check_use(*condition,i,None)?;
   }
   Exit::Jump(_)|Exit::Trap=>{}
  }
 }
 Ok(())
}
pub fn lower(program:&Program)->Result<Vec<Function>>{
 lower_with_captures(program,&HashMap::new())
}
/// Compile a synchronous, pure Actor Handler with one private native
/// multi-result ABI. Capture names must be actual parameter bindings
/// (no stack pointers or arbitrary locals may escape).
pub fn lower_with_captures(
 program:&Program,captures:&HashMap<String,Vec<String>>
)->Result<Vec<Function>>{
 let has_templates=program.items.iter().any(|item|matches!(item,
  Item::Function(f) if !f.type_params.is_empty()
 ));
 let expanded=if has_templates{
  Some(crate::monomorphize::specialize(program).map_err(|e|Error(e.0))?)
 }else{None};
 let program=expanded.as_ref().unwrap_or(program);
 let signatures=signature_table(program)?;
 for name in captures.keys(){
  if !signatures.contains_key(name){
   return fail(format!("capture table names unknown native function {name}"));
  }
 }
 let mut result=Vec::new();
 for item in &program.items{
  let Item::Function(f)=item else{unreachable!()};
  let signature=signatures.get(&f.name).expect("indexed signature").clone();
  let recoverable=captures.contains_key(&f.name);
  let capture_names=captures.get(&f.name).cloned().unwrap_or_default();
  if capture_names.len()>64{
   return fail("Actor return captures exceed 64 state fields");
  }
  let mut seen=HashSet::new();
  let mut captured=Vec::new();
  for name in &capture_names{
   if !seen.insert(name){
    return fail("duplicate Actor state capture name");
   }
   let param=f.params.iter().find(|p|p.name==*name)
    .ok_or_else(||Error(format!("Actor state capture is not a parameter: {name}")))?;
   captured.push(shape(&param.ty)?);
  }
  let mut builder=Lower{
   name:f.name.clone(),signature:signature.clone(),all:&signatures,
   parameters:Vec::new(),kinds:Vec::new(),
   blocks:vec![BasicBlock{operations:Vec::new(),exit:None}],
   current:Block(0),locals:HashMap::new(),loops:Vec::new(),
   capture_names,recoverable,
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
    builder.ret(None)?;
   }else{return fail("nested native function has missing return path");}
  }
  let lowered=Function{
   name:f.name.clone(),signature,
   parameters:builder.parameters,kinds:builder.kinds,blocks:builder.blocks,
   captures:captured,recoverable,
  };
  verify(&lowered,&signatures)?;
  result.push(lowered);
 }
 Ok(result)
}

#[cfg(test)]
mod tests{
 use super::*;
 use ucellc_parser::parse;
 fn symbols(functions:&[Function])->HashMap<String,Signature>{
  functions.iter().map(|f|(f.name.clone(),f.signature.clone())).collect()
 }
 #[test]
 fn captured_actor_state_return_uses_live_ssa_versions_on_each_branch(){
  let program=parse(
   "fn save(current:Option<Result<u64,bool>>,active:bool,     next:Option<Result<u64,bool>>)->Option<Result<u64,bool>>{     current=next; if active {return current;}     else{return Some(Err(false));}}"
  ).unwrap();
  let captures=HashMap::from([(
   "save".to_owned(),vec!["current".to_owned(),"active".to_owned()]
  )]);
  let f=lower_with_captures(&program,&captures).unwrap()
   .into_iter().next().unwrap();
  assert_eq!(f.captures,vec![
   ValueShape::Option(Box::new(ValueShape::Result(
    Box::new(ValueShape::U64),Box::new(ValueShape::Bool)
   ))),
   ValueShape::Bool
  ]);
  let captured=f.blocks.iter().filter_map(|block|match &block.exit{
   Some(Exit::ReturnCaptured{reply,values})=>Some((reply,values)),
   _=>None,
  }).collect::<Vec<_>>();
  assert_eq!(captured.len(),2);
  assert!(captured.iter().all(|(reply,values)|
   reply.is_some()&&values.len()==2
  ));
  assert!(captured.iter().all(|(_,values)|values[0]!=f.parameters[0]));
  let table=HashMap::from([(f.name.clone(),f.signature.clone())]);
  verify(&f,&table).unwrap();
 }
 #[test]
 fn forged_actor_capture_returns_are_rejected(){
  let program=parse(
   "fn update(value:Option<u64>)->Option<u64>{return value;}"
  ).unwrap();
  let captures=HashMap::from([(
   "update".into(),vec!["value".into()]
  )]);
  let f=lower_with_captures(&program,&captures).unwrap().remove(0);
  let table=HashMap::from([(f.name.clone(),f.signature.clone())]);
  let mut corrupted=f.clone();
  for block in &mut corrupted.blocks{
   if let Some(Exit::ReturnCaptured{values,..})=&mut block.exit{
    values.clear();
   }
  }
  assert!(verify(&corrupted,&table).is_err());
  let mut corrupted=f.clone();
  corrupted.captures[0]=ValueShape::Bool;
  assert!(verify(&corrupted,&table).is_err());
  let mut corrupted=f.clone();
  for block in &mut corrupted.blocks{
   if let Some(Exit::ReturnCaptured{values,..})=&mut block.exit{
    values[0]=Reg(usize::MAX);
   }
  }
  assert!(verify(&corrupted,&table).is_err());
  let duplicate=HashMap::from([(
   "update".into(),vec!["value".into(),"value".into()]
  )]);
  assert!(lower_with_captures(&program,&duplicate).is_err());
  let missing=HashMap::from([(
   "update".into(),vec!["undeclared".into()]
  )]);
  assert!(lower_with_captures(&program,&missing).is_err());
  let unknown=HashMap::from([(
   "nonexistent".into(),vec!["value".into()]
  )]);
  assert!(lower_with_captures(&program,&unknown).is_err());
 }
 #[test]
 fn recursive_constructor_pattern_and_cross_function_call_lower_to_typed_ssa(){
  let source=r#"
   fn choose(v:Option<Result<u64,bool>>)->Option<Result<u64,bool>>{
    match v{
     Some(inner)=>{
      match inner{
       Ok(number)=>{return Some(Ok(number));},
       Err(reason)=>{return Some(Err(reason));}
      }
     },
     None=>{return None();}
    }
   }
   fn main()->Option<Result<u64,bool>>{
    let value:Option<Result<u64,bool>>=Some(Ok(18446744073709551615));
    return choose(value);
   }
  "#;
  let lowered=lower(&parse(source).unwrap()).unwrap();
  let signatures=symbols(&lowered);
  for f in &lowered{verify(f,&signatures).unwrap();}
  let choose=lowered.iter().find(|f|f.name=="choose").unwrap();
  assert_eq!(choose.signature.parameters[0],choose.signature.result.clone().unwrap());
  assert!(choose.blocks.iter().flat_map(|b|b.operations.iter())
   .any(|o|matches!(o,Op::Extract{..})));
  let main=lowered.iter().find(|f|f.name=="main").unwrap();
  assert!(main.blocks.iter().flat_map(|b|b.operations.iter())
   .any(|o|matches!(o,Op::Call{name,..} if name=="choose")));
  assert!(main.blocks.iter().flat_map(|b|b.operations.iter())
   .any(|o|matches!(o,Op::Make{..})));
 }
 #[test]
 fn if_merge_creates_real_phi_for_recursive_sum_registers(){
  let source=r#"
   fn select(flag:bool)->Option<Result<u64,bool>>{
    let value:Option<Result<u64,bool>>=None();
    if flag{
     value=Some(Ok(7));
    }else{
     value=Some(Err(true));
    }
    return value;
   }
   fn main()->Option<Result<u64,bool>>{return select(true);}
  "#;
  let lowered=lower(&parse(source).unwrap()).unwrap();
  let select=lowered.iter().find(|f|f.name=="select").unwrap();
  let phi=select.blocks.iter().flat_map(|b|b.operations.iter())
   .find_map(|o|match o{Op::Phi{dest,sources}=>Some((*dest,sources)),_=>None})
   .expect("nested sum needs a real typed phi");
  assert_eq!(phi.1.len(),2);
  assert_eq!(select.kinds[phi.0.0],
   ValueShape::Option(Box::new(ValueShape::Result(
    Box::new(ValueShape::U64),Box::new(ValueShape::Bool)
   ))));
  verify(select,&symbols(&lowered)).unwrap();
 }
 #[test]
 fn checked_math_and_short_circuit_bool_lower_to_typed_ssa(){
  let src=r#"
   fn evaluate(x:i64,y:i64)->Option<Result<i64,bool>>{
    let total:i64=x+y*2;
    if total>=0 && !(x==y){
     return Some(Ok(total/2));
    }else{
     return Some(Err(false));
    }
   }
   fn main()->Option<Result<i64,bool>>{return evaluate(9,1);}
  "#;
  let functions=lower(&parse(src).unwrap()).unwrap();
  let evaluate=functions.iter().find(|f|f.name=="evaluate").unwrap();
  let ops=evaluate.blocks.iter().flat_map(|b|b.operations.iter())
   .collect::<Vec<_>>();
  assert!(ops.iter().any(|o|matches!(o,Op::Binary{op:Binary::Multiply,..})));
  assert!(ops.iter().any(|o|matches!(o,Op::Binary{op:Binary::Add,..})));
  assert!(ops.iter().any(|o|matches!(o,Op::Binary{op:Binary::GreaterEqual,..})));
  assert!(ops.iter().any(|o|matches!(o,Op::Binary{op:Binary::Divide,..})));
  assert!(ops.iter().any(|o|matches!(o,Op::Unary{op:Unary::Not,..})));
  assert!(ops.iter().any(|o|matches!(o,Op::Phi{..})));
  verify(evaluate,&symbols(&functions)).unwrap();
 }
 #[test]
 fn nested_while_break_continue_keep_loop_carried_scalar_and_sum_versions(){
  let src=r#"
   fn iterate(limit:u64)->Option<Result<u64,bool>>{
    let counter:u64=0;
    let value:Option<Result<u64,bool>>=None();
    while counter<limit{
     counter+=1;
     if counter==2{continue;}
     value=Some(Ok(counter));
     if counter==5{break;}
    }
    return value;
   }
   fn main()->Option<Result<u64,bool>>{return iterate(9);}
  "#;
  let functions=lower(&parse(src).unwrap()).unwrap();
  let func=functions.iter().find(|f|f.name=="iterate").unwrap();
  let phis=func.blocks.iter().flat_map(|b|b.operations.iter())
   .filter(|op|matches!(op,Op::Phi{..})).count();
  assert!(phis>=4,"loop header/exit must merge scalar and sum versions");
  assert!(func.blocks.iter().flat_map(|b|b.operations.iter()).any(|op|
   matches!(op,Op::Binary{op:Binary::Less,..})
  ));
  verify(func,&symbols(&functions)).unwrap();
 }
 #[test]
 fn nested_while_supports_condition_with_short_circuit_and_early_return(){
  let src=r#"
   fn run(limit:u64)->Option<Result<u64,bool>>{
    let index:u64=0;
    while index<limit && index<10{
     if index==4{return Some(Err(true));}
     index+=1;
    }
    return Some(Ok(index));
   }
   fn main()->Option<Result<u64,bool>>{return run(8);}
  "#;
  let functions=lower(&parse(src).unwrap()).unwrap();
  let func=functions.iter().find(|f|f.name=="run").unwrap();
  assert!(func.blocks.iter().flat_map(|b|b.operations.iter()).any(|op|
   matches!(op,Op::Phi{..})
  ));
  verify(func,&symbols(&functions)).unwrap();
 }
 #[test]
 fn positive_integer_literals_in_comparisons_adopt_u64_variable_type(){
  let source=r#"
   fn test(n:u64)->Option<Result<u64,bool>>{
    if (1+n)<10{return Some(Ok(n));}
    else{return Some(Err(false));}
   }
   fn main()->Option<Result<u64,bool>>{return test(8);}
  "#;
  let lowered=lower(&parse(source).unwrap()).unwrap();
  let function=lowered.iter().find(|f|f.name=="test").unwrap();
  verify(function,&symbols(&lowered)).unwrap();
  assert!(function.blocks.iter().flat_map(|b|b.operations.iter()).any(
   |o|matches!(o,Op::Binary{op:Binary::Less,..})
  ));
 }
 #[test]
 fn nested_numeric_profile_rejects_mixed_signedness_and_wrong_unary_types(){
  for source in [
   "fn main()->Option<Result<u64,bool>>{let x:u64=7;let y:i64=-1;let z:u64=x+y;return Some(Ok(z));}",
   "fn main()->Option<Result<u64,bool>>{let x:u64=7;let z:u64=-x;return Some(Ok(z));}",
   "fn main()->Option<Result<u64,bool>>{let x:bool=true;let z:bool=x<false;return Some(Ok(7));}",
   "fn main()->Option<Result<u64,bool>>{break;return Some(Ok(7));}",
   "fn main()->Option<Result<u64,bool>>{continue;return Some(Ok(7));}",
  ]{
   assert!(lower(&parse(source).unwrap()).is_err(),"{source}");
  }
 }
 #[test]
 fn forged_recursive_abi_and_ssa_are_rejected(){
  let functions=lower(&parse(
   "fn main()->Option<Result<u64,bool>>{return Some(Ok(7));}"
  ).unwrap()).unwrap();
  let table=symbols(&functions);
  let mut forged=functions[0].clone();
  forged.signature.result=Some(ValueShape::Option(
   Box::new(ValueShape::U64)
  ));
  assert!(verify(&forged,&table).is_err());
  let mut forged=functions[0].clone();
  forged.blocks[0].operations.push(Op::Extract{
   dest:Reg(0),source:Reg(0),variant:SumVariant::Some
  });
  assert!(verify(&forged,&table).is_err());
  let mut forged=functions[0].clone();
  forged.blocks[0].exit=Some(Exit::Return(Reg(usize::MAX)));
  assert!(verify(&forged,&table).is_err());
 }
 #[test]
 fn nested_profile_fails_closed_on_bad_signatures_or_paths(){
  for source in [
   "fn main()->Option<Result<u64,bool>>{return Some(Ok(false));}",
   "fn main()->Option<Result<u64,bool>>{return Some(Err(7));}",
   "fn main()->Option<Result<u64,bool>>{return None(7);}",
   "fn main()->Option<Result<u64,bool>>{let x:Option<Result<u64,bool>>=None();return x;}",
  ]{
   let parsed=parse(source).unwrap();
   if source.contains("let x:"){
    assert!(lower(&parsed).is_ok());continue;
   }
   assert!(lower(&parsed).is_err(),"{source}");
  }
  assert!(lower(&parse(
   "fn f(value:Option<Result<u64,bool>>)->u64{match value{Some(inner)=>{return 1;}}}"
  ).unwrap()).is_err());
  assert!(lower(&parse(
   "fn f(value:Option<Result<u64,bool>>)->u64{match value{None=>{return 0;},Some(inner)=>{return 1;},_=>{return 2;}}}"
  ).unwrap()).is_err());
 }
 #[test]
 fn unit_helpers_are_not_represented_as_fake_ssa_values(){
  let source=r#"
   fn touch(x:Option<Result<u64,bool>>){
    match x{
     Some(inner)=>{return;},
     None=>{return;}
    }
   }
   fn main(){
    let value:Option<Result<u64,bool>>=Some(Ok(7));
    touch(value);
   }
  "#;
  let functions=lower(&parse(source).unwrap()).unwrap();
  let main=functions.iter().find(|f|f.name=="main").unwrap();
  assert!(main.blocks.iter().flat_map(|b|b.operations.iter())
   .any(|o|matches!(o,Op::CallUnit{name,..} if name=="touch")));
  assert!(main.blocks.iter().any(|b|b.exit==Some(Exit::ReturnUnit)));
 }
}
