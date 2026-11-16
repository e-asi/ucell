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
use ucellc_parser::{Program,Item,Expr,Statement,Pattern,MatchArm,TypeDecl,ComprehensionOutput,Qualifier};
use crate::sum_layout::{ValueShape,Value,SumVariant};
pub mod session;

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
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum TextQuery{Contains,StartsWith,EndsWith,Find}
#[derive(Clone,Debug,PartialEq,Eq)]
pub enum Op{
 Const{dest:Reg,value:Value},
 Array{dest:Reg,elements:Vec<Reg>},
 Index{dest:Reg,source:Reg,index:Reg},
 WithIndex{dest:Reg,source:Reg,index:Reg,value:Reg},
 Slice{dest:Reg,source:Reg,start:Reg,end:Reg},
 Len{dest:Reg,source:Reg},
 TextConcat{dest:Reg,left:Reg,right:Reg},
 TextClone{dest:Reg,source:Reg},
 TextSplice{dest:Reg,source:Reg,start:Reg,end:Reg,replacement:Reg},
 TextTruncate{dest:Reg,source:Reg,length:Reg},
 TextQuery{dest:Reg,source:Reg,needle:Reg,query:TextQuery},
 Clone{dest:Reg,source:Reg},
 MapNew{dest:Reg},MapPut{dest:Reg,source:Reg,key:Reg,value:Reg},
 MapGet{dest:Reg,source:Reg,key:Reg},
 MapRemove{dest:Reg,updated:Reg,source:Reg,key:Reg},
 BinaryNew{dest:Reg},BinaryPush{dest:Reg,source:Reg,value:Reg},
 BinaryConcat{dest:Reg,left:Reg,right:Reg},
 VecNew{dest:Reg,capacity:Reg},
 VecFrom{dest:Reg,source:Reg},
 VecPush{dest:Reg,source:Reg,value:Reg},
 VecInsert{dest:Reg,source:Reg,index:Reg,value:Reg},
 VecReserve{dest:Reg,source:Reg,additional:Reg},
 VecClear{dest:Reg,source:Reg},
 VecClone{dest:Reg,source:Reg},
 VecExtend{dest:Reg,source:Reg,other:Reg},
 VecTruncate{dest:Reg,source:Reg,length:Reg},
 VecReverse{dest:Reg,source:Reg},
 VecSwap{dest:Reg,source:Reg,left:Reg,right:Reg},
 VecPop{dest:Reg,updated:Reg,source:Reg},
 VecRemove{dest:Reg,updated:Reg,source:Reg,index:Reg},
 Capacity{dest:Reg,source:Reg},
 Record{dest:Reg,fields:Vec<Reg>},
 Field{dest:Reg,source:Reg,index:usize},
 WithField{dest:Reg,source:Reg,index:usize,value:Reg},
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
/// Every SSA result, including updated collection bindings of pop/remove.
pub fn defined_registers(op:&Op)->Vec<Reg>{
 match op{
  Op::VecPop{dest,updated,..}|Op::VecRemove{dest,updated,..}|Op::MapRemove{dest,updated,..}=>vec![*dest,*updated],
  Op::Const{dest,..}|Op::Array{dest,..}|Op::Index{dest,..}|
  Op::WithIndex{dest,..}|Op::Slice{dest,..}|Op::Len{dest,..}|
  Op::TextConcat{dest,..}|Op::TextClone{dest,..}|Op::TextSplice{dest,..}|
  Op::TextTruncate{dest,..}|Op::TextQuery{dest,..}|Op::Clone{dest,..}|Op::VecNew{dest,..}|
  Op::MapNew{dest}|Op::MapPut{dest,..}|Op::MapGet{dest,..}|Op::BinaryNew{dest}|Op::BinaryPush{dest,..}|Op::BinaryConcat{dest,..}|
  Op::VecFrom{dest,..}|Op::VecPush{dest,..}|Op::VecInsert{dest,..}|
  Op::VecReserve{dest,..}|Op::VecClear{dest,..}|Op::VecClone{dest,..}|
  Op::VecExtend{dest,..}|Op::VecTruncate{dest,..}|Op::VecReverse{dest,..}|Op::VecSwap{dest,..}|
  Op::Capacity{dest,..}|Op::Record{dest,..}|Op::Field{dest,..}|
  Op::WithField{dest,..}|Op::Make{dest,..}|Op::Test{dest,..}|
  Op::Extract{dest,..}|Op::Equal{dest,..}|Op::Binary{dest,..}|
  Op::Unary{dest,..}|Op::Call{dest,..}|Op::Phi{dest,..}=>vec![*dest],
  Op::CallUnit{..}=>Vec::new(),
 }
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
fn shape(ty:&ucellc_parser::Type,defs:&[TypeDecl])->Result<ValueShape>{
 ValueShape::parse_with_defs(ty,defs).map_err(|e|Error(e.0))
}
fn variant(shape:&ValueShape,name:&str)->Result<SumVariant>{
 if matches!(shape,ValueShape::Enum{..}){
  return shape.named_variant(name).map_err(|e|Error(e.0));
 }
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
fn vector_element(shape:&ValueShape)->Result<&ValueShape>{
 let ValueShape::Vector(element)=shape else{return fail("operation requires Vec<T>");};
 let layout=element.layout().map_err(|error|Error(error.0))?;
 if layout.size==0||layout.size>256{
  return fail("Vec elements must be nonzero values of at most 256 bytes");
 }
 shape.layout().map_err(|error|Error(error.0))?;
 Ok(element)
}
/// Compiler-owned numeric output signatures, shared by MIR verification
/// and native emission. These names cannot be redefined by user functions.
pub fn intrinsic_signatures()->HashMap<String,Signature>{
 let mut signatures:HashMap<_,_>=[("print_i64",ValueShape::I64),("print_u64",ValueShape::U64),
  ("print_bool",ValueShape::Bool),("print",ValueShape::HeapText)].into_iter().map(|(name,kind)|
   (name.to_owned(),Signature{parameters:vec![kind],result:None})
  ).collect();signatures.extend(value_intrinsic_signatures());signatures
}
pub fn value_intrinsic_signature(name:&str)->Option<Signature>{let(args,result)=ucellc_parser::value_builtins::signature(name)?;Some(Signature{parameters:args.iter().map(ValueShape::parse).collect::<std::result::Result<_,_>>().unwrap(),result:Some(ValueShape::parse(&result).unwrap())})}
pub fn value_intrinsic_signatures()->HashMap<String,Signature>{ucellc_parser::value_builtins::NAMES.iter().map(|name|((*name).into(),value_intrinsic_signature(name).unwrap())).collect()}
fn signature_table(program:&Program)->Result<HashMap<String,Signature>>{
 if !program.imports.is_empty(){return fail("nested native program has unresolved imports");}
 // Standalone MIR/LLVM callers receive the same bounded type-definition
 // checks even when a malformed declaration happens to be unused.
 for definition in &program.types{
  let name=match definition{
   TypeDecl::Struct(declaration)=>&declaration.name,
   TypeDecl::Enum(declaration)=>&declaration.name,
  };
  shape(&ucellc_parser::Type{name:name.clone(),arguments:Vec::new()},&program.types)?;
 }
 let mut table=intrinsic_signatures();
 for item in &program.items{
  let Item::Function(f)=item else{
   return fail("nested native profile does not support Actor declarations");
  };
  if f.is_async||!f.type_params.is_empty(){
   return fail("nested native profile requires concrete synchronous functions");
  }
  if matches!(f.name.as_str(),"Some"|"None"|"Ok"|"Err"|"assert"|"len"|"clone"|"str_len"|"str_eq"|"str_concat"|"str_slice"|"str_clone"|
    "str_push"|"str_insert"|"str_remove_range"|"str_replace_range"|"str_truncate"|"str_clear"|
    "str_contains"|"str_starts_with"|"str_ends_with"|"str_find"|"str_is_empty"|
    "vec_new"|"vec_with_capacity"|"vec_from"|"vec_clone"|"vec_capacity"|"vec_push"|"vec_insert"|
    "vec_reserve"|"vec_clear"|"vec_pop"|"vec_remove"|"vec_extend"|"vec_truncate"|
    "vec_reverse"|"vec_swap"|"vec_is_empty"|"map_new"|"map_put"|"map_get"|"map_has"|"map_remove"|"map_clear"|"map_is_empty"|
    "binary_new"|"binary_push"|"binary_concat"|"binary_slice"|"binary_extend"|"binary_clear"){
   return fail("nested native constructors and output names are reserved");
  }
  let parameters=f.params.iter().map(|p|shape(&p.ty,&program.types))
   .collect::<Result<Vec<_>>>()?;
  let result=f.output.as_ref().map(|ty|shape(ty,&program.types)).transpose()?;
  if table.insert(f.name.clone(),Signature{parameters,result}).is_some(){
   return fail(format!("duplicate nested native function {}",f.name));
  }
 }
 Ok(table)
}
struct LoopFrame{
 // While continues target its header. A for latch is allocated lazily
 // only when an actual continue/fallthrough edge needs it.
 continue_target:Option<Block>,after:Block,
 header_phis:Vec<(String,Reg)>,
 continue_edges:Vec<(Block,HashMap<String,Reg>)>,
 break_edges:Vec<(Block,HashMap<String,Reg>)>,
}
struct Lower<'a>{
 signature:Signature,all:&'a HashMap<String,Signature>,
 defs:&'a [TypeDecl],
 kinds:Vec<ValueShape>,parameters:Vec<Reg>,
 blocks:Vec<BasicBlock>,current:Block,locals:HashMap<String,Reg>,
 loops:Vec<LoopFrame>,capture_names:Vec<String>,recoverable:bool,actor_vm:bool,
 // Managed session state lives in a side table, never in Function's native
 // captures or in a synthetic source-language aggregate result.
 retained:Option<Retained>,
}
struct Retained{names:Vec<String>,returns:Vec<session::ReturnSite>}
enum PlaceStep<'a>{Field(&'a str),Index(&'a Expr)}
enum EvaluatedPlaceStep{
 Field{parent:Reg,index:usize},
 Index{parent:Reg,index:Reg},
}
struct LocalPlace{
 root:String,original:Reg,source:Reg,kind:ValueShape,
 path:Vec<EvaluatedPlaceStep>,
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
 fn named_shape(&self,name:&str)->Result<ValueShape>{
  shape(&ucellc_parser::Type{name:name.into(),arguments:Vec::new()},self.defs)
 }
 fn field(kind:&ValueShape,name:&str)->Result<(usize,ValueShape)>{
  let ValueShape::Struct{fields,..}=kind else{
   return fail("nested field access requires a struct value");
  };
  fields.iter().enumerate().find(|(_, (field,_))|field==name)
   .map(|(index,(_,kind))|(index,kind.clone()))
   .ok_or_else(||Error(format!("unknown struct field {name}")))
 }
 fn index_expr(&mut self,expr:&Expr)->Result<Reg>{
  let kind=self.infer(expr)?;
  if !matches!(kind,ValueShape::I64|ValueShape::U64){return fail("sequence index must be i64 or u64");}
  self.expr(expr,&kind)
 }
 fn try_input_shape(&self,operand:&Expr,success:Option<&ValueShape>)->Result<ValueShape>{
  let outer=self.signature.result.as_ref().ok_or_else(||Error("? requires an Option/Result return type".into()))?;
  let source=self.infer(operand).or_else(|original|{
   fn constructor(expr:&Expr)->Option<&str>{
    match expr{
     Expr::Group(inner)=>constructor(inner),
     Expr::Variable(name) if name=="None"=>Some(name),
     Expr::Call{callee,..}=>match callee.as_ref(){
      Expr::Variable(name) if matches!(name.as_str(),"Some"|"None"|"Ok"|"Err")=>Some(name),
      _=>None,
     },
     _=>None,
    }
   }
   match (outer,constructor(operand)){
    (ValueShape::Option(value),Some("Some"|"None"))=>
     Ok(ValueShape::Option(Box::new(success.unwrap_or(value).clone()))),
    (ValueShape::Result(value,error),Some("Ok"|"Err"))=>
     Ok(ValueShape::Result(Box::new(success.unwrap_or(value).clone()),error.clone())),
    _=>Err(original),
   }
  })?;
  match (outer,&source){
   (ValueShape::Option(_),ValueShape::Option(_))=>{},
   (ValueShape::Result(_,outer_error),ValueShape::Result(_,source_error)) if outer_error==source_error=>{},
   (ValueShape::Result(_,_),ValueShape::Result(_,_))=>
    return fail("Result ? requires exactly the enclosing error type"),
   (ValueShape::Option(_)|ValueShape::Result(_,_),_)=>
    return fail("? operand must use the enclosing Option/Result family"),
   _=>return fail("? requires an Option/Result return type"),
  }
  Ok(source)
 }
 fn try_value(&mut self,operand:&Expr,expected:&ValueShape)->Result<Reg>{
  let input=self.try_input_shape(operand,Some(expected))?;
  let success=match &input{
   ValueShape::Option(value)|ValueShape::Result(value,_)=>value.as_ref(),
   _=>return fail("? requires an Option/Result operand"),
  };
  if success!=expected{return fail("? success payload differs from the expected value type");}
  // Evaluate once, including any Vec pop/remove binding update. Both
  // branches refer to this same typed sum and original owned payload.
  let source=self.expr(operand,&input)?;
  let variant=if matches!(input,ValueShape::Option(_)){SumVariant::Some}else{SumVariant::Ok};
  let condition=self.reg(ValueShape::Bool);self.op(Op::Test{dest:condition,source,variant});
  let resume=self.block();let propagate=self.block();
  self.exit(Exit::Branch{condition,yes:resume,no:propagate})?;
  self.current=propagate;
  let outer=self.signature.result.clone().ok_or_else(||Error("? requires a result type".into()))?;
  let (failure,payload)=match &input{
   ValueShape::Option(_)=>(SumVariant::None,None),
   ValueShape::Result(_,error)=>{
    let dest=self.reg(error.as_ref().clone());
    self.op(Op::Extract{dest,source,variant:SumVariant::Err});
    (SumVariant::Err,Some(dest))
   }
   _=>return fail("? requires an Option/Result operand"),
  };
  let failed=self.reg(outer);self.op(Op::Make{dest:failed,variant:failure,payload});
  self.ret(Some(failed))?;
  self.current=resume;
  let dest=self.reg(expected.clone());self.op(Op::Extract{dest,source,variant});Ok(dest)
 }
 fn length(&mut self,source:Reg)->Result<Reg>{
  if !matches!(self.kind(source)?,ValueShape::Array(_,_)|ValueShape::Slice(_)|ValueShape::Text|ValueShape::HeapText|ValueShape::Vector(_)|ValueShape::Map(_)|ValueShape::Binary){
   return fail("len requires an array, slice or String");
  }
  let dest=self.reg(ValueShape::U64);self.op(Op::Len{dest,source});Ok(dest)
 }
 fn slicing(&mut self,base:&Expr,start:Option<&Expr>,end:Option<&Expr>,expected:&ValueShape)->Result<Reg>{
  let source_kind=self.infer(base)?;
  if matches!(source_kind,ValueShape::Map(_)){return fail("Map slicing is not supported");}
  let result=match &source_kind{
   ValueShape::Text=>ValueShape::Text,
   ValueShape::HeapText=>ValueShape::HeapText,
   ValueShape::Binary=>ValueShape::Binary,
   ValueShape::Vector(element)=>ValueShape::Vector(element.clone()),
   _=>ValueShape::Slice(Box::new(source_kind.sequence_element().map_err(|e|Error(e.0))?.clone())),
  };
  if &result!=expected{return fail("slice expression has wrong result type");}
  let source=self.expr(base,&source_kind)?;
  let start=match start{Some(expr)=>self.index_expr(expr)?,None=>self.expr(&Expr::Integer(0),&ValueShape::U64)?};
  let end=match end{Some(expr)=>self.index_expr(expr)?,None=>self.length(source)?};
  let dest=self.reg(result);self.op(Op::Slice{dest,source,start,end});Ok(dest)
 }
 fn local_place_kind(&self,expr:&Expr)->Result<ValueShape>{
  let root=Self::assignment_path(expr,&mut Vec::new())?;
  if !self.locals.contains_key(&root){return fail(format!("unknown local place {root}"));}
  self.infer(expr)
 }
 fn local_place(&mut self,expr:&Expr)->Result<LocalPlace>{
  let mut steps=Vec::new();let root=Self::assignment_path(expr,&mut steps)?;
  let original=*self.locals.get(&root).ok_or_else(||Error(format!("unknown local place {root}")))?;
  let mut source=original;let mut path=Vec::with_capacity(steps.len());
  // Save each parent and each evaluated index before lowering later
  // arguments. Rebuilding the place never evaluates source syntax again.
  for step in steps{
   let parent=source;
   match step{
    PlaceStep::Field(name)=>{
     let (index,child)=Self::field(self.kind(parent)?,name)?;
     source=self.reg(child);self.op(Op::Field{dest:source,source:parent,index});
     path.push(EvaluatedPlaceStep::Field{parent,index});
    }
    PlaceStep::Index(expr)=>{
     let child=self.kind(parent)?.sequence_element().map_err(|e|Error(e.0))?.clone();
     let index=self.index_expr(expr)?;source=self.reg(child);
     self.op(Op::Index{dest:source,source:parent,index});
     path.push(EvaluatedPlaceStep::Index{parent,index});
    }
   }
  }
  let kind=self.kind(source)?.clone();
  if self.locals.get(&root)!=Some(&original){
   return fail("receiver bounds cannot mutate the same root binding");
  }
  Ok(LocalPlace{root,original,source,kind,path})
 }
 fn update_local_place(&mut self,place:LocalPlace,mut value:Reg)->Result<()>{
  if self.locals.get(&place.root)!=Some(&place.original){
   return fail("nested mutations of the same root must be separate statements");
  }
  for step in place.path.into_iter().rev(){
   match step{
    EvaluatedPlaceStep::Field{parent,index}=>{
     let dest=self.reg(self.kind(parent)?.clone());
     self.op(Op::WithField{dest,source:parent,index,value});value=dest;
    }
    EvaluatedPlaceStep::Index{parent,index}=>{
     let dest=self.reg(self.kind(parent)?.clone());
     self.op(Op::WithIndex{dest,source:parent,index,value});value=dest;
    }
   }
  }
  self.locals.insert(place.root,value);Ok(())
 }
 fn vector_mutation(&mut self,name:&str,args:&[Expr])->Result<Option<Reg>>{
  let arity=match name{"vec_push"|"vec_reserve"|"vec_remove"|"vec_extend"|"vec_truncate"=>2,
   "vec_insert"|"vec_swap"=>3,"vec_pop"|"vec_clear"|"vec_reverse"=>1,
   _=>return fail("unknown Vec mutation")};
  if args.len()!=arity{return fail(format!("{name} requires {arity} arguments"));}
  let place=self.local_place(&args[0])?;
  let source=place.source;let kind=place.kind.clone();
  let element=vector_element(&kind)?.clone();
  let (updated,result)=match name{
   "vec_push"=>{
    let value=self.expr(&args[1],&element)?;let dest=self.reg(kind);
    self.op(Op::VecPush{dest,source,value});(dest,None)
   }
   "vec_insert"=>{
    let index=self.index_expr(&args[1])?;let value=self.expr(&args[2],&element)?;
    let dest=self.reg(kind);self.op(Op::VecInsert{dest,source,index,value});(dest,None)
   }
   "vec_reserve"=>{
    let additional=self.index_expr(&args[1])?;let dest=self.reg(kind);
    self.op(Op::VecReserve{dest,source,additional});(dest,None)
   }
   "vec_clear"=>{
    let dest=self.reg(kind);self.op(Op::VecClear{dest,source});(dest,None)
   }
   "vec_extend"=>{
    let other_kind=self.infer(&args[1])?;
    if !matches!(other_kind,ValueShape::Array(_,_)|ValueShape::Slice(_)|ValueShape::Vector(_))||
      other_kind.sequence_element().map_err(|e|Error(e.0))?!=&element{
     return fail("vec_extend requires an array, slice or Vec with exactly matching element type");
    }
    let other=self.expr(&args[1],&other_kind)?;let dest=self.reg(kind);
    self.op(Op::VecExtend{dest,source,other});(dest,None)
   }
   "vec_truncate"=>{
    let length=self.index_expr(&args[1])?;let dest=self.reg(kind);
    self.op(Op::VecTruncate{dest,source,length});(dest,None)
   }
   "vec_reverse"=>{
    let dest=self.reg(kind);self.op(Op::VecReverse{dest,source});(dest,None)
   }
   "vec_swap"=>{
    let left=self.index_expr(&args[1])?;let right=self.index_expr(&args[2])?;let dest=self.reg(kind);
    self.op(Op::VecSwap{dest,source,left,right});(dest,None)
   }
   "vec_pop"=>{
    let dest=self.reg(ValueShape::Option(Box::new(element)));let updated=self.reg(kind);
    self.op(Op::VecPop{dest,updated,source});(updated,Some(dest))
   }
   "vec_remove"=>{
    let index=self.index_expr(&args[1])?;let dest=self.reg(element);let updated=self.reg(kind);
    self.op(Op::VecRemove{dest,updated,source,index});(updated,Some(dest))
   }
   _=>return fail("unknown Vec mutation"),
  };
  self.update_local_place(place,updated)?;Ok(result)
 }
 fn text_mutation(&mut self,name:&str,args:&[Expr])->Result<Option<Reg>>{
  let arity=match name{
   "str_push"|"str_truncate"=>2,"str_insert"|"str_remove_range"=>3,
   "str_replace_range"=>4,"str_clear"=>1,_=>return fail("unknown String mutation"),
  };
  if args.len()!=arity{return fail(format!("{name} requires {arity} arguments"));}
  let place=self.local_place(&args[0])?;
  if place.kind!=ValueShape::HeapText{return fail("String mutation requires a String place");}
  let source=place.source;
  let (updated,result)=match name{
   "str_clear"=>(self.expr(&Expr::String(String::new()),&ValueShape::HeapText)?,None),
   "str_truncate"=>{
    let length=self.index_expr(&args[1])?;let dest=self.reg(ValueShape::HeapText);
    self.op(Op::TextTruncate{dest,source,length});(dest,None)
   }
   _=>{
    let (start,end)=match name{
     "str_push"=>{let index=self.length(source)?;(index,index)},
     "str_insert"=>{let index=self.index_expr(&args[1])?;(index,index)},
     "str_remove_range"|"str_replace_range"=>(self.index_expr(&args[1])?,self.index_expr(&args[2])?),
     _=>return fail("unknown String mutation"),
    };
    let result=if name=="str_remove_range"{
     let dest=self.reg(ValueShape::HeapText);self.op(Op::Slice{dest,source,start,end});Some(dest)
    }else{None};
    let replacement=match name{
     "str_push"=>self.expr(&args[1],&ValueShape::HeapText)?,
     "str_insert"=>self.expr(&args[2],&ValueShape::HeapText)?,
     "str_replace_range"=>self.expr(&args[3],&ValueShape::HeapText)?,
     "str_remove_range"=>self.expr(&Expr::String(String::new()),&ValueShape::HeapText)?,
     _=>return fail("unknown String mutation"),
    };
    let dest=self.reg(ValueShape::HeapText);self.op(Op::TextSplice{dest,source,start,end,replacement});
    (dest,result)
   }
  };
  self.update_local_place(place,updated)?;Ok(result)
 }
 fn collection_mutation(&mut self,name:&str,args:&[Expr])->Result<Option<Reg>>{
  let arity=match name{"map_put"=>3,"map_clear"|"binary_clear"=>1,_=>2};
  if args.len()!=arity{return fail(format!("{name} requires {arity} arguments"));}
  let place=self.local_place(&args[0])?;let source=place.source;
  let mut result=None;
  let updated=match name{
   "map_put"=>{
    let (key_kind,value_kind)=place.kind.map_parts().map_err(|e|Error(e.0))?;
    let key=self.expr(&args[1],key_kind)?;let value=self.expr(&args[2],value_kind)?;
    let dest=self.reg(place.kind.clone());self.op(Op::MapPut{dest,source,key,value});dest
   }
   "binary_push"=>{
    if place.kind!=ValueShape::Binary{return fail("binary_push requires a Binary place");}
    let value=self.index_expr(&args[1])?;let dest=self.reg(ValueShape::Binary);
    self.op(Op::BinaryPush{dest,source,value});dest
   }
   "map_remove"=>{
    let (key_kind,value_kind)=place.kind.map_parts().map_err(|e|Error(e.0))?;
    let key=self.expr(&args[1],key_kind)?;
    let dest=self.reg(ValueShape::Option(Box::new(value_kind.clone())));
    let updated=self.reg(place.kind.clone());self.op(Op::MapRemove{dest,updated,source,key});
    result=Some(dest);updated
   }
   "map_clear"=>{
    place.kind.map_parts().map_err(|e|Error(e.0))?;
    let dest=self.reg(place.kind.clone());self.op(Op::MapNew{dest});dest
   }
   "binary_clear"|"binary_extend"=>{
    if place.kind!=ValueShape::Binary{return fail("Binary mutation requires a Binary place");}
    let dest=self.reg(ValueShape::Binary);
    if name=="binary_clear"{self.op(Op::BinaryNew{dest});}else{
     let right=self.expr(&args[1],&ValueShape::Binary)?;
     self.op(Op::BinaryConcat{dest,left:source,right});
    }
    dest
   }
   _=>return fail("unknown collection mutation"),
  };
  self.update_local_place(place,updated)?;Ok(result)
 }
 fn map_kind(key:ValueShape,value:ValueShape)->ValueShape{
  ValueShape::Map(Box::new(ValueShape::Struct{name:"__ucell_map_entry".into(),
   fields:vec![("key".into(),key),("value".into(),value)]}))
 }
 fn comprehension_scope(&self,qualifiers:&[Qualifier])->Result<Lower<'_>>{
  let mut scope=Lower{signature:self.signature.clone(),all:self.all,defs:self.defs,kinds:self.kinds.clone(),
   parameters:Vec::new(),blocks:Vec::new(),current:Block(0),locals:self.locals.clone(),
   loops:Vec::new(),capture_names:Vec::new(),recoverable:self.recoverable,actor_vm:self.actor_vm,retained:None};
  for qualifier in qualifiers{
   let bindings=match qualifier{
    Qualifier::Filter(expr)=>{
     if scope.infer(expr)?!=ValueShape::Bool{return fail("comprehension filter must be bool");}continue;
    }
    Qualifier::Generate{name,iterable}=>{
     let kind=scope.infer(iterable)?;
     if !matches!(kind,ValueShape::Array(_,_)|ValueShape::Slice(_)|ValueShape::Vector(_)){
      return fail("list generator requires an array, slice or Vec");
     }
     vec![(name,kind.sequence_element().map_err(|e|Error(e.0))?.clone())]
    }
    Qualifier::BinaryGenerate{name,iterable}=>{
     if scope.infer(iterable)?!=ValueShape::Binary{return fail("binary generator requires Binary");}
     vec![(name,ValueShape::U64)]
    }
    Qualifier::MapGenerate{key,value,iterable}=>{
     let kind=scope.infer(iterable)?;let (key_kind,value_kind)=kind.map_parts().map_err(|e|Error(e.0))?;
     vec![(key,key_kind.clone()),(value,value_kind.clone())]
    }
   };
   for (name,kind) in bindings{
    if name=="_"{continue;}
    if scope.locals.contains_key(name){return fail("comprehension binding shadows an existing local");}
    let reg=scope.reg(kind);scope.locals.insert(name.clone(),reg);
   }
  }
  Ok(scope)
 }
 fn comprehension(&mut self,output:&ComprehensionOutput,qualifiers:&[Qualifier],expected:&ValueShape)->Result<Reg>{
  if self.recoverable&&!self.actor_vm{return fail("comprehensions are not supported in native Actor handlers");}
  self.comprehension_scope(qualifiers)?;
  let accumulator=format!("\0comprehension_{}",self.kinds.len());
  let call=|name:&str,arguments:Vec<Expr>|Statement::Expr(Expr::Call{callee:Box::new(Expr::Variable(name.into())),arguments});
  let acc=||Expr::Variable(accumulator.clone());
  let mut body=match output{
   ComprehensionOutput::List(value)=>{
    vector_element(expected)?;vec![call("vec_push",vec![acc(),value.as_ref().clone()])]
   }
   ComprehensionOutput::Map{key,value}=>{
    expected.map_parts().map_err(|e|Error(e.0))?;
    vec![call("map_put",vec![acc(),key.as_ref().clone(),value.as_ref().clone()])]
   }
   ComprehensionOutput::Binary(values)=>{
    if *expected!=ValueShape::Binary{return fail("binary comprehension requires Binary output");}
    values.iter().map(|value|call("binary_push",vec![acc(),value.clone()])).collect()
   }
  };
  for (index,qualifier) in qualifiers.iter().enumerate().rev(){
   body=vec![match qualifier{
    Qualifier::Generate{name,iterable}|Qualifier::BinaryGenerate{name,iterable}=>
     Statement::For{name:name.clone(),iterable:iterable.clone(),body},
    Qualifier::MapGenerate{key,value,iterable}=>{
     let entry=format!("{accumulator}_entry_{index}");let mut inner=Vec::new();
     for (binding,field) in [(key,"key"),(value,"value")]{
      if binding!="_"{inner.push(Statement::Let{name:binding.clone(),ty:None,
       value:Expr::Field{base:Box::new(Expr::Variable(entry.clone())),name:field.into()}});}
     }
     inner.extend(body);Statement::For{name:entry,iterable:iterable.clone(),body:inner}
    }
    Qualifier::Filter(condition)=>Statement::If{condition:condition.clone(),then_body:body,else_body:Vec::new()},
   }];
  }
  let initial=self.reg(expected.clone());
  match expected{
   ValueShape::Vector(_)=>{let capacity=self.expr(&Expr::Integer(0),&ValueShape::U64)?;self.op(Op::VecNew{dest:initial,capacity});}
   ValueShape::Map(_)=>self.op(Op::MapNew{dest:initial}),
   ValueShape::Binary=>self.op(Op::BinaryNew{dest:initial}),
   _=>return fail("invalid comprehension accumulator type"),
  }
  self.locals.insert(accumulator.clone(),initial);
  self.body(&body)?;
  self.locals.remove(&accumulator).ok_or_else(||Error("comprehension accumulator escaped its scope".into()))
 }
 fn expr(&mut self,expr:&Expr,expected:&ValueShape)->Result<Reg>{
  match expr{
   Expr::Group(inner)=>self.expr(inner,expected),
   Expr::String(value) if matches!(expected,ValueShape::Text|ValueShape::HeapText)=>{
    expected.validate_value(&Value::Text(value.clone())).map_err(|e|Error(e.0))?;
    let dest=self.reg(expected.clone());self.op(Op::Const{dest,value:Value::Text(value.clone())});Ok(dest)
   }
   Expr::Array(elements)=>{
    let ValueShape::Array(child,count)=expected else{return fail("array literal requires an array type");};
    if elements.len()!=*count{return fail("array literal length differs from declared type");}
    expected.layout().map_err(|e|Error(e.0))?;
    let elements=elements.iter().map(|expr|self.expr(expr,child)).collect::<Result<Vec<_>>>()?;
    let dest=self.reg(expected.clone());self.op(Op::Array{dest,elements});Ok(dest)
   }
   Expr::MapLiteral(pairs)=>{
    let (key_kind,value_kind)=expected.map_parts().map_err(|e|Error(e.0))?;
    let mut source=self.reg(expected.clone());self.op(Op::MapNew{dest:source});
    for (key,value) in pairs{
     let key=self.expr(key,key_kind)?;let value=self.expr(value,value_kind)?;
     let dest=self.reg(expected.clone());self.op(Op::MapPut{dest,source,key,value});source=dest;
    }
    Ok(source)
   }
   Expr::BinaryLiteral(values)=>{
    if *expected!=ValueShape::Binary{return fail("binary literal requires Binary type");}
    let mut source=self.reg(ValueShape::Binary);self.op(Op::BinaryNew{dest:source});
    for value in values{
     let value=self.index_expr(value)?;let dest=self.reg(ValueShape::Binary);
     self.op(Op::BinaryPush{dest,source,value});source=dest;
    }
    Ok(source)
   }
   Expr::Comprehension{output,qualifiers}=>self.comprehension(output,qualifiers,expected),
   Expr::Index{base,index}=>{
    let parent=self.infer(base)?;
    let child=parent.sequence_element().map_err(|e|Error(e.0))?.clone();
    if &child!=expected{return fail("sequence index has wrong result type");}
    let source=self.expr(base,&parent)?;let index=self.index_expr(index)?;
    let dest=self.reg(child);self.op(Op::Index{dest,source,index});Ok(dest)
   }
   Expr::Slice{base,start,end}=>self.slicing(base,start.as_deref(),end.as_deref(),expected),
   Expr::Record{name,fields}=>{
    let ValueShape::Struct{name:declared,fields:declared_fields}=expected else{
     return fail("record literal requires its declared struct type");
    };
    if name!=declared || fields.len()!=declared_fields.len(){
     return fail("record literal has wrong nominal type or field count");
    }
    let mut values=vec![None;declared_fields.len()];
    // Evaluate in source order, then arrange the already evaluated SSA
    // values in declaration order for the canonical field layout.
    for (name,value) in fields{
     let (index,kind)=Self::field(expected,name)?;
     if values[index].is_some(){return fail("duplicate record literal field");}
     values[index]=Some(self.expr(value,&kind)?);
    }
    let fields=values.into_iter().collect::<Option<Vec<_>>>()
     .ok_or_else(||Error("record literal is missing a field".into()))?;
    let dest=self.reg(expected.clone());
    self.op(Op::Record{dest,fields});Ok(dest)
   }
   Expr::Field{base,name}=>{
    let parent=self.infer(base)?;
    let (index,child)=Self::field(&parent,name)?;
    if &child!=expected{return fail("struct field has wrong expected type");}
    let source=self.expr(base,&parent)?;
    let dest=self.reg(child);
    self.op(Op::Field{dest,source,index});Ok(dest)
   }
   Expr::Unary{operator,operand}=>{
    if operator=="try"{return self.try_value(operand,expected);}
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
    // LHS effects occur on both paths; RHS Vec mutations occur only on
    // the evaluation path. Snapshot the environment after the LHS.
    let outer=self.locals.clone();
    let evaluate=self.block();let skip=self.block();
    let (yes,no)=if operator=="&&"{(evaluate,skip)}else{(skip,evaluate)};
    self.exit(Exit::Branch{condition:lhs,yes,no})?;
    self.current=skip;
    let skipped=self.reg(ValueShape::Bool);
    self.op(Op::Const{dest:skipped,value:Value::Bool(operator=="||")});
    let skip_end=self.current;
    self.current=evaluate;self.locals=outer.clone();
    let rhs=self.expr(right,&ValueShape::Bool)?;
    let eval_end=self.current;
    let eval_locals=self.locals.clone();
    let join=self.block();
    self.current=skip_end;self.exit(Exit::Jump(join))?;
    self.current=eval_end;self.exit(Exit::Jump(join))?;
    self.current=join;
    let dest=self.reg(ValueShape::Bool);
    self.op(Op::Phi{dest,sources:vec![(skip_end,skipped),(eval_end,rhs)]});
    self.locals=outer.clone();
    let mut names=outer.keys().cloned().collect::<Vec<_>>();names.sort();
    for name in names{
     let skipped=outer[&name];
     let evaluated=*eval_locals.get(&name).ok_or_else(||
      Error("missing live local after short-circuit RHS".into())
     )?;
     let chosen=if skipped==evaluated{skipped}else{
      let kind=self.kind(skipped)?.clone();
      if self.kind(evaluated)?!=&kind{return fail("short-circuit join has incompatible local types");}
      let joined=self.reg(kind);
      self.op(Op::Phi{dest:joined,sources:vec![(skip_end,skipped),(eval_end,evaluated)]});
      joined
     };
     self.locals.insert(name,chosen);
    }
    Ok(dest)
   }
   Expr::Binary{operator,left,right}=>{
    if operator=="+" && matches!(expected,ValueShape::Text|ValueShape::HeapText){
     let left=self.expr(left,expected)?;let right=self.expr(right,expected)?;
     let dest=self.reg(expected.clone());self.op(Op::TextConcat{dest,left,right});return Ok(dest);
    }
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
      if !matches!(kind,ValueShape::I64|ValueShape::U64|ValueShape::Bool|ValueShape::Text|ValueShape::HeapText){
       return fail("nested comparison operands must be scalar");
      }
      if !matches!(operator.as_str(),"=="|"!=")&&matches!(kind,ValueShape::Bool|ValueShape::Text|ValueShape::HeapText){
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
   Expr::Variable(name) if name=="None"||name.contains("::")=>{
    // Nullary constructors have the same contextual type with or
    // without parentheses, including recursive Option payloads.
    let which=variant(expected,name)?;
    if slot(expected,which)?.is_some(){
     return fail("payload-bearing enum constructor requires an argument");
    }
    let dest=self.reg(expected.clone());
    self.op(Op::Make{dest,variant:which,payload:None});
    Ok(dest)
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
    match (name.as_str(),arguments.as_slice()){
     ("map_new",[])=>{
      expected.map_parts().map_err(|e|Error(e.0))?;let dest=self.reg(expected.clone());self.op(Op::MapNew{dest});return Ok(dest);
     }
     ("binary_new",[]) if *expected==ValueShape::Binary=>{
      let dest=self.reg(ValueShape::Binary);self.op(Op::BinaryNew{dest});return Ok(dest);
     }
     ("map_remove",_)=>{
      let result=self.collection_mutation(name,arguments)?.ok_or_else(||Error("map_remove result missing".into()))?;
      if self.kind(result)?!=expected{return fail("map_remove has wrong Option payload type");}
      return Ok(result);
     }
     ("map_is_empty",[value]) if *expected==ValueShape::Bool=>{
      let shape=self.infer(value)?;shape.map_parts().map_err(|e|Error(e.0))?;
      let source=self.expr(value,&shape)?;let length=self.length(source)?;
      let zero=self.expr(&Expr::Integer(0),&ValueShape::U64)?;let dest=self.reg(ValueShape::Bool);
      self.op(Op::Equal{dest,left:length,right:zero});return Ok(dest);
     }
     ("binary_concat",[left,right]) if *expected==ValueShape::Binary=>{
      let left=self.expr(left,&ValueShape::Binary)?;let right=self.expr(right,&ValueShape::Binary)?;
      let dest=self.reg(ValueShape::Binary);self.op(Op::BinaryConcat{dest,left,right});return Ok(dest);
     }
     ("binary_slice",[value,start,end]) if *expected==ValueShape::Binary=>{
      let source=self.expr(value,&ValueShape::Binary)?;
      let start=self.index_expr(start)?;let end=self.index_expr(end)?;let dest=self.reg(ValueShape::Binary);
      self.op(Op::Slice{dest,source,start,end});return Ok(dest);
     }
     ("map_get"|"map_has",[value,key])=>{
      let source_kind=self.infer(value)?;let (key_kind,value_kind)=source_kind.map_parts().map_err(|e|Error(e.0))?;
      let option=ValueShape::Option(Box::new(value_kind.clone()));
      let result=if name=="map_has"{ValueShape::Bool}else{option.clone()};
      if &result!=expected{return fail("Map query has wrong result type");}
      let source=self.expr(value,&source_kind)?;let key=self.expr(key,key_kind)?;
      let dest=self.reg(option);self.op(Op::MapGet{dest,source,key});
      if name=="map_get"{return Ok(dest);}
      let found=self.reg(ValueShape::Bool);self.op(Op::Test{dest:found,source:dest,variant:SumVariant::Some});return Ok(found);
     }
     ("map_put"|"map_clear"|"binary_push"|"binary_extend"|"binary_clear",_)=>return fail("unit-returning collection mutation cannot be used as a value"),
     ("clone",[value])=>{
      let source=self.expr(value,expected)?;let dest=self.reg(expected.clone());
      self.op(Op::Clone{dest,source});return Ok(dest);
     }
     ("vec_new",[])|("vec_with_capacity",[_])=>{
      vector_element(expected)?;
      let capacity=if arguments.is_empty(){self.expr(&Expr::Integer(0),&ValueShape::U64)?}
       else{self.index_expr(&arguments[0])?};
      let dest=self.reg(expected.clone());self.op(Op::VecNew{dest,capacity});return Ok(dest);
     }
     ("vec_from",[value])=>{
      let source_kind=self.infer(value)?;
      if !matches!(source_kind,ValueShape::Array(_,_)|ValueShape::Slice(_)){
       return fail("vec_from requires an array or slice");
      }
      let element=vector_element(expected)?;
      if source_kind.sequence_element().map_err(|e|Error(e.0))?!=element{
       return fail("vec_from element type differs from the expected Vec type");
      }
      let source=self.expr(value,&source_kind)?;let dest=self.reg(expected.clone());
      self.op(Op::VecFrom{dest,source});return Ok(dest);
     }
     ("vec_clone",[value])=>{
      vector_element(expected)?;let source=self.expr(value,expected)?;
      let dest=self.reg(expected.clone());self.op(Op::VecClone{dest,source});return Ok(dest);
     }
     ("vec_capacity",[value]) if *expected==ValueShape::U64=>{
      let source_kind=self.infer(value)?;vector_element(&source_kind)?;
      let source=self.expr(value,&source_kind)?;let dest=self.reg(ValueShape::U64);
      self.op(Op::Capacity{dest,source});return Ok(dest);
     }
     ("vec_is_empty",[value]) if *expected==ValueShape::Bool=>{
      let kind=self.infer(value)?;vector_element(&kind)?;
      let source=self.expr(value,&kind)?;let length=self.length(source)?;
      let zero=self.expr(&Expr::Integer(0),&ValueShape::U64)?;
      let dest=self.reg(ValueShape::Bool);self.op(Op::Equal{dest,left:length,right:zero});return Ok(dest);
     }
     ("vec_pop"|"vec_remove",_)=>{
      let actual=self.infer(expr)?;
      if &actual!=expected{return fail("Vec mutation result differs from expected type");}
      return self.vector_mutation(name,arguments)?.ok_or_else(||Error("Vec mutation has no result".into()));
     }
     ("vec_push"|"vec_insert"|"vec_reserve"|"vec_clear"|"vec_extend"|"vec_truncate"|
       "vec_reverse"|"vec_swap",_)=>
      return fail("unit-returning Vec mutation cannot be used as a value"),
     ("str_remove_range",_)=>{
      if *expected!=ValueShape::HeapText{return fail("str_remove_range returns String");}
      return self.text_mutation(name,arguments)?.ok_or_else(||Error("String mutation has no result".into()));
     }
     ("str_push"|"str_insert"|"str_replace_range"|"str_truncate"|"str_clear",_)=>
      return fail("unit-returning String mutation cannot be used as a value"),
     ("str_contains"|"str_starts_with"|"str_ends_with"|"str_find",[value,needle])=>{
      let query=match name.as_str(){
       "str_contains"=>TextQuery::Contains,"str_starts_with"=>TextQuery::StartsWith,
       "str_ends_with"=>TextQuery::EndsWith,"str_find"=>TextQuery::Find,
       _=>return fail("unknown String query"),
      };
      let result=if query==TextQuery::Find{ValueShape::Option(Box::new(ValueShape::U64))}else{ValueShape::Bool};
      if &result!=expected{return fail("String query has wrong result type");}
      let source=self.expr(value,&ValueShape::HeapText)?;let needle=self.expr(needle,&ValueShape::HeapText)?;
      let dest=self.reg(result);self.op(Op::TextQuery{dest,source,needle,query});return Ok(dest);
     }
     ("str_is_empty",[value]) if *expected==ValueShape::Bool=>{
      let source=self.expr(value,&ValueShape::HeapText)?;let length=self.length(source)?;
      let zero=self.expr(&Expr::Integer(0),&ValueShape::U64)?;
      let dest=self.reg(ValueShape::Bool);self.op(Op::Equal{dest,left:length,right:zero});return Ok(dest);
     }
     ("len"|"str_len",[value]) if *expected==ValueShape::U64=>{
      let kind=self.infer(value)?;
      if name=="str_len" && !matches!(kind,ValueShape::Text|ValueShape::HeapText){return fail("str_len requires String");}
      let source=self.expr(value,&kind)?;return self.length(source);
     }
     ("str_eq",[left,right]) if *expected==ValueShape::Bool=>{
      let text=self.infer(left)?;
      if !matches!(text,ValueShape::Text|ValueShape::HeapText){return fail("str_eq requires String inputs");}
      let left=self.expr(left,&text)?;let right=self.expr(right,&text)?;
      let dest=self.reg(ValueShape::Bool);self.op(Op::Equal{dest,left,right});return Ok(dest);
     }
     ("str_concat",[left,right]) if matches!(expected,ValueShape::Text|ValueShape::HeapText)=>{
      let left=self.expr(left,expected)?;let right=self.expr(right,expected)?;
      let dest=self.reg(expected.clone());self.op(Op::TextConcat{dest,left,right});return Ok(dest);
     }
     ("str_clone",[value]) if matches!(expected,ValueShape::Text|ValueShape::HeapText)=>{
      let source=self.expr(value,expected)?;let dest=self.reg(expected.clone());
      self.op(Op::TextClone{dest,source});return Ok(dest);
     }
     ("str_slice",[source,start,end])=>return self.slicing(source,Some(start),Some(end),expected),
     _=>{}
    }
    if matches!(name.as_str(),"Some"|"None"|"Ok"|"Err")||name.contains("::")&&!crate::codecs::is_builtin(name){
     let which=variant(expected,name)?;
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
    "try"=>match self.try_input_shape(operand,None)?{
     ValueShape::Option(value)|ValueShape::Result(value,_)=>Ok(*value),
     _=>fail("? requires an Option/Result operand"),
    },
    "!"=>Ok(ValueShape::Bool),
    "-"=>self.infer(operand),
    _=>fail("cannot infer nested unary expression"),
   },
   Expr::Binary{operator,left,right}=>match operator.as_str(){
    "=="|"!="|"<"|"<="|">"|">="|"&&"|"||"=>
     Ok(ValueShape::Bool),
    "+" if matches!(self.infer(left),Ok(ValueShape::Text|ValueShape::HeapText))=>self.infer(left),
    "+"|"-"|"*"|"/"|"%"=>self.numeric_kind(left,right),
    _=>fail("cannot infer nested binary expression type"),
   },
   Expr::Integer(_)=>Ok(ValueShape::I64),
   Expr::UnsignedInteger(_)=>Ok(ValueShape::U64),
   Expr::Boolean(_)=>Ok(ValueShape::Bool),
   Expr::String(_)=>Ok(ValueShape::HeapText),
   Expr::Array(elements)=>{
    let first=elements.first().ok_or_else(||Error("empty array requires an explicit element type".into()))?;
    Ok(ValueShape::Array(Box::new(self.infer(first)?),elements.len()))
   }
   Expr::MapLiteral(pairs)=>{
    let (key,value)=pairs.first().ok_or_else(||Error("empty Map requires an expected Map<K,V> type".into()))?;
    let kind=Self::map_kind(self.infer(key)?,self.infer(value)?);kind.layout().map_err(|e|Error(e.0))?;Ok(kind)
   }
   Expr::BinaryLiteral(_)=>Ok(ValueShape::Binary),
   Expr::Comprehension{output,qualifiers}=>{
    let scope=self.comprehension_scope(qualifiers)?;
    let kind=match output{
     ComprehensionOutput::List(value)=>ValueShape::Vector(Box::new(scope.infer(value)?)),
     ComprehensionOutput::Map{key,value}=>Self::map_kind(scope.infer(key)?,scope.infer(value)?),
     ComprehensionOutput::Binary(_)=>ValueShape::Binary,
    };
    kind.layout().map_err(|e|Error(e.0))?;Ok(kind)
   }
   Expr::Index{base,..}=>self.infer(base)?.sequence_element().cloned().map_err(|e|Error(e.0)),
   Expr::Slice{base,..}=>match self.infer(base)?{
    ValueShape::Map(_)=>fail("Map slicing is not supported"),
    ValueShape::Binary=>Ok(ValueShape::Binary),
    ValueShape::Text=>Ok(ValueShape::Text),
    ValueShape::HeapText=>Ok(ValueShape::HeapText),
    ValueShape::Vector(element)=>Ok(ValueShape::Vector(element)),
    kind=>Ok(ValueShape::Slice(Box::new(kind.sequence_element().map_err(|e|Error(e.0))?.clone()))),
   },
   Expr::Record{name,..}=>self.named_shape(name),
   Expr::Field{base,name}=>Self::field(&self.infer(base)?,name)
    .map(|(_,kind)|kind),
   Expr::Variable(name) if name.contains("::")=>{
    let (owner,_)=name.rsplit_once("::").ok_or_else(||
     Error("enum constructor requires a qualified name".into())
    )?;
    let kind=self.named_shape(owner)?;
    variant(&kind,name)?;
    Ok(kind)
   }
   Expr::Variable(name)=>{
    let r=self.locals.get(name).ok_or_else(||
     Error(format!("unknown nested native local {name}"))
    )?;
    Ok(self.kind(*r)?.clone())
   }
   Expr::Call{callee,arguments}=>{
    let Expr::Variable(name)=callee.as_ref() else{
     return fail("native nested indirect calls are unsupported");
    };
    match name.as_str(){
     "map_new"=>return fail("Map construction requires an expected Map<K,V> type"),
     "binary_new"=>{
      if !arguments.is_empty(){return fail("binary_new requires no arguments");}return Ok(ValueShape::Binary);
     }
     "map_get"|"map_has"|"map_remove"=>{
      if arguments.len()!=2{return fail(format!("{name} requires two arguments"));}
      let source=self.infer(&arguments[0])?;let (_,value)=source.map_parts().map_err(|e|Error(e.0))?;
      return Ok(if name=="map_has"{ValueShape::Bool}else{ValueShape::Option(Box::new(value.clone()))});
     }
     "map_is_empty"=>{
      if arguments.len()!=1{return fail("map_is_empty requires one argument");}
      self.infer(&arguments[0])?.map_parts().map_err(|e|Error(e.0))?;return Ok(ValueShape::Bool);
     }
     "binary_concat"|"binary_slice"=>{
      let arity=if name=="binary_concat"{2}else{3};
      if arguments.len()!=arity{return fail(format!("{name} requires {arity} arguments"));}
      if self.infer(&arguments[0])?!=ValueShape::Binary{return fail("Binary operation requires Binary");}
      return Ok(ValueShape::Binary);
     }
     "len"|"str_len"|"vec_capacity"=>return Ok(ValueShape::U64),
     "str_eq"=>return Ok(ValueShape::Bool),
     "vec_is_empty"=>{
      let [value]=arguments.as_slice() else{return fail("vec_is_empty requires one argument");};
      vector_element(&self.infer(value)?)?;return Ok(ValueShape::Bool);
     }
     "str_concat"|"str_slice"|"str_clone"=>return Ok(ValueShape::HeapText),
     "str_remove_range"=>{
      if arguments.len()!=3{return fail("str_remove_range requires three arguments");}
      if self.local_place_kind(&arguments[0])?!=ValueShape::HeapText{
       return fail("String mutation requires a String place");
      }
      return Ok(ValueShape::HeapText);
     }
     "str_contains"|"str_starts_with"|"str_ends_with"|"str_find"=>{
      if arguments.len()!=2{return fail(format!("{name} requires two arguments"));}
      return Ok(if name=="str_find"{ValueShape::Option(Box::new(ValueShape::U64))}else{ValueShape::Bool});
     }
     "str_is_empty"=>{
      if arguments.len()!=1{return fail("str_is_empty requires one argument");}
      return Ok(ValueShape::Bool);
     }
     "clone"=>{
      let [value]=arguments.as_slice() else{return fail("clone requires one argument");};
      return self.infer(value);
     }
     "vec_new"|"vec_with_capacity"=>return fail("Vec construction needs an explicit expected Vec<T> type"),
     "vec_from"=>{
      let [value]=arguments.as_slice() else{return fail("vec_from requires one argument");};
      let source=self.infer(value)?;
      if !matches!(source,ValueShape::Array(_,_)|ValueShape::Slice(_)){return fail("vec_from requires an array or slice");}
      let result=ValueShape::Vector(Box::new(source.sequence_element().map_err(|e|Error(e.0))?.clone()));
      vector_element(&result)?;return Ok(result);
     }
     "vec_clone"=>{
      let [value]=arguments.as_slice() else{return fail("vec_clone requires one argument");};
      let result=self.infer(value)?;vector_element(&result)?;return Ok(result);
     }
     "vec_pop"|"vec_remove"=>{
      let arity=if name=="vec_pop"{1}else{2};
      if arguments.len()!=arity{return fail(format!("{name} requires {arity} arguments"));}
      let kind=self.local_place_kind(&arguments[0])?;let element=vector_element(&kind)?.clone();
      return Ok(if name=="vec_pop"{ValueShape::Option(Box::new(element))}else{element});
     }
     _=>{}
    }
    if crate::codecs::is_builtin(name){return self.all.get(name).and_then(|signature|signature.result.clone()).ok_or_else(||Error("missing value intrinsic".into()));}
    if let Some((owner,_))=name.rsplit_once("::"){
     let kind=self.named_shape(owner)?;
     variant(&kind,name)?;
     return Ok(kind);
    }
    self.all.get(name).and_then(|s|s.result.clone()).ok_or_else(||
     Error(format!("cannot infer nested constructor or unit function {name}"))
    )
   }
  }
 }
 fn match_condition(&mut self,source:Reg,pattern:&Pattern)->Result<Option<Reg>>{
  let source_kind=self.kind(source)?.clone();
  match pattern{
   Pattern::Wildcard=>Ok(None),
   Pattern::Variant{name,..}=>{
    let which=variant(&source_kind,name)?;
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
     let v=variant(&source_kind,name)?;
     let child=slot(&source_kind,v)?;
     if child.is_some()!=binding.is_some(){
      return fail("nested match binding arity mismatch");
     }
     let tag=source_kind.variant_slot(v).map_err(|e|Error(e.0))?.tag;
     if !tags.insert(tag){return fail("duplicate nested match variant");}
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
   ValueShape::Enum{variants,..}=>tags.len()==variants.len(),
   ValueShape::Bool=>bools.len()==2,
   ValueShape::I64|ValueShape::U64|ValueShape::Struct{..}|
   ValueShape::Text|ValueShape::HeapText|ValueShape::Vector(_)|ValueShape::Array(_,_)|ValueShape::Slice(_)|ValueShape::Map(_)|ValueShape::Binary=>false,
  };
  if !exhaustive&&!wildcard{
   return fail("nonexhaustive nested match requires final wildcard");
  }
  if exhaustive&&wildcard{
   return fail("unreachable nested wildcard after exhaustive match");
  }
  let original=self.locals.clone();
  let mut after=None;
  let mut live=Vec::new();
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
    let which=variant(&source_kind,name)?;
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
    live.push((self.current,self.locals.clone()));
   }
   after=alternative;
   if let Some(next)=after{self.current=next;}
  }
  if let Some(next)=after{
   self.current=next;self.exit(Exit::Trap)?;
  }
  self.locals=original.clone();
  if !live.is_empty(){
   let join=self.block();
   for (tail,_) in &live{
    self.current= *tail;self.exit(Exit::Jump(join))?;
   }
   self.current=join;
   let mut names=original.keys().cloned().collect::<Vec<_>>();names.sort();
   for name in names{
    let sources=live.iter().map(|(tail,locals)|
     locals.get(&name).copied().map(|value|(*tail,value))
      .ok_or_else(||Error("missing live local at nested match join".into()))
    ).collect::<Result<Vec<_>>>()?;
    let first=sources[0].1;
    let value=if sources.iter().all(|(_,value)|*value==first){first}else{
     let kind=self.kind(first)?.clone();
     if sources.iter().any(|(_,value)|self.kind(*value).ok()!=Some(&kind)){
      return fail("nested match join has incompatible local types");
     }
     let dest=self.reg(kind);self.op(Op::Phi{dest,sources});dest
    };
    self.locals.insert(name,value);
   }
  }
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
   continue_target:Some(header),after,header_phis,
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
 fn for_statement(&mut self,name:&str,iterable:&Expr,body:&[Statement])->Result<()>{
  if self.recoverable&&!self.actor_vm{return fail("for traversal is not supported in native Actor handlers");}
  if name!="_"&&self.locals.contains_key(name){return fail("for binding shadows an existing local");}
  let kind=self.infer(iterable)?;
  if !matches!(kind,ValueShape::Array(_,_)|ValueShape::Slice(_)|ValueShape::Vector(_)|ValueShape::Map(_)|ValueShape::Binary){
   return fail("for traversal requires an array, slice or Vec");
  }
  kind.layout().map_err(|e|Error(e.0))?;
  let child=kind.sequence_element().map_err(|e|Error(e.0))?.clone();
  let source=self.expr(iterable,&kind)?;
  // Preserve one independent value before entering the loop. Native Vec
  // writes create new buffers, so mutating the original never changes it.
  let snapshot=self.reg(kind);self.op(Op::Clone{dest:snapshot,source});
  let length=self.length(snapshot)?;
  let zero=self.expr(&Expr::Integer(0),&ValueShape::U64)?;
  let one=self.expr(&Expr::Integer(1),&ValueShape::U64)?;
  let preheader=self.current;let outer=self.locals.clone();
  let mut names=outer.keys().cloned().collect::<Vec<_>>();names.sort();
  let header=self.block();self.exit(Exit::Jump(header))?;self.current=header;
  let mut header_phis=Vec::new();
  for name in &names{
   let prior=outer[name];let dest=self.reg(self.kind(prior)?.clone());
   self.op(Op::Phi{dest,sources:vec![(preheader,prior)]});
   self.locals.insert(name.clone(),dest);header_phis.push((name.clone(),dest));
  }
  // No source-spellable hidden local is needed: index and snapshot are
  // private SSA registers verified by the same dominance rules as users.
  let index=self.reg(ValueShape::U64);self.op(Op::Phi{dest:index,sources:vec![(preheader,zero)]});
  let condition=self.reg(ValueShape::Bool);
  self.op(Op::Binary{dest:condition,op:Binary::Less,left:index,right:length});
  let body_start=self.block();let after=self.block();
  self.exit(Exit::Branch{condition,yes:body_start,no:after})?;
  let condition_end=self.current;let header_locals=self.locals.clone();
  self.loops.push(LoopFrame{continue_target:None,after,header_phis,
   continue_edges:Vec::new(),break_edges:Vec::new()});
  self.current=body_start;self.locals=header_locals.clone();
  let item=self.reg(child);self.op(Op::Index{dest:item,source:snapshot,index});
  if name!="_"{self.locals.insert(name.into(),item);}
  self.body(body)?;
  if self.blocks[self.current.0].exit.is_none(){
   let target=self.continue_target()?;let tail=self.current;let values=self.locals.clone();
   self.exit(Exit::Jump(target))?;
   self.loops.last_mut().expect("for loop frame").continue_edges.push((tail,values));
  }
  let frame=self.loops.pop().expect("balanced for lowering");
  if let Some(latch)=frame.continue_target{
   self.current=latch;self.locals=header_locals.clone();
   for name in &names{
    let sources=frame.continue_edges.iter().map(|(edge,locals)|
     locals.get(name).copied().map(|value|(*edge,value))
      .ok_or_else(||Error("for latch is missing an outer local".into()))
    ).collect::<Result<Vec<_>>>()?;
    let first=sources.first().ok_or_else(||Error("for latch has no predecessor".into()))?.1;
    let value=if sources.iter().all(|(_,value)|*value==first){first}else{
     let kind=self.kind(first)?.clone();
     if sources.iter().any(|(_,value)|self.kind(*value).ok()!=Some(&kind)){
      return fail("for latch has incompatible local types");
     }
     let dest=self.reg(kind);self.op(Op::Phi{dest,sources});dest
    };
    self.locals.insert(name.clone(),value);
   }
   let next=self.reg(ValueShape::U64);
   self.op(Op::Binary{dest:next,op:Binary::Add,left:index,right:one});
   self.exit(Exit::Jump(header))?;
   for (name,dest) in &frame.header_phis{
    let value=self.locals[name];
    let phi=self.blocks[header.0].operations.iter_mut()
     .find(|op|matches!(op,Op::Phi{dest:r,..} if *r==*dest)).expect("for header Phi");
    let Op::Phi{sources,..}=phi else{unreachable!()};sources.push((latch,value));
   }
   let phi=self.blocks[header.0].operations.iter_mut()
    .find(|op|matches!(op,Op::Phi{dest,..} if *dest==index)).expect("for index Phi");
   let Op::Phi{sources,..}=phi else{unreachable!()};sources.push((latch,next));
  }
  self.current=after;self.locals=header_locals.clone();
  let mut exits=vec![(condition_end,header_locals)];exits.extend(frame.break_edges);
  for name in names{
   let sources=exits.iter().map(|(edge,locals)|
    locals.get(&name).copied().map(|value|(*edge,value))
     .ok_or_else(||Error("for exit is missing an outer local".into()))
   ).collect::<Result<Vec<_>>>()?;
   let first=sources[0].1;
   let value=if sources.iter().all(|(_,value)|*value==first){first}else{
    let kind=self.kind(first)?.clone();
    if sources.iter().any(|(_,value)|self.kind(*value).ok()!=Some(&kind)){
     return fail("for exit has incompatible local types");
    }
    let dest=self.reg(kind);self.op(Op::Phi{dest,sources});dest
   };
   self.locals.insert(name,value);
  }
  Ok(())
 }
 fn continue_target(&mut self)->Result<Block>{
  let frame=self.loops.last().ok_or_else(||Error("continue outside a loop".into()))?;
  if let Some(target)=frame.continue_target{return Ok(target);}
  let target=self.block();self.loops.last_mut().expect("loop frame").continue_target=Some(target);Ok(target)
 }
 fn ret(&mut self,reply:Option<Reg>)->Result<()>{
  if !self.recoverable{
   let retained=self.retained.as_ref().map(|retained|retained.names.iter().map(|name|
    self.locals.get(name).copied().ok_or_else(||Error(format!("missing live session binding {name}")))
   ).collect::<Result<Vec<_>>>()).transpose()?;
   self.exit(match reply{
    Some(r)=>Exit::Return(r),None=>Exit::ReturnUnit
   })?;
   if let Some(values)=retained{
    self.retained.as_mut().expect("retained return requested").returns.push(session::ReturnSite{block:self.current,values});
   }
   return Ok(());
  }
  let mut values=Vec::with_capacity(self.capture_names.len());
  for name in &self.capture_names{
   values.push(*self.locals.get(name).ok_or_else(||
    Error(format!("missing live Actor state register {name}"))
   )?);
  }
  self.exit(Exit::ReturnCaptured{reply,values})
 }
 fn assignment_path<'a>(expr:&'a Expr,path:&mut Vec<PlaceStep<'a>>)->Result<String>{
  match expr{
   Expr::Group(inner)=>Self::assignment_path(inner,path),
   Expr::Variable(name)=>Ok(name.clone()),
   Expr::Field{base,name}=>{
    let root=Self::assignment_path(base,path)?;
    path.push(PlaceStep::Field(name));Ok(root)
   }
   Expr::Index{base,index}=>{
    let root=Self::assignment_path(base,path)?;
    path.push(PlaceStep::Index(index));Ok(root)
   }
   _=>fail("mutation target must be a stable local, field or indexed place"),
  }
 }
 fn assigned_value(&mut self,old:Reg,path:&[PlaceStep<'_>],operator:&str,right:&Expr)
  ->Result<Reg>{
  let expected=self.kind(old)?.clone();
  if let Some((step,rest))=path.split_first(){
   return match step{
    PlaceStep::Field(name)=>{
     let (index,child)=Self::field(&expected,name)?;
     let previous=self.reg(child);self.op(Op::Field{dest:previous,source:old,index});
     let value=self.assigned_value(previous,rest,operator,right)?;
     let dest=self.reg(expected);self.op(Op::WithField{dest,source:old,index,value});Ok(dest)
    }
    PlaceStep::Index(expr)=>{
     let child=expected.sequence_element().map_err(|e|Error(e.0))?.clone();
     let index=self.index_expr(expr)?;
     let previous=self.reg(child);self.op(Op::Index{dest:previous,source:old,index});
     let value=self.assigned_value(previous,rest,operator,right)?;
     let dest=self.reg(expected);self.op(Op::WithIndex{dest,source:old,index,value});Ok(dest)
    }
   };
  }
  let rhs=self.expr(right,&expected)?;
  if operator=="="{return Ok(rhs);}
  if !matches!(expected,ValueShape::I64|ValueShape::U64){
   return fail("nested compound assignment requires an integer field or local");
  }
  let op=match operator{
   "+="=>Binary::Add,"-="=>Binary::Subtract,
   "*="=>Binary::Multiply,"/="=>Binary::Divide,
   _=>return fail("unsupported nested compound assignment"),
  };
  let dest=self.reg(expected);
  self.op(Op::Binary{dest,op,left:old,right:rhs});Ok(dest)
 }
 fn statement(&mut self,statement:&Statement)->Result<()>{
  match statement{
   Statement::Let{name,ty,value}=>{
    if self.locals.contains_key(name){
     return fail("nested native local shadows an existing binding");
    }
    let expected=match ty{
     Some(ty)=>shape(ty,self.defs)?,None=>self.infer(value)?,
    };
    let v=self.expr(value,&expected)?;
    self.locals.insert(name.clone(),v);Ok(())
   }
   Statement::Expr(Expr::Binary{operator,left,right})
      if matches!(operator.as_str(),"="|"+="|"-="|"*="|"/=")=>{
    let mut path=Vec::new();
    let name=Self::assignment_path(left,&mut path)?;
    let old=*self.locals.get(&name).ok_or_else(||
     Error(format!("undeclared nested native assignment {name}"))
    )?;
    let updated=self.assigned_value(old,&path,operator,right)?;
    if self.locals.get(&name)!=Some(&old){
     return fail("indexed assignment cannot also mutate its Vec binding inside bounds or value");
    }
    self.locals.insert(name,updated);
    Ok(())
   }
   Statement::Expr(Expr::Call{callee,arguments})=>{
    let Expr::Variable(name)=callee.as_ref() else{
     return fail("nested native statement requires direct call");
    };
    if matches!(name.as_str(),"map_put"|"map_remove"|"map_clear"|"binary_push"|"binary_extend"|"binary_clear"){
     self.collection_mutation(name,arguments)?;return Ok(());
    }
    if name=="assert"{
     if arguments.len()!=1{return fail("assert expects one bool argument");}
     let condition=self.expr(&arguments[0],&ValueShape::Bool)?;
     let passed=self.block();let failed=self.block();
     self.exit(Exit::Branch{condition,yes:passed,no:failed})?;
     self.current=failed;self.exit(Exit::Trap)?;
     self.current=passed;return Ok(());
    }
    if matches!(name.as_str(),"vec_push"|"vec_insert"|"vec_reserve"|"vec_clear"|"vec_pop"|"vec_remove"|
      "vec_extend"|"vec_truncate"|"vec_reverse"|"vec_swap"){
     self.vector_mutation(name,arguments)?;return Ok(());
    }
    if matches!(name.as_str(),"str_push"|"str_insert"|"str_remove_range"|"str_replace_range"|"str_truncate"|"str_clear"){
     self.text_mutation(name,arguments)?;return Ok(());
    }
    if matches!(name.as_str(),"len"|"clone"|"str_len"|"str_eq"|"str_concat"|"str_slice"|"str_clone"|
      "str_contains"|"str_starts_with"|"str_ends_with"|"str_find"|"str_is_empty"|
      "vec_from"|"vec_clone"|"vec_capacity"|"vec_is_empty"|"map_get"|"map_has"|"map_is_empty"|"binary_new"|"binary_concat"|"binary_slice"){
     let expression=Expr::Call{callee:callee.clone(),arguments:arguments.clone()};
     let expected=self.infer(&expression)?;self.expr(&expression,&expected)?;return Ok(());
    }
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
   Statement::For{name,iterable,body}=>self.for_statement(name,iterable,body),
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
    let target=self.continue_target()?;
    let edge=self.current;
    let values=self.locals.clone();
    self.exit(Exit::Jump(target))?;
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
  self.body_tail(body,false)
 }
 // Only the function body has an implicit return. Branches, loops and
 // ordinary blocks keep their statement semantics, just as in HIR and
 // the scalar/tagged backends.
 fn body_tail(&mut self,body:&[Statement],tail_returns:bool)->Result<()>{
  for (index,statement) in body.iter().enumerate(){
   if self.blocks[self.current.0].exit.is_some(){
    return fail("unreachable nested native statement");
   }
   if tail_returns&&index+1==body.len(){
    if let (Some(expected),Statement::Expr(expr))=
       (self.signature.result.clone(),statement){
     let value=self.expr(expr,&expected)?;
     self.ret(Some(value))?;
     continue;
    }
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
 for kind in function.kinds.iter().chain(&function.signature.parameters)
  .chain(function.signature.result.iter()).chain(&function.captures){
  kind.layout().map_err(|error|Error(error.0))?;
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
   for r in defined_registers(op){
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
     if !matches!(value,Value::I64(_)|Value::U64(_)|Value::Bool(_)|Value::Text(_))||
        expected.validate_value(value).is_err(){
      return fail("nested constant has wrong scalar register type");
     }
    }
    Op::Array{dest,elements}=>{
     let expected=kind(*dest)?;
     expected.layout().map_err(|e|Error(e.0))?;
     let ValueShape::Array(child,count)=expected else{return fail("array MIR requires array destination");};
     if elements.len()!=*count{return fail("array MIR element count mismatch");}
     for &element in elements{
      if kind(element)?!=child.as_ref(){return fail("array MIR element type mismatch");}
      used.push(element);
     }
    }
    Op::Index{dest,source,index}|Op::WithIndex{dest,source,index,..}=>{
     let parent=kind(*source)?;
     parent.layout().map_err(|e|Error(e.0))?;
     let child=parent.sequence_element().map_err(|e|Error(e.0))?;
     if !matches!(kind(*index)?,ValueShape::I64|ValueShape::U64){return fail("sequence MIR index must be integer");}
     match op{
      Op::Index{..} if kind(*dest)?!=child=>return fail("sequence MIR result type mismatch"),
      Op::WithIndex{value,..}=>{
       if matches!(parent,ValueShape::Map(_)|ValueShape::Binary){return fail("Map/Binary index assignment is not supported");}
       if kind(*dest)?!=parent || kind(*value)?!=child{return fail("sequence MIR update type mismatch");}
       used.push(*value);
      }
      _=>{}
     }
     used.extend([*source,*index]);
    }
    Op::Slice{dest,source,start,end}=>{
     let parent=kind(*source)?;
     if matches!(parent,ValueShape::Map(_)){return fail("Map slicing is not supported");}
     let expected=match parent{
      ValueShape::Text=>ValueShape::Text,
      ValueShape::HeapText=>ValueShape::HeapText,
      ValueShape::Binary=>ValueShape::Binary,
      ValueShape::Vector(element)=>ValueShape::Vector(element.clone()),
      _=>ValueShape::Slice(Box::new(parent.sequence_element().map_err(|e|Error(e.0))?.clone())),
     };
     if kind(*dest)?!=&expected || [start,end].iter().any(|r|
      !matches!(kind(**r),Ok(ValueShape::I64|ValueShape::U64))
     ){return fail("slice MIR bounds or result type mismatch");}
     parent.layout().map_err(|e|Error(e.0))?;
     expected.layout().map_err(|e|Error(e.0))?;
     used.extend([*source,*start,*end]);
    }
    Op::Len{dest,source}=>{
     if kind(*dest)?!=&ValueShape::U64 ||
      !matches!(kind(*source)?,ValueShape::Array(_,_)|ValueShape::Slice(_)|ValueShape::Text|ValueShape::HeapText|ValueShape::Vector(_)|ValueShape::Map(_)|ValueShape::Binary){
      return fail("length MIR requires sequence input and u64 output");
     }
     kind(*source)?.layout().map_err(|e|Error(e.0))?;
     used.push(*source);
    }
    Op::TextConcat{dest,left,right}=>{
     let output=kind(*dest)?;
     if !matches!(output,ValueShape::Text|ValueShape::HeapText)||
      kind(*left)?!=output||kind(*right)?!=output{
      return fail("String concatenation requires String inputs and output");
     }
     used.extend([*left,*right]);
    }
    Op::TextClone{dest,source}=>{
     let output=kind(*dest)?;
     if !matches!(output,ValueShape::Text|ValueShape::HeapText)||kind(*source)?!=output{
      return fail("String clone requires matching String input and output");
     }
     used.push(*source);
    }
    Op::TextSplice{dest,source,start,end,replacement}=>{
     if [dest,source,replacement].iter().any(|r|kind(**r)!=Ok(&ValueShape::HeapText))||
       [start,end].iter().any(|r|!matches!(kind(**r),Ok(ValueShape::I64|ValueShape::U64))){
      return fail("String splice requires String input, replacement and result with integer bounds");
     }
     used.extend([*source,*start,*end,*replacement]);
    }
    Op::TextTruncate{dest,source,length}=>{
     if kind(*dest)?!=&ValueShape::HeapText||kind(*source)?!=&ValueShape::HeapText||
       !matches!(kind(*length)?,ValueShape::I64|ValueShape::U64){
      return fail("String truncation requires String input and output with integer length");
     }
     used.extend([*source,*length]);
    }
    Op::TextQuery{dest,source,needle,query}=>{
     let expected=if *query==TextQuery::Find{ValueShape::Option(Box::new(ValueShape::U64))}else{ValueShape::Bool};
     if kind(*dest)?!=&expected||kind(*source)?!=&ValueShape::HeapText||kind(*needle)?!=&ValueShape::HeapText{
      return fail("String query operands or result have wrong types");
     }
     used.extend([*source,*needle]);
    }
    Op::Clone{dest,source}=>{
     if kind(*dest)?!=kind(*source)?{return fail("clone requires exactly matching source and destination types");}
     used.push(*source);
    }
    Op::MapNew{dest}=>{kind(*dest)?.map_parts().map_err(|e|Error(e.0))?;}
    Op::MapPut{dest,source,key,value}=>{
     let input=kind(*source)?;let (key_kind,value_kind)=input.map_parts().map_err(|e|Error(e.0))?;
     if kind(*dest)?!=input||kind(*key)?!=key_kind||kind(*value)?!=value_kind{return fail("MapPut operand or result type mismatch");}
     used.extend([*source,*key,*value]);
    }
    Op::MapGet{dest,source,key}=>{
     let (key_kind,value_kind)=kind(*source)?.map_parts().map_err(|e|Error(e.0))?;
     if kind(*key)?!=key_kind||kind(*dest)?!=&ValueShape::Option(Box::new(value_kind.clone())){
      return fail("MapGet key or Option payload type mismatch");
     }
     used.extend([*source,*key]);
    }
    Op::MapRemove{dest,updated,source,key}=>{
     let input=kind(*source)?;let (key_kind,value_kind)=input.map_parts().map_err(|e|Error(e.0))?;
     if kind(*updated)?!=input||kind(*key)?!=key_kind||kind(*dest)?!=&ValueShape::Option(Box::new(value_kind.clone())){
      return fail("MapRemove key, updated Map or Option payload type mismatch");
     }
     used.extend([*source,*key]);
    }
    Op::BinaryNew{dest}=>{
     if kind(*dest)?!=&ValueShape::Binary{return fail("BinaryNew requires Binary destination");}
    }
    Op::BinaryPush{dest,source,value}=>{
     if kind(*dest)?!=&ValueShape::Binary||kind(*source)?!=&ValueShape::Binary||
       !matches!(kind(*value)?,ValueShape::I64|ValueShape::U64){return fail("BinaryPush requires Binary input/output and integer byte");}
     used.extend([*source,*value]);
    }
    Op::BinaryConcat{dest,left,right}=>{
     if [dest,left,right].iter().any(|r|kind(**r)!=Ok(&ValueShape::Binary)){
      return fail("BinaryConcat requires Binary inputs and output");
     }
     used.extend([*left,*right]);
    }
    Op::VecNew{dest,capacity}=>{
     vector_element(kind(*dest)?)?;
     if !matches!(kind(*capacity)?,ValueShape::I64|ValueShape::U64){return fail("Vec capacity must be integer");}
     used.push(*capacity);
    }
    Op::VecFrom{dest,source}=>{
     let element=vector_element(kind(*dest)?)?;
     let input=kind(*source)?;
     if !matches!(input,ValueShape::Array(_,_)|ValueShape::Slice(_))||
      input.sequence_element().map_err(|error|Error(error.0))?!=element{
      return fail("Vec conversion requires a matching array/slice source");
     }
     used.push(*source);
    }
    Op::VecClone{dest,source}|Op::VecClear{dest,source}|Op::VecReverse{dest,source}=>{
     vector_element(kind(*source)?)?;
     if kind(*dest)?!=kind(*source)?{return fail("Vec operation result type mismatch");}
     used.push(*source);
    }
    Op::VecPush{dest,source,value}|Op::VecInsert{dest,source,value,..}=>{
     let element=vector_element(kind(*source)?)?;
     if kind(*dest)?!=kind(*source)?||kind(*value)?!=element{return fail("Vec insertion type mismatch");}
     used.extend([*source,*value]);
     if let Op::VecInsert{index,..}=op{
      if !matches!(kind(*index)?,ValueShape::I64|ValueShape::U64){return fail("Vec insertion index must be integer");}
      used.push(*index);
     }
    }
    Op::VecReserve{dest,source,additional}=>{
     vector_element(kind(*source)?)?;
     if kind(*dest)?!=kind(*source)?||!matches!(kind(*additional)?,ValueShape::I64|ValueShape::U64){
      return fail("Vec reserve result or additional capacity type mismatch");
     }
     used.extend([*source,*additional]);
    }
    Op::VecExtend{dest,source,other}=>{
     let element=vector_element(kind(*source)?)?;let input=kind(*other)?;
     if kind(*dest)?!=kind(*source)?||
       !matches!(input,ValueShape::Array(_,_)|ValueShape::Slice(_)|ValueShape::Vector(_))||
       input.sequence_element().map_err(|e|Error(e.0))?!=element{
      return fail("Vec extension requires an exactly matching array, slice or Vec element type");
     }
     input.layout().map_err(|e|Error(e.0))?;used.extend([*source,*other]);
    }
    Op::VecTruncate{dest,source,length}=>{
     vector_element(kind(*source)?)?;
     if kind(*dest)?!=kind(*source)?||!matches!(kind(*length)?,ValueShape::I64|ValueShape::U64){
      return fail("Vec truncation result or length type mismatch");
     }
     used.extend([*source,*length]);
    }
    Op::VecSwap{dest,source,left,right}=>{
     vector_element(kind(*source)?)?;
     if kind(*dest)?!=kind(*source)?||[left,right].iter().any(|r|
       !matches!(kind(**r),Ok(ValueShape::I64|ValueShape::U64))
     ){return fail("Vec swap result or index type mismatch");}
     used.extend([*source,*left,*right]);
    }
    Op::VecPop{dest,updated,source}|Op::VecRemove{dest,updated,source,..}=>{
     let element=vector_element(kind(*source)?)?;
     if kind(*updated)?!=kind(*source)?{return fail("Vec extraction updated binding has wrong type");}
     let expected=if matches!(op,Op::VecPop{..}){ValueShape::Option(Box::new(element.clone()))}else{element.clone()};
     if kind(*dest)?!=&expected{return fail("Vec extraction result has wrong type");}
     used.push(*source);
     if let Op::VecRemove{index,..}=op{
      if !matches!(kind(*index)?,ValueShape::I64|ValueShape::U64){return fail("Vec removal index must be integer");}
      used.push(*index);
     }
    }
    Op::Capacity{dest,source}=>{
     vector_element(kind(*source)?)?;
     if kind(*dest)?!=&ValueShape::U64{return fail("Vec capacity result must be u64");}
     used.push(*source);
    }
    Op::Record{dest,fields}=>{
     let ValueShape::Struct{fields:expected,..}=kind(*dest)? else{
      return fail("nested Record destination must be a struct");
     };
     if fields.len()!=expected.len(){return fail("nested Record field count mismatch");}
     for (&value,(_,expected)) in fields.iter().zip(expected){
      if kind(value)?!=expected{return fail("nested Record field type mismatch");}
      used.push(value);
     }
    }
    Op::Field{dest,source,index}=>{
     let (_,expected)=kind(*source)?.field_slot(*index).map_err(|e|Error(e.0))?;
     if kind(*dest)?!=expected{return fail("nested Field result type mismatch");}
     used.push(*source);
    }
    Op::WithField{dest,source,index,value}=>{
     let parent=kind(*source)?;
     let (_,expected)=parent.field_slot(*index).map_err(|e|Error(e.0))?;
     if kind(*dest)?!=parent || kind(*value)?!=expected{
      return fail("nested WithField source, destination or field type mismatch");
     }
     used.extend([*source,*value]);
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
       !matches!(kind(*left)?,ValueShape::I64|ValueShape::U64|ValueShape::Bool|ValueShape::Text|ValueShape::HeapText){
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
       if !matches!(lhs,ValueShape::I64|ValueShape::U64|ValueShape::Bool|ValueShape::Text|ValueShape::HeapText)||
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
 lower_captures_profile(program,captures,false)
}
/// Interpreter-only captured state profile. Collection loops and
/// comprehensions become ordinary fuel-budgeted MIR blocks; no native ABI
/// or synchronous helper-call safety is implied by this entry point.
pub fn lower_vm_with_captures(
 program:&Program,captures:&HashMap<String,Vec<String>>
)->Result<Vec<Function>>{
 lower_captures_profile(program,captures,true)
}
fn lower_captures_profile(
 program:&Program,captures:&HashMap<String,Vec<String>>,actor_vm:bool
)->Result<Vec<Function>>{
 lower_profiles(program,captures,actor_vm,None).map(|(functions,_)|functions)
}
fn lower_profiles(
 program:&Program,captures:&HashMap<String,Vec<String>>,actor_vm:bool,
 retained:Option<(&str,&[String])>
)->Result<(Vec<Function>,Vec<session::ReturnSite>)>{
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
 let mut result=Vec::new();let mut returns=Vec::new();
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
   captured.push(shape(&param.ty,&program.types)?);
  }
  let mut builder=Lower{
   signature:signature.clone(),all:&signatures,defs:&program.types,
   parameters:Vec::new(),kinds:Vec::new(),
   blocks:vec![BasicBlock{operations:Vec::new(),exit:None}],
   current:Block(0),locals:HashMap::new(),loops:Vec::new(),
   capture_names,recoverable,actor_vm,
   retained:retained.filter(|(entry,_)|*entry==f.name).map(|(_,names)|Retained{names:names.to_vec(),returns:Vec::new()}),
  };
  for (p,ty) in f.params.iter().zip(&signature.parameters){
   let r=builder.reg(ty.clone());
   builder.parameters.push(r);
   if builder.locals.insert(p.name.clone(),r).is_some(){
    return fail("duplicate nested native parameter");
   }
  }
  builder.body_tail(&f.body,true)?;
  if builder.blocks[builder.current.0].exit.is_none(){
   if signature.result.is_none(){
    builder.ret(None)?;
   }else{return fail("nested native function has missing return path");}
  }
  if let Some(retained)=builder.retained.take(){returns.extend(retained.returns);}
  let lowered=Function{
   name:f.name.clone(),signature,
   parameters:builder.parameters,kinds:builder.kinds,blocks:builder.blocks,
   captures:captured,recoverable,
  };
  verify(&lowered,&signatures)?;
  result.push(lowered);
 }
 Ok((result,returns))
}

#[cfg(test)]
mod tests{
 use super::*;
 use ucellc_parser::parse;
 #[test]
 fn arrays_snapshot_slices_and_text_operations_lower_to_typed_values(){
  let program=parse(r#"
   struct Bucket{values:[u64;3]}
   fn position()->i64{return 1;}
   fn replacement()->u64{return 9;}
   fn snapshot()->[u64]{
    let bucket:Bucket=Bucket{values:[1,2,3]};
    bucket.values[position()]+=replacement();
    let view:[u64]=bucket.values[0..2];
    bucket.values[0]=7;
    return view;
   }
   fn text(value:String)->String{
    let joined:String=str_concat(value,"中");
    return joined[0..str_len(joined)];
   }
   fn main()->u64{
    let view:[u64]=snapshot();
    let value:String=text("你");
    print(value);
    print_bool(str_eq(value,"你中"));
    print_bool(value!="");
    return len(view)+str_len(value);
   }
  "#).unwrap();
  let functions=lower(&program).unwrap();
  let snapshot=functions.iter().find(|f|f.name=="snapshot").unwrap();
  let ops=snapshot.blocks.iter().flat_map(|b|&b.operations).collect::<Vec<_>>();
  let calls=ops.iter().filter_map(|op|match op{Op::Call{name,..}=>Some(name.as_str()),_=>None}).collect::<Vec<_>>();
  assert_eq!(calls,["position","replacement"]);
  let index=ops.iter().find_map(|op|match op{Op::Index{index,..}=>Some(*index),_=>None}).unwrap();
  assert!(ops.iter().any(|op|matches!(op,Op::WithIndex{index:used,..} if *used==index)));
  assert!(ops.iter().any(|op|matches!(op,Op::Slice{..})));
  assert!(ops.iter().any(|op|matches!(op,Op::WithField{..})));
  let text=functions.iter().find(|f|f.name=="text").unwrap();
  assert_eq!(text.signature.result,Some(ValueShape::HeapText));
  assert!(text.blocks.iter().flat_map(|b|&b.operations).any(|op|matches!(op,Op::TextConcat{..})));
 }
 #[test]
 fn sequence_operations_reject_wrong_elements_bounds_sources_and_intrinsic_shadowing(){
  for source in [
   "fn main(){let a:[u64;2]=[1];}",
   "fn main(){let a:[u64;2]=[1,true];}",
   "fn main(){let a:[u64;2]=[1,2];let n:u64=a[true];}",
   "fn main(){let text:String=\"abc\";let n:u64=text[0];}",
   "fn main(){let a:[u64;2]=[1,2];let s:[u64]=a[true..1];}",
   "fn main(){str_slice(7,0,1);}",
   "fn main(){str_concat(\"a\",false);}",
   "fn main(){len(7);}",
   "fn main(){str_len([1,2]);}",
   "fn len(value:u64)->u64{return value;}",
   "fn str_eq(a:u64,b:u64)->bool{return true;}",
  ]{
   assert!(lower(&parse(source).unwrap()).is_err(),"accepted {source}");
  }
  let oversized=format!("fn main(){{print(\"{}\");}}","x".repeat(crate::sum_layout::MAX_HEAP_BYTES+1));
  assert!(lower(&parse(&oversized).unwrap()).is_err());
 }
 #[test]
 fn zero_length_arrays_and_inferred_sequence_literals_keep_exact_shapes(){
  let functions=lower(&parse("fn empty()->[u64;0]{let a:[u64;0]=[];return a;} fn main()->u64{let a=[1,2];let s=a[..];return len(empty())+len(s);}").unwrap()).unwrap();
  assert_eq!(functions[0].signature.result,Some(ValueShape::Array(Box::new(ValueShape::U64),0)));
  assert!(functions[0].blocks.iter().flat_map(|b|&b.operations).any(|op|
   matches!(op,Op::Array{elements,..} if elements.is_empty())));
 }
 #[test]
 fn named_struct_fields_enum_payloads_and_loop_phis_lower_to_typed_ssa(){
  let source=r#"
   struct Inner{count:u64,active:bool}
   struct Outer{inner:Inner,tag:u64}
   enum Choice{Empty,Point(Outer),Number(u64)}
   fn first()->u64{return 3;}
   fn second()->Inner{return Inner{active:true,count:7};}
   fn make()->Outer{return Outer{tag:first(),inner:second()};}
   fn run(flag:bool)->Choice{
    let value:Outer=make();
    if flag{value.inner.count+=2;}else{
     value=Outer{inner:Inner{count:9,active:false},tag:8};
    }
    let n:u64=0;
    while n<2{value.inner.count+=1;n+=1;}
    return Choice::Point(value);
   }
   fn inspect(value:Choice)->u64{
    match value{
     Choice::Empty=>{return 0;},
     Choice::Point(point)=>{return point.inner.count;},
     Choice::Number(number)=>{return number;}
    }
   }
   fn main()->u64{return inspect(run(true));}
  "#;
  let functions=lower(&parse(source).unwrap()).unwrap();
  let make=functions.iter().find(|f|f.name=="make").unwrap();
  let calls=make.blocks.iter().flat_map(|b|&b.operations).filter_map(|op|
   match op{Op::Call{name,dest,..}=>Some((name.as_str(),*dest)),_=>None}
  ).collect::<Vec<_>>();
  assert_eq!(calls.iter().map(|(name,_)|*name).collect::<Vec<_>>(),["first","second"]);
  assert!(make.blocks.iter().flat_map(|b|&b.operations).any(|op|
   matches!(op,Op::Record{fields,..} if fields==&vec![calls[1].1,calls[0].1])
  ));
  let run=functions.iter().find(|f|f.name=="run").unwrap();
  let ops=run.blocks.iter().flat_map(|b|&b.operations).collect::<Vec<_>>();
  assert!(ops.iter().any(|op|matches!(op,Op::WithField{..})));
  assert!(ops.iter().any(|op|matches!(op,Op::Phi{dest,..}
   if matches!(run.kinds[dest.0],ValueShape::Struct{..}))));
  assert!(ops.iter().any(|op|matches!(op,Op::Make{variant:SumVariant::Named(1),..})));
  let inspect=functions.iter().find(|f|f.name=="inspect").unwrap();
  assert!(inspect.blocks.iter().flat_map(|b|&b.operations).any(|op|
   matches!(op,Op::Extract{variant:SumVariant::Named(1),..})
  ));
 }
 #[test]
 fn named_aggregate_profile_rejects_wrong_nominal_types_fields_and_patterns(){
  for source in [
   "struct A{x:u64} struct B{x:u64} fn bad()->A{return B{x:1};}",
   "struct A{x:u64,y:bool} fn bad()->A{return A{x:1};}",
   "struct A{x:u64,y:bool} fn bad()->A{return A{x:1,x:2};}",
   "struct A{x:u64} fn bad()->A{return A{y:1};}",
   "struct A{x:u64} fn bad(){let a:A=A{x:1};a.x=false;}",
   "struct A{x:u64} fn bad(){let a:A=A{x:1};a.y=2;}",
   "struct A{x:u64} fn bad()->bool{let a:A=A{x:1};return a==a;}",
   "enum A{Empty,Value(u64)} enum B{Empty,Value(u64)} fn bad()->A{return B::Empty;}",
   "enum A{Empty,Value(u64)} fn bad()->A{return A::Value(false);}",
   "enum A{Empty,Value(u64)} fn bad()->A{return A::Value;}",
   "enum A{Empty,Value(u64)} fn bad(a:A)->u64{match a{A::Empty=>{return 0;}}}",
   "enum A{Empty,Value(u64)} fn bad(a:A)->u64{match a{A::Empty=>{return 0;},A::Empty=>{return 1;},A::Value(x)=>{return x;}}}",
  ]{
   if let Ok(program)=parse(source){
    assert!(lower(&program).is_err(),"accepted {source}");
   }
  }
 }
 #[test]
 fn enum_match_fallthrough_merges_struct_and_enum_locals_without_leaking_bindings(){
  let source=r#"
   struct Point{x:u64}
   enum Choice{Empty,Value(Point),Count(u64)}
   fn run(value:Choice)->u64{
    let point:Point=Point{x:0};
    let selected:Choice=Choice::Empty;
    match value{
     Choice::Empty=>{point.x=1;selected=Choice::Count(2);},
     Choice::Value(inner)=>{point=inner;selected=Choice::Value(inner);},
     Choice::Count(number)=>{return number;}
    }
    print_u64(point.x);
    match selected{
     Choice::Empty=>{return 0;},
     Choice::Value(inner)=>{return inner.x;},
     Choice::Count(number)=>{return number;}
    }
   }
   fn main()->u64{return run(Choice::Empty);}
  "#;
  let functions=lower(&parse(source).unwrap()).unwrap();
  let run=&functions[0];
  let phis=run.blocks.iter().flat_map(|b|&b.operations).filter_map(|op|
   match op{Op::Phi{dest,..}=>Some(&run.kinds[dest.0]),_=>None}
  ).collect::<Vec<_>>();
  assert!(phis.iter().any(|kind|matches!(kind,ValueShape::Struct{..})));
  assert!(phis.iter().any(|kind|matches!(kind,ValueShape::Enum{..})));
  let leaked=source.replace("print_u64(point.x);","print_u64(inner.x);");
  assert!(lower(&parse(&leaked).unwrap()).is_err());
 }
 #[test]
 fn numeric_output_intrinsics_are_typed_reserved_unit_calls(){
  let program=parse("struct Point{x:i64,flag:bool} fn main(){let p:Point=Point{x:-3,flag:true};print_i64(p.x);print_u64(18446744073709551615);print_bool(p.flag);}").unwrap();
  let functions=lower(&program).unwrap();
  let names=functions[0].blocks.iter().flat_map(|b|&b.operations).filter_map(|op|
   match op{Op::CallUnit{name,..}=>Some(name.as_str()),_=>None}
  ).collect::<Vec<_>>();
  assert_eq!(names,["print_i64","print_u64","print_bool"]);
  for source in [
   "fn print_u64(value:u64){}",
   "fn main(){print_i64(true);}",
   "fn main()->i64{return print_i64(1);}",
  ]{assert!(lower(&parse(source).unwrap()).is_err());}
 }
 #[test]
 fn verifier_rejects_forged_record_field_and_update_instructions(){
  let program=parse("struct Point{x:u64,active:bool} fn main()->u64{let p:Point=Point{x:7,active:true};p.x=9;return p.x;}").unwrap();
  let functions=lower(&program).unwrap();
  let all=symbols(&functions);
  let function=&functions[0];
  for which in 0..4{
   let mut forged=function.clone();
   let op=forged.blocks.iter_mut().flat_map(|b|&mut b.operations).find(|op|
    matches!((which,op),(0,Op::Record{..})|(1,Op::Field{..})|
     (2,Op::WithField{..})|(3,Op::Record{..}))
   ).unwrap();
   match op{
    Op::Record{fields,..} if which==0=>{fields.pop();},
    Op::Record{fields,..}=>fields.swap(0,1),
    Op::Field{index,..}=>*index=99,
    Op::WithField{index,..}=>*index=1,
    _=>unreachable!(),
   }
   assert!(verify(&forged,&all).is_err());
  }
  let mut forged=function.clone();
  let later=forged.blocks.iter().flat_map(|b|&b.operations).find_map(|op|
   match op{Op::Const{dest,value:Value::U64(9)}=>Some(*dest),_=>None}
  ).unwrap();
  let op=forged.blocks.iter_mut().flat_map(|b|&mut b.operations)
   .find(|op|matches!(op,Op::Record{..})).unwrap();
  let Op::Record{fields,..}=op else{unreachable!()};
  fields[0]=later;
  assert!(verify(&forged,&all).unwrap_err().0.contains("precedes same-block definition"));
  let mut forged=function.clone();
  let op=forged.blocks.iter_mut().flat_map(|b|&mut b.operations)
   .find(|op|matches!(op,Op::WithField{..})).unwrap();
  let Op::WithField{dest,source,..}=op else{unreachable!()};
  *dest= *source;
  assert!(verify(&forged,&all).unwrap_err().0.contains("defined multiple times"));
 }
 #[test]
 fn record_and_qualified_enum_locals_can_infer_their_nominal_type(){
  let program=parse("struct Point{x:u64} enum Choice{Empty,Value(Point)} fn main()->u64{let p=Point{x:7};let c=Choice::Value(p);match c{Choice::Empty=>{return 0;},Choice::Value(inner)=>{return inner.x;}}}").unwrap();
  assert!(lower(&program).is_ok());
  let untyped=parse("fn main(){let value=Some(1);}").unwrap();
  assert!(lower(&untyped).is_err());
 }
 fn symbols(functions:&[Function])->HashMap<String,Signature>{
  functions.iter().map(|f|(f.name.clone(),f.signature.clone())).collect()
 }
 #[test]
 fn implicit_tail_returns_preserve_recursive_and_scalar_result_types(){
  let program=parse(r#"
   fn wrap(value:u64)->Option<Result<u64,bool>>{Some(Ok(value))}
   fn forward(value:u64)->Option<Result<u64,bool>>{wrap(value)}
   fn local(value:Option<Result<u64,bool>>)->Option<Result<u64,bool>>{
    let result:Option<Result<u64,bool>>=value;
    result
   }
   fn difference(value:u64)->u64{value-7}
   fn empty()->Option<Result<u64,bool>>{None}
   fn explicit_empty()->Option<Result<u64,bool>>{return None;}
  "#).unwrap();
  let functions=lower(&program).unwrap();
  let table=symbols(&functions);
  for f in &functions{
   verify(f,&table).unwrap();
   assert!(f.blocks.iter().any(|block|matches!(block.exit,Some(Exit::Return(_)))));
  }
 }
 #[test]
 fn implicit_tail_return_captures_updated_actor_state(){
  let program=parse(r#"
   fn update(current:Option<Result<u64,bool>>,next:Option<Result<u64,bool>>)
      ->Option<Result<u64,bool>>{
    current=next;
    current
   }
  "#).unwrap();
  let captures=HashMap::from([("update".into(),vec!["current".into()])]);
  let f=lower_with_captures(&program,&captures).unwrap().remove(0);
  assert_eq!(f.blocks.last().unwrap().exit,Some(Exit::ReturnCaptured{
   reply:Some(f.parameters[1]),values:vec![f.parameters[1]],
  }));
 }
 #[test]
 fn nested_blocks_do_not_inherit_function_tail_return(){
  let program=parse(r#"
   fn helper()->i64{return 7;}
   fn value(flag:bool)->Option<Result<i64,bool>>{
    if flag{helper();}else{helper();}
    {helper();}
    Some(Ok(7))
   }
  "#).unwrap();
  let functions=lower(&program).unwrap();
  let f=&functions[1];
  // Discarded calls in the branches/block must all join the one tail
  // return, rather than returning the helper's i64 as a recursive sum.
  assert_eq!(f.blocks.iter().filter(|b|matches!(b.exit,Some(Exit::Return(_)))).count(),1);
  for source in [
   "fn wrong()->Option<Result<i64,bool>>{Some(Ok(true))}",
   "fn wrong_none()->Result<i64,bool>{None}",
   "fn missing()->Option<Result<i64,bool>>{{}}",
   "fn unreachable()->Option<Result<i64,bool>>{return None();None()}",
  ]{
   assert!(lower(&parse(source).unwrap()).is_err(),"accepted {source}");
  }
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
