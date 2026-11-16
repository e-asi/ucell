//! Closed-world, deterministic specialization of generic functions.
//!
//! Unconstrained variables accept concrete types validated against the
//! declaration/layout registry, including Owned containers and nominal ADTs.
//! Scalar/Integer/Bool bounds remain explicit restrictions. Each instance is
//! checked by the ordinary HIR/ownership pipeline after substitution; this
//! pass introduces no erased values, implicit clones or ownership exemption.
//! Concrete async instances retain their suspension flag before VM lowering.
//! Generic type declarations, Actor type generics, trait dispatch and
//! cross-CodeImage generic ABIs remain unsupported.
use std::collections::{HashMap,HashSet,VecDeque};
use ucellc_parser::{Program,Item,Function,Statement,Expr,Type,TypeDecl,MatchArm,Pattern,ComprehensionOutput,Qualifier};

#[derive(Debug,Clone,PartialEq,Eq)]
pub struct Error(pub String);
type Result<T>=std::result::Result<T,Error>;
fn fail<T>(message:impl Into<String>)->Result<T>{Err(Error(message.into()))}

/// Validate ALL template signatures, including unused functions.
/// Delayed code generation is not permission to silently accept a
/// free, unbound or unsupported type parameter in a public ABI.
const MAX_GENERIC_TYPE_DEPTH:usize=16;
// Callable layouts are materialized by the next compiler pass. Validate their
// full parameter/result trees here, while using a scalar placeholder solely
// for the pre-layout generic registry. HIR checks real environments afterward.
fn callable_placeholder(ty:&Type)->Type{
 if matches!(ty.name.as_str(),"Fn"|"Shared"){return Type{name:"u64".into(),arguments:vec![]};}
 Type{name:ty.name.clone(),arguments:ty.arguments.iter().map(callable_placeholder).collect()}
}
fn validate_concrete_callable(ty:&Type,definitions:&[TypeDecl])->Result<()>{
 fn check(t:&Type,definitions:&[TypeDecl],depth:usize)->Result<()>{
  if depth>MAX_GENERIC_TYPE_DEPTH{return fail("callable type nesting exceeds maximum depth");}
  if t.name=="Fn"&&t.arguments.is_empty(){return fail("Fn requires parameter types followed by a result");}
  if t.name=="Shared"&&t.arguments.len()!=1{return fail("Shared requires one payload type");}
  for(index,child)in t.arguments.iter().enumerate(){if t.name!="Array"||index!=1{check(child,definitions,depth+1)?;}}
  if matches!(t.name.as_str(),"Fn"|"Shared"){return Ok(());}
  let defs=definitions.iter().cloned().map(|mut d|{match &mut d{TypeDecl::Struct(s)=>for p in &mut s.fields{p.ty=callable_placeholder(&p.ty);},TypeDecl::Enum(e)=>for v in &mut e.variants{v.payload=v.payload.as_ref().map(callable_placeholder);}}d}).collect::<Vec<_>>();
  super::sum_layout::ValueShape::parse_with_defs(&callable_placeholder(t),&defs).map(|_|()).map_err(|e|Error(e.0))
 }check(ty,definitions,0)
}
fn validate_profile_type(
 ty:&Type,declared:&HashSet<String>,used:&mut HashSet<String>,definitions:&[TypeDecl]
)->Result<()>{
 fn validate(ty:&Type,declared:&HashSet<String>,
  used:&mut HashSet<String>,definitions:&[TypeDecl],depth:usize
 )->Result<()>{
  if depth>MAX_GENERIC_TYPE_DEPTH{
   return fail("generic sum type exceeds maximum nesting depth");
  }
  if declared.contains(&ty.name){
   if !ty.arguments.is_empty(){return fail("generic type variables cannot have arguments");}
   used.insert(ty.name.clone());return Ok(());
  }
  if ty.name=="Fn"{
   if ty.arguments.is_empty(){return fail("Fn requires a return type");}
   for arg in &ty.arguments{validate(arg,declared,used,definitions,depth+1)?;}return Ok(());
  }
  fn contains_variable(ty:&Type,declared:&HashSet<String>)->bool{
   declared.contains(&ty.name)||ty.arguments.iter().any(|child|contains_variable(child,declared))
  }
  if !contains_variable(ty,declared){
   return validate_concrete_callable(ty,definitions);
  }
  let count=match ty.name.as_str(){
   "Option"=>1,"Result"|"Map"=>2,
   "Slice"|"Vec"|"Shared"=>1,
   "Array"=>{
    if ty.arguments.len()!=2||!ty.arguments[1].arguments.is_empty()||
      ty.arguments[1].name.parse::<usize>().map_or(true,|n|n>32){
     return fail("generic Array requires an element and length 0..32");
    }
    return validate(&ty.arguments[0],declared,used,definitions,depth+1);
   },
   _=>return fail("generic function signatures require a supported container or declared concrete type"),
  };
  if ty.arguments.len()!=count{
   return fail("generic container has invalid type arity");
  }
  for arg in &ty.arguments{validate(arg,declared,used,definitions,depth+1)?;}
  Ok(())
 }
 validate(ty,declared,used,definitions,0)
}
/// Validate ALL template signatures, even templates not instantiated.
fn validate_template_signature(function:&Function,definitions:&[TypeDecl])->Result<()>{
 if function.type_bounds.len()!=function.type_params.len(){
  return fail("generic constraints must match declared type parameters");
 }
 for bound in &function.type_bounds{
  if !matches!(bound.as_deref(),None|Some("Scalar")|
    Some("Integer")|Some("Bool")){
   return fail(format!("unsupported built-in generic constraint: {bound:?}"));
  }
 }
 let mut declared=HashSet::new();
 for name in &function.type_params{
  if !symbol(name)||builtin_type_name(name)||name.starts_with("__ucell_")||
     !declared.insert(name.clone()){
   return fail(format!("invalid generic type parameter: {name}"));
  }
 }
 let mut used=HashSet::new();
 for parameter in &function.params{
  validate_profile_type(&parameter.ty,&declared,&mut used,definitions)?;
 }
 if let Some(result)=&function.output{
  validate_profile_type(result,&declared,&mut used,definitions)?;
 }
 for generic in &function.type_params{
  if !used.contains(generic){
   return fail(format!(
    "generic parameter {generic} must appear in arguments or the return type"
   ));
  }
 }
 Ok(())
}
const MAX_SPECIALIZATIONS:usize=256;
const PREFIX:&str="__ucell_mono_";
fn scalar(name:&str)->bool{matches!(name,"i64"|"u64"|"bool")}
fn builtin_type_name(name:&str)->bool{
 scalar(name)||matches!(name,"Shared"|"Fn"|"unit"|"String"|"string"|"Text"|"Option"|"Result"|"Array"|"Slice"|"Vec"|"Map"|"Binary"|"Json")
}
fn bound_allows(bound:Option<&str>,kind:&str)->bool{
 match bound{
  None=>concrete(kind).is_ok(),
  Some("Scalar")=>scalar(kind),
  Some("Integer")=>matches!(kind,"i64"|"u64"),
  Some("Bool")=>kind=="bool",
  _=>false,
 }
}
// This is a lossless internal descriptor, not authorization of a nominal
// type. Concrete names (including linked __ucell_type_ identities) stay
// intact; the HIR declaration registry validates their existence/layout.
fn type_name(ty:&Type)->Result<String>{
 fn canonical(ty:&Type,depth:usize)->Result<String>{
  if depth>MAX_GENERIC_TYPE_DEPTH{
   return fail("concrete generic type exceeds maximum depth");
  }
  match (ty.name.as_str(),ty.arguments.as_slice()){
   (name,[]) if scalar(name)=>Ok(name.into()),
   ("String"|"string"|"Text",[])=>Ok("String".into()),
   ("Binary",[])=>Ok("Binary".into()),
   ("Json",[])=>Ok("Json".into()),
   ("unit",[]) if depth==0=>Ok("unit".into()),
   ("Fn",args) if !args.is_empty()=>Ok(format!("Fn<{}>",args.iter().map(|t|if t.name=="unit"&&t.arguments.is_empty(){Ok("unit".into())}else{canonical(t,depth+1)}).collect::<Result<Vec<String>>>()?.join(","))),
   ("Option",[value])=>Ok(format!(
    "Option<{}>",canonical(value,depth+1)?
   )),
   ("Result",[ok,err])=>Ok(format!(
    "Result<{},{}>",canonical(ok,depth+1)?,canonical(err,depth+1)?
   )),
   ("Array",[element,length]) if length.arguments.is_empty()=>{
    let length=length.name.parse::<usize>().map_err(|_|Error("invalid array length".into()))?;
    if length>32{return fail("array length exceeds 32");}
    Ok(format!("Array<{};{length}>",canonical(element,depth+1)?))
   },
   ("Slice",[element])=>Ok(format!("Slice<{}>",canonical(element,depth+1)?)),
   ("Vec",[element])=>Ok(format!("Vec<{}>",canonical(element,depth+1)?)),
   ("Shared",[element])=>Ok(format!("Shared<{}>",canonical(element,depth+1)?)),
   ("Map",[key,value])=>Ok(format!("Map<{},{}>",canonical(key,depth+1)?,canonical(value,depth+1)?)),
   (name,[]) if !builtin_type_name(name)&&
    name.chars().all(|c|c.is_alphanumeric()||c=='_')&&!name.is_empty()=>Ok(name.into()),
   _=>fail(format!("invalid concrete generic type {}",ty.name)),
  }
 }
 let name=canonical(ty,0)?;
 if name.len()>1024{return fail("concrete generic type descriptor too long");}Ok(name)
}
fn typ(name:&str)->Type{Type{name:name.into(),arguments:Vec::new()}}
/// Parse our own canonical type spellings, including nested Result
/// commas. This is NOT the source lexer/parser: it receives only
/// internal signatures produced by type_name().
fn concrete(name:&str)->Result<Type>{
 if name.len()>1024{
  return fail("concrete generic type descriptor too long");
 }
 fn parse(name:&str,depth:usize)->Result<Type>{
  if depth>MAX_GENERIC_TYPE_DEPTH{
   return fail("concrete generic type exceeds maximum depth");
  }
  if scalar(name){return Ok(typ(name));}
  if matches!(name,"String"|"Binary"|"Json")||depth==0&&name=="unit"{return Ok(typ(name));}
  if let Some(inner)=name.strip_prefix("Fn<").and_then(|s|s.strip_suffix('>')){
   let mut nesting=0usize;let mut start=0usize;let mut args=vec![];
   for(i,c)in inner.char_indices(){match c{'<'=>nesting+=1,'>'=>{nesting=nesting.checked_sub(1).ok_or_else(||Error("unbalanced Fn descriptor".into()))?;},',' if nesting==0=>{args.push(&inner[start..i]);start=i+1;},_=>{}}}
   if nesting!=0{return fail("unbalanced Fn descriptor");}args.push(&inner[start..]);
   return Ok(Type{name:"Fn".into(),arguments:args.into_iter().map(|a|if a=="unit"{Ok(typ("unit"))}else{parse(a,depth+1)}).collect::<Result<_>>()?});
  }
  if let Some(inner)=name.strip_prefix("Array<").and_then(|s|s.strip_suffix('>')){
   let (element,length)=inner.rsplit_once(';').ok_or_else(||Error("Array descriptor requires a length".into()))?;
   let length=length.parse::<usize>().map_err(|_|Error("invalid array length".into()))?;
   if length>32{return fail("array length exceeds 32");}
   return Ok(Type{name:"Array".into(),arguments:vec![parse(element,depth+1)?,typ(&length.to_string())]});
  }
  if let Some(inner)=name.strip_prefix("Slice<").and_then(|s|s.strip_suffix('>')){
   return Ok(Type{name:"Slice".into(),arguments:vec![parse(inner,depth+1)?]});
  }
  if let Some(inner)=name.strip_prefix("Vec<").and_then(|s|s.strip_suffix('>')){
   return Ok(Type{name:"Vec".into(),arguments:vec![parse(inner,depth+1)?]});
  }
  if let Some(inner)=name.strip_prefix("Shared<").and_then(|s|s.strip_suffix('>')){return Ok(Type{name:"Shared".into(),arguments:vec![parse(inner,depth+1)?]});}
  if !matches!(name,"unit"|"String"|"Option"|"Result"|"Array"|"Slice"|"Vec"|"Map"|"Binary")&&
     !name.is_empty()&&name.chars().all(|c|c.is_alphanumeric()||c=='_'){
   return Ok(typ(name));
  }
  if let Some(inner)=name.strip_prefix("Option<")
    .and_then(|s|s.strip_suffix('>')){
   let child=parse(inner,depth+1)?;
   return Ok(Type{name:"Option".into(),arguments:vec![child]});
  }
  let pair=if name.starts_with("Map<"){Some("Map")}else if name.starts_with("Result<"){Some("Result")}else{None};
  if let Some(family)=pair{
   let inner=name.strip_prefix(format!("{family}<").as_str()).and_then(|s|s.strip_suffix('>'))
    .ok_or_else(||Error("invalid pair type descriptor".into()))?;
   let mut nesting=0usize;
   let mut separator=None;
   for (i,c) in inner.char_indices(){
    match c{
     '<'=>nesting+=1,
     '>'=>nesting=nesting.checked_sub(1).ok_or_else(||
      Error("unbalanced Result generic descriptor".into())
     )?,
     ',' if nesting==0=>{
      if separator.replace(i).is_some(){
       return fail("Result must have exactly two type arguments");
      }
     }
     _=>{},
    }
   }
   if nesting!=0{return fail("unbalanced Result generic descriptor");}
   let i=separator.ok_or_else(||
    Error("Result descriptor requires two types".into())
   )?;
   return Ok(Type{
    name:family.into(),
    arguments:vec![parse(&inner[..i],depth+1)?,
                   parse(&inner[i+1..],depth+1)?],
   });
  }
  fail(format!("invalid concrete generic type {name}"))
 }
 let parsed=parse(name,0)?;
 if type_name(&parsed)?!=name{
  return fail("noncanonical generic type descriptor");
 }
 Ok(parsed)
}
fn symbol(name:&str)->bool{
 let mut chars=name.bytes();
 chars.next().is_some_and(|c|c.is_ascii_alphabetic()||c==b'_')&&
 chars.all(|c|c.is_ascii_alphanumeric()||c==b'_')
}
fn substitute(ty:&Type,bindings:&HashMap<String,String>)->Result<Type>{
 if let Some(bound)=bindings.get(&ty.name){
  if !ty.arguments.is_empty(){return fail("generic type variable cannot have arguments");}
  return concrete(bound);
 }
 let arguments=ty.arguments.iter().enumerate().map(|(index,argument)|{
  if ty.name=="Array"&&index==1{Ok(argument.clone())}else{substitute(argument,bindings)}
 })
  .collect::<Result<Vec<_>>>()?;
 let output=Type{name:ty.name.clone(),arguments};
 type_name(&output)?; // never leak an unresolved type variable into native ABI
 Ok(output)
}
/// Substitute only completely resolved hints; a free T must never be
/// mistaken for a concrete nominal type (even if a declaration is named T).
fn resolved_hint(ty:&Type,variables:&HashSet<String>,bindings:&HashMap<String,String>)->Option<String>{
 fn unresolved(ty:&Type,variables:&HashSet<String>,bindings:&HashMap<String,String>)->bool{
  variables.contains(&ty.name)&&!bindings.contains_key(&ty.name)||
   ty.arguments.iter().any(|child|unresolved(child,variables,bindings))
 }
 if unresolved(ty,variables,bindings){return None;}
 substitute(ty,bindings).ok().and_then(|ty|type_name(&ty).ok())
}
fn specialization_component(kind:&str)->String{
 if scalar(kind){return kind.to_owned();}
 // Keep existing scalar symbols stable while encoding every other complete
 // descriptor losslessly into ASCII. Nominal names and constructor trees
 // cannot collide through underscores, punctuation or component boundaries.
 let mut encoded=format!("t{}_",kind.len());
 const HEX:&[u8;16]=b"0123456789abcdef";
 for byte in kind.bytes(){encoded.push(HEX[(byte>>4) as usize] as char);encoded.push(HEX[(byte&15) as usize] as char);}
 encoded
}
/// Bind complete concrete type trees without erasing nominal identity.
fn bind_formal(
 formal:&Type,actual:&str,variables:&HashSet<String>,
 bindings:&mut HashMap<String,String>
)->Result<()>{
 if formal.arguments.is_empty()&&variables.contains(&formal.name){
  concrete(actual)?;
  match bindings.get(&formal.name){
   Some(bound) if bound!=actual=>
    return fail(format!("conflicting inferred types for {}",formal.name)),
   _=>{bindings.insert(formal.name.clone(),actual.into());}
  }
  return Ok(());
 }
 let actual=concrete(actual)?;
 let formal_name=if matches!(formal.name.as_str(),"String"|"string"|"Text"){"String"}else{formal.name.as_str()};
 if formal_name!=actual.name||formal.arguments.len()!=actual.arguments.len(){
  return fail(format!("generic argument or return type mismatch: expected {}, got {}",formal_name,type_name(&actual)?));
 }
 for (a,b) in formal.arguments.iter().zip(actual.arguments.iter()){
  bind_formal(a,&type_name(b)?,variables,bindings)?;
 }
 Ok(())
}
/// Defer numeric and otherwise ambiguous tagged constructors until
/// the other parameters / result context bind their generic variables.
/// This is necessary for Some(Ok(7)), None() and Err(true), where
/// the default inference cannot know the entire containing sum type.
fn deferred_numeric_literal(expr:&Expr)->bool{
 match expr{
  Expr::Integer(n)=>*n>=0,
  Expr::Group(inner)=>deferred_numeric_literal(inner),
  Expr::Variable(name) if name=="None"=>true,
  Expr::Array(values)=>values.is_empty()||values.iter().any(deferred_numeric_literal),
  Expr::MapLiteral(entries)=>entries.is_empty()||entries.iter().any(|(key,value)|
   deferred_numeric_literal(key)||deferred_numeric_literal(value)),
  Expr::Comprehension{output,..}=>match output{
   ComprehensionOutput::List(head)=>deferred_numeric_literal(head),
   ComprehensionOutput::Map{key,value}=>deferred_numeric_literal(key)||deferred_numeric_literal(value),
   ComprehensionOutput::Binary(_)=>false,
  },
  Expr::Call{callee,arguments} if
    matches!(callee.as_ref(),Expr::Variable(name) if
     matches!(name.as_str(),"None"|"Ok"|"Err"))=>
   arguments.len()<=1,
  Expr::Call{callee,arguments} if arguments.len()==1&&
     matches!(callee.as_ref(),Expr::Variable(name) if matches!(name.as_str(),"Some"|"clone"))=>
   deferred_numeric_literal(&arguments[0]),
  _=>false,
 }
}
/// Detect references to template symbols through all supported
/// control-flow constructs. No caller may retain a dangling template call
/// after declarations are replaced by concrete instances.
fn contains_generic_call(body:&[Statement],templates:&HashMap<String,Function>)->bool{
 fn expr(e:&Expr,templates:&HashMap<String,Function>)->bool{
  match e{
   Expr::Call{callee,arguments}=>{
    matches!(callee.as_ref(),Expr::Variable(name) if templates.contains_key(name)||name=="fn_ref"&&matches!(arguments.first(),Some(Expr::Variable(target))if templates.contains_key(target)))||
    expr(callee,templates)||arguments.iter().any(|a|expr(a,templates))
   }
   Expr::Binary{left,right,..}=>expr(left,templates)||expr(right,templates),
   Expr::Unary{operand,..}|Expr::Group(operand)=>expr(operand,templates),
   Expr::Field{base,..}=>expr(base,templates),
   Expr::Record{fields,..}=>fields.iter().any(|(_,value)|expr(value,templates)),
   Expr::Array(values)=>values.iter().any(|value|expr(value,templates)),
   Expr::MapLiteral(values)=>values.iter().any(|(key,value)|expr(key,templates)||expr(value,templates)),
   Expr::BinaryLiteral(values)=>values.iter().any(|value|expr(value,templates)),
   Expr::Comprehension{output,qualifiers}=>{
    let head=match output{
     ComprehensionOutput::List(value)=>expr(value,templates),
     ComprehensionOutput::Map{key,value}=>expr(key,templates)||expr(value,templates),
     ComprehensionOutput::Binary(values)=>values.iter().any(|value|expr(value,templates)),
    };
    head||qualifiers.iter().any(|qualifier|match qualifier{
     Qualifier::Generate{iterable,..}|Qualifier::MapGenerate{iterable,..}|Qualifier::BinaryGenerate{iterable,..}|Qualifier::Filter(iterable)=>expr(iterable,templates),
    })
   }
   Expr::Index{base,index}=>expr(base,templates)||expr(index,templates),
   Expr::Slice{base,start,end}=>expr(base,templates)||start.as_ref().is_some_and(|s|expr(s,templates))||end.as_ref().is_some_and(|s|expr(s,templates)),
   _=>false,
  }
 }
 body.iter().any(|statement|match statement{
  Statement::Let{value,..}|Statement::Expr(value)=>expr(value,templates),
  Statement::Return(value)=>value.as_ref().is_some_and(|v|expr(v,templates)),
  Statement::Block(body)=>contains_generic_call(body,templates),
  Statement::While{condition,body}=>expr(condition,templates)||
   contains_generic_call(body,templates),
  Statement::For{iterable,body,..}=>expr(iterable,templates)||
   contains_generic_call(body,templates),
  Statement::If{condition,then_body,else_body}=>expr(condition,templates)||
    contains_generic_call(then_body,templates)||
    contains_generic_call(else_body,templates),
  Statement::Break|Statement::Continue=>false,
  Statement::Match{scrutinee,arms}=>expr(scrutinee,templates)||
    arms.iter().any(|arm|contains_generic_call(&arm.body,templates)),
 })
}

type Signature=(Vec<Type>,Option<Type>);
struct State{
 types:Vec<TypeDecl>,
 templates:HashMap<String,Function>,
 signatures:HashMap<String,Signature>,
 used_names:HashSet<String>,
 seen:HashSet<String>,
 instances:HashMap<String,(String,Vec<String>)>,
 todo:VecDeque<(String,HashMap<String,String>,String)>,
}
impl State{
 fn validate_concrete(&self,ty:&Type)->Result<()>{
  validate_concrete_callable(ty,&self.types)
 }
 fn qualifier_bindings(&self,qualifier:&Qualifier,locals:&HashMap<String,String>)->Result<Vec<(String,String)>>{
  let iterable=match qualifier{
   Qualifier::Filter(_)=>return Ok(Vec::new()),
   Qualifier::Generate{iterable,..}|Qualifier::MapGenerate{iterable,..}|Qualifier::BinaryGenerate{iterable,..}=>iterable,
  };
  let kind=self.infer(iterable,locals).ok_or_else(||Error("cannot infer comprehension generator".into()))?;
  let kind=concrete(&kind)?;
  match qualifier{
   Qualifier::Generate{name,..} if matches!(kind.name.as_str(),"Array"|"Slice"|"Vec")=>
    Ok(vec![(name.clone(),type_name(kind.arguments.first().ok_or_else(||Error("sequence has no element".into()))?)?)]),
   Qualifier::BinaryGenerate{name,..} if kind.name=="Binary"=>Ok(vec![(name.clone(),"u64".into())]),
   Qualifier::MapGenerate{key,value,..} if kind.name=="Map"&&kind.arguments.len()==2=>
    Ok(vec![(key.clone(),type_name(&kind.arguments[0])?),(value.clone(),type_name(&kind.arguments[1])?)]),
   _=>fail("comprehension generator has the wrong collection kind"),
  }
 }
 fn bind_qualifier(&self,qualifier:&Qualifier,locals:&mut HashMap<String,String>)->Result<()>{
  for (name,kind) in self.qualifier_bindings(qualifier,locals)?{
   if name=="_"{continue;}
   if locals.contains_key(&name){return fail(format!("comprehension binding shadows local {name}"));}
   locals.insert(name,kind);
  }
  Ok(())
 }
 fn enum_constructor(&self,qualified:&str)->Option<(&str,Option<&Type>)>{
  let (owner,variant)=qualified.rsplit_once("::")?;
  self.types.iter().find_map(|decl|match decl{
   TypeDecl::Enum(e) if e.name==owner=>e.variants.iter().find(|v|v.name==variant)
    .map(|v|(e.name.as_str(),v.payload.as_ref())),
   _=>None,
  })
 }
 fn infer(&self,expr:&Expr,locals:&HashMap<String,String>)->Option<String>{
  match expr{
   Expr::Integer(_)=>Some("i64".into()),
   Expr::UnsignedInteger(_)=>Some("u64".into()),
   Expr::Boolean(_)=>Some("bool".into()),
   Expr::Variable(name)=>locals.get(name).cloned().or_else(||
    self.enum_constructor(name).filter(|(_,payload)|payload.is_none())
     .map(|(owner,_)|owner.to_owned())),
   Expr::Record{name,..}=>self.types.iter().any(|decl|
    matches!(decl,TypeDecl::Struct(s) if s.name==*name)).then(||name.clone()),
   Expr::Array(values)=>{
    let element=self.infer(values.first()?,locals)?;
    values.iter().all(|v|self.infer(v,locals).as_ref()==Some(&element))
     .then(||format!("Array<{element};{}>",values.len()))
   },
   Expr::MapLiteral(values)=>{
    let (key,value)=values.first()?;Some(format!("Map<{},{}>",self.infer(key,locals)?,self.infer(value,locals)?))
   }
   Expr::BinaryLiteral(_)=>Some("Binary".into()),
   Expr::Comprehension{output,qualifiers}=>{
    let mut scope=locals.clone();
    for qualifier in qualifiers{self.bind_qualifier(qualifier,&mut scope).ok()?;}
    Some(match output{
     ComprehensionOutput::List(value)=>format!("Vec<{}>",self.infer(value,&scope)?),
     ComprehensionOutput::Map{key,value}=>format!("Map<{},{}>",self.infer(key,&scope)?,self.infer(value,&scope)?),
     ComprehensionOutput::Binary(_)=>"Binary".into(),
    })
   }
   Expr::Index{base,..}=>{
    let base=concrete(&self.infer(base,locals)?).ok()?;
    if base.name=="Binary"{return Some("u64".into());}
    if !matches!(base.name.as_str(),"Array"|"Slice"|"Vec"){return None;}
    base.arguments.first().and_then(|t|type_name(t).ok())
   },
   Expr::Slice{base,..}=>{
    let base=concrete(&self.infer(base,locals)?).ok()?;
    if matches!(base.name.as_str(),"String"|"Binary"){return Some(base.name);}
    if base.name=="Vec"{return type_name(&base).ok();}
    base.arguments.first().and_then(|t|type_name(t).ok()).map(|s|format!("Slice<{s}>"))
   },
   Expr::Group(inner)=>self.infer(inner,locals),
   Expr::Unary{operator,operand}=>match operator.as_str(){
    "!"=>Some("bool".into()),"-"|"await"=>self.infer(operand,locals),
    "try"=>{
     let family=concrete(&self.infer(operand,locals)?).ok()?;
     if !matches!(family.name.as_str(),"Option"|"Result"){return None;}
     family.arguments.first().and_then(|payload|type_name(payload).ok())
    }
    _=>None
   },
   Expr::Binary{operator,left,right}=>match operator.as_str(){
    "=="|"!="|"<"|"<="|">"|">="|"&&"|"||"=>Some("bool".into()),
    "="|"+="|"-="|"*="|"/="=>self.infer(left,locals),
    "+"|"-"|"*"|"/"|"%"=>self.infer(left,locals)
      .or_else(||self.infer(right,locals)),
    _=>None,
   },
   Expr::Call{callee,arguments}=>{
    if let Some(t)=self.infer(callee,locals).and_then(|t|concrete(&t).ok()).filter(|t|t.name=="Fn"){return t.arguments.last().and_then(|t|type_name(t).ok());}
    let Expr::Variable(name)=callee.as_ref() else{return None;};
    if name=="fn_ref"{if let Some(Expr::Variable(target))=arguments.first(){if let Some((params,out))=self.signatures.get(target){if arguments.len()-1<=params.len(){return type_name(&Type{name:"Fn".into(),arguments:params.iter().skip(arguments.len()-1).cloned().chain(std::iter::once(out.clone().unwrap_or_else(||typ("unit")))).collect()}).ok();}}}}
    if name=="clone"&&arguments.len()==1{return self.infer(&arguments[0],locals);}
    if matches!(name.as_str(),"binary_new"|"binary_concat"|"binary_slice"){return Some("Binary".into());}
    if matches!(name.as_str(),"map_has"|"map_is_empty"){return Some("bool".into());}
    if matches!(name.as_str(),"map_get"|"map_remove"){
     let source=concrete(&self.infer(arguments.first()?,locals)?).ok()?;
     if source.name!="Map"{return None;}
     return source.arguments.get(1).and_then(|t|type_name(t).ok()).map(|value|format!("Option<{value}>"));
    }
    if matches!(name.as_str(),"len"|"str_len"|"vec_capacity"){return Some("u64".into());}
    if matches!(name.as_str(),"str_eq"|"vec_is_empty"|"str_contains"|"str_starts_with"|"str_ends_with"|"str_is_empty"){return Some("bool".into());}
    if name=="str_find"{return Some("Option<u64>".into());}
    if matches!(name.as_str(),"str_concat"|"str_slice"|"str_clone"|"str_remove_range"){return Some("String".into());}
    if matches!(name.as_str(),"vec_from"|"vec_clone"|"vec_pop"|"vec_remove"){
     let source=concrete(&self.infer(arguments.first()?,locals)?).ok()?;
     let element=source.arguments.first().and_then(|t|type_name(t).ok())?;
     return Some(match name.as_str(){
      "vec_pop"=>format!("Option<{element}>"),"vec_remove"=>element,
      _=>format!("Vec<{element}>"),
     });
    }
    if let Some((owner,_))=self.enum_constructor(name){return Some(owner.to_owned());}
    if name=="Some"&&arguments.len()==1{
     return self.infer(&arguments[0],locals).and_then(|ty|
      concrete(&ty).ok().map(|_|format!("Option<{ty}>"))
     );
    }
    self.signatures.get(name).and_then(|(_,output)|
     output.as_ref().and_then(|t|type_name(t).ok())
    )
   }
   Expr::Field{base,name}=>{
    let owner=self.infer(base,locals)?;
    self.types.iter().find_map(|d|match d{
     TypeDecl::Struct(s) if s.name==owner=>s.fields.iter()
      .find(|f|f.name==*name).and_then(|f|type_name(&f.ty).ok()),
     _=>None,
    })
   },
   Expr::String(_)=>Some("String".into()),
  }
 }
 /// Nullary/partial constructors cannot infer all sum parameters
 /// independently. A concrete expected recursive type supplies the
 /// missing context, still subject to subsequent HIR/MIR validation.
 fn infer_argument(
  &self,expr:&Expr,locals:&HashMap<String,String>,expected:Option<&str>
 )->Option<String>{
  if let Expr::Group(inner)=expr{return self.infer_argument(inner,locals,expected);}
  let inferred=self.infer(expr,locals);
  let Some(expected)=expected else{return inferred;};
  if expected=="u64"&&matches!(expr,Expr::Integer(value) if *value>=0){return Some(expected.into());}
  let Ok(family)=concrete(expected) else{return inferred;};
  if matches!(expr,Expr::Variable(name) if name=="None")&&family.name=="Option"&&family.arguments.len()==1{
   return Some(expected.to_owned());
  }
  match (expr,family.name.as_str(),family.arguments.as_slice()){
   (Expr::Array(values),"Array",[element,length]) if length.name.parse::<usize>().ok()==Some(values.len())=>{
    let element=type_name(element).ok()?;
    return values.iter().all(|value|self.infer_argument(value,locals,Some(&element)).as_deref()==Some(element.as_str()))
     .then(||expected.to_owned());
   }
   (Expr::MapLiteral(entries),"Map",[key,value])=>{
    let key=type_name(key).ok()?;let value=type_name(value).ok()?;
    return entries.iter().all(|(k,v)|
     self.infer_argument(k,locals,Some(&key)).as_deref()==Some(key.as_str())&&
     self.infer_argument(v,locals,Some(&value)).as_deref()==Some(value.as_str()))
     .then(||expected.to_owned());
   }
   (Expr::BinaryLiteral(_),"Binary",[])=>return Some(expected.to_owned()),
   (Expr::Comprehension{output,qualifiers},_,_)=>{
    let mut scope=locals.clone();
    for qualifier in qualifiers{self.bind_qualifier(qualifier,&mut scope).ok()?;}
    let matches=match (output,family.name.as_str(),family.arguments.as_slice()){
     (ComprehensionOutput::List(head),"Vec",[element])=>{
      let element=type_name(element).ok()?;
      self.infer_argument(head,&scope,Some(&element)).as_deref()==Some(element.as_str())
     }
     (ComprehensionOutput::Map{key,value},"Map",[key_type,value_type])=>{
      let key_type=type_name(key_type).ok()?;let value_type=type_name(value_type).ok()?;
      self.infer_argument(key,&scope,Some(&key_type)).as_deref()==Some(key_type.as_str())&&
       self.infer_argument(value,&scope,Some(&value_type)).as_deref()==Some(value_type.as_str())
     }
     (ComprehensionOutput::Binary(_),"Binary",[])=>true,
     _=>false,
    };
    return matches.then(||expected.to_owned());
   }
   _=>{}
  }
  let Expr::Call{callee,arguments}=expr else{return inferred;};
  let Expr::Variable(name)=callee.as_ref() else{return inferred;};
  if name=="clone"&&arguments.len()==1{
   return self.infer_argument(&arguments[0],locals,Some(expected));
  }
  let payload=match (family.name.as_str(),name.as_str(),arguments.as_slice()){
   ("Vec","vec_new",[])|("Vec","vec_with_capacity",[_])|("Map","map_new",[])=>return Some(expected.into()),
   ("Option","None",[])=>return Some(expected.into()),
   ("Option","Some",[value])=>value,
   ("Result","Ok",[value])=>value,
   ("Result","Err",[value])=>value,
   _=>return inferred,
  };
  let wanted=if name=="Err"{family.arguments.get(1)?}
   else{family.arguments.first()?};
  let kind=type_name(wanted).ok()?;
  let actual=self.infer_argument(payload,locals,Some(&kind))?;
  if actual!=kind&&!(actual=="i64"&&kind=="u64"&&
   matches!(payload,Expr::Integer(value) if *value>=0)){
   return None;
  }
  Some(expected.into())
 }
 fn request(&mut self,name:&str,arguments:&[Expr],
  locals:&HashMap<String,String>,expected:Option<&str>)->Result<String>{
  let function=self.templates.get(name).ok_or_else(||
   Error(format!("unknown generic function: {name}"))
  )?.clone();
  if function.params.len()!=arguments.len(){
   return fail(format!("generic {name} argument count mismatch"));
  }
  let mut bindings=HashMap::<String,String>::new();
  let variables=function.type_params.iter().cloned()
   .collect::<HashSet<_>>();
  // Expected result types, including Option<T> / Result<T,E>, can
  // constrain complete type variables before integer literal inference.
  if let (Some(result),Some(expected))=(&function.output,expected){
   bind_formal(result,expected,&variables,&mut bindings)?;
  }
  // First bind nonliteral arguments to concrete types. Positive i64
  // literals are context-polymorphic between i64 and u64; defer them
  // until all other arguments and expected-return hints are known.
  for (formal,argument) in function.params.iter().zip(arguments){
   if deferred_numeric_literal(argument){continue;}
   let hint=resolved_hint(&formal.ty,&variables,&bindings);
   if let Some(actual)=self.infer_argument(argument,locals,hint.as_deref()){
    bind_formal(&formal.ty,&actual,&variables,&mut bindings)?;
   }
  }
  for (formal,argument) in function.params.iter().zip(arguments){
   let hint=resolved_hint(&formal.ty,&variables,&bindings);
   let mut actual=self.infer_argument(argument,locals,hint.as_deref())
    .ok_or_else(||
     Error(format!("cannot infer argument type for generic {name}"))
    )?;
   if matches!(argument,Expr::Integer(n) if *n>=0)&&actual=="i64"{
    let preferred=if variables.contains(&formal.ty.name)&&
      formal.ty.arguments.is_empty(){
     bindings.get(&formal.ty.name).map(String::as_str)
    }else if formal.ty.arguments.is_empty(){
     Some(formal.ty.name.as_str())
    }else{None};
    if preferred==Some("u64"){actual="u64".into();}
   }
   bind_formal(&formal.ty,&actual,&variables,&mut bindings)?;
  }
  let mut suffix=Vec::new();
  for (index,parameter) in function.type_params.iter().enumerate(){
   let kind=bindings.get(parameter).ok_or_else(||
    Error(format!("unresolved generic type parameter {parameter} in {name}"))
   )?;
   self.validate_concrete(&concrete(kind)?)?;
   if !bound_allows(function.type_bounds[index].as_deref(),kind){
    return fail(format!(
     "type {kind} violates constraint {:?} on {parameter} in {name}",
     function.type_bounds[index]
    ));
   }
   suffix.push(kind.clone());
  }
  if !symbol(name){return fail("generic function must have ASCII LLVM-safe name");}
  let generated=format!("{PREFIX}{name}__{}",suffix.iter().map(|kind|specialization_component(kind)).collect::<Vec<_>>().join("_"));
  let identity=(name.to_owned(),suffix);
  if let Some(existing)=self.instances.get(&generated){
   if existing!=&identity{return fail("different generic instances map to the same symbol");}
  }
  if self.used_names.contains(&generated)&&!self.seen.contains(&generated){
   return fail("generated generic specialization conflicts with existing symbol");
  }
  if self.seen.insert(generated.clone()){
   if self.seen.len()>MAX_SPECIALIZATIONS{
    return fail("generic monomorphization specialization budget exceeded");
   }
   let signature=(function.params.iter().map(|p|
    substitute(&p.ty,&bindings)
   ).collect::<Result<Vec<_>>>()?,
    function.output.as_ref().map(|t|substitute(t,&bindings)).transpose()?);
   for parameter in &signature.0{self.validate_concrete(parameter)?;}
   if let Some(output)=&signature.1{self.validate_concrete(output)?;}
   self.instances.insert(generated.clone(),identity);
   self.signatures.insert(generated.clone(),signature);
   self.todo.push_back((name.into(),bindings,generated.clone()));
  }
  Ok(generated)
 }
 fn reference(&mut self,name:&str,captures:&[Expr],locals:&HashMap<String,String>,expected:Option<&str>)->Result<Expr>{
  let f=self.templates[name].clone();
  if captures.len()>f.params.len(){return fail("generic fn_ref has too many captures");}
  let wanted=expected.map(concrete).transpose()?.filter(|t|t.name=="Fn");
  if wanted.as_ref().is_some_and(|t|t.arguments.len()!=f.params.len()-captures.len()+1){return fail("generic fn_ref signature arity mismatch");}
  let variables=f.type_params.iter().cloned().collect::<HashSet<_>>();let mut bindings=HashMap::new();
  if let Some(wanted)=&wanted{
   for(formal,actual)in f.params[captures.len()..].iter().map(|p|&p.ty).chain(std::iter::once(f.output.as_ref().unwrap_or(&Type{name:"unit".into(),arguments:vec![]}))).zip(&wanted.arguments){bind_formal(formal,&type_name(actual)?,&variables,&mut bindings)?;}
  }
  for(p,e)in f.params.iter().zip(captures){let hint=resolved_hint(&p.ty,&variables,&bindings);if let Some(actual)=self.infer_argument(e,locals,hint.as_deref()){bind_formal(&p.ty,&actual,&variables,&mut bindings)?;}}
  let mut scope=locals.clone();let mut args=captures.to_vec();
  for(i,p)in f.params.iter().enumerate().skip(captures.len()){
   let ty=resolved_hint(&p.ty,&variables,&bindings).ok_or_else(||Error("generic fn_ref requires a concrete Fn type context or captures that determine its type parameters".into()))?;
   let mut name=format!("__ucell_generic_ref_arg{i}");while scope.contains_key(&name){name.push('_');}scope.insert(name.clone(),ty);args.push(Expr::Variable(name));
  }
  let output=f.output.as_ref().and_then(|t|resolved_hint(t,&variables,&bindings));
  let generated=self.request(name,&args,&scope,output.as_deref())?;
  let params=self.signatures[&generated].0.clone();let mut arguments=vec![Expr::Variable(generated)];
  for(i,e)in captures.iter().enumerate(){arguments.push(self.expr(e,locals,Some(&type_name(&params[i])?))?);}
  Ok(Expr::Call{callee:Box::new(Expr::Variable("fn_ref".into())),arguments})
 }
 fn expr(&mut self,expr:&Expr,locals:&HashMap<String,String>,
  expected:Option<&str>)->Result<Expr>{
  Ok(match expr{
   Expr::Unary{operator,operand} if operator=="try"=>{
    let mut hint=None;
    if let Some(expected)=expected{
     let mut call=operand.as_ref();while let Expr::Group(inner)|Expr::Unary{operator:_,operand:inner}=call{call=inner;}
     let template=if let Expr::Call{callee,..}=call{if let Expr::Variable(n)=callee.as_ref(){self.templates.get(n)}else{None}}else{None};
     let output=template.and_then(|f|f.output.clone()).or_else(||self.infer(operand,locals).and_then(|t|concrete(&t).ok()));
     if let Some(mut family)=output.filter(|t|matches!(t.name.as_str(),"Option"|"Result")&&!t.arguments.is_empty()){
      family.arguments[0]=concrete(expected)?;
      let variables=template.map(|f|f.type_params.iter().cloned().collect()).unwrap_or_default();
      hint=resolved_hint(&family,&variables,&HashMap::new());
     }
    }
    Expr::Unary{operator:operator.clone(),operand:Box::new(self.expr(operand,locals,hint.as_deref())?)}
   },
   Expr::Unary{operator,operand}=>Expr::Unary{
    operator:operator.clone(),operand:Box::new(self.expr(operand,locals,expected)?)
   },
   Expr::Binary{operator,left,right}=>{
    if matches!(operator.as_str(),"="|"+="|"-="|"*="|"/="){
     // A linked nominal field / Vec index has an exact declared type.
     // Feed that type to the RHS before specializing contextual literals.
     let destination=self.infer(left,locals);
     return Ok(Expr::Binary{
      operator:operator.clone(),
      left:Box::new(self.expr(left,locals,None)?),
      right:Box::new(self.expr(right,locals,destination.as_deref())?),
     });
    }
    // The expected RESULT type is only a sound operand hint for
    // same-type scalar arithmetic/logical operators. Comparisons
    // produce bool but accept numeric operands: passing expected
    // bool to their operands would specialize id(7) as id<bool>.
    let operand_hint=match operator.as_str(){
     "+"|"-"|"*"|"/"|"%"|"&&"|"||"=>expected,
     _=>None,
    };
    Expr::Binary{
     operator:operator.clone(),
     left:Box::new(self.expr(left,locals,operand_hint)?),
     right:Box::new(self.expr(right,locals,operand_hint)?)
    }
   },
   Expr::Group(inner)=>Expr::Group(Box::new(self.expr(inner,locals,expected)?)),
   Expr::Field{base,name}=>Expr::Field{
    base:Box::new(self.expr(base,locals,None)?),name:name.clone()
   },
   Expr::Record{name,fields}=>{
    let declared=self.types.iter().find_map(|d|match d{
     TypeDecl::Struct(s) if s.name==*name=>Some(s.fields.clone()),_=>None,
    }).unwrap_or_default();
    Expr::Record{name:name.clone(),fields:fields.iter().map(|(name,value)|{
     let expected=declared.iter().find(|f|f.name==*name)
      .map(|f|type_name(&f.ty)).transpose()?;
     Ok((name.clone(),self.expr(value,locals,expected.as_deref())?))
    }).collect::<Result<Vec<_>>>()?}
   },
   Expr::Array(values)=>{
    let element=expected.and_then(|t|concrete(t).ok())
     .filter(|t|t.name=="Array").and_then(|t|t.arguments.first().cloned())
     .map(|t|type_name(&t)).transpose()?;
    Expr::Array(values.iter().map(|v|self.expr(v,locals,element.as_deref())).collect::<Result<Vec<_>>>()?)
   },
   Expr::MapLiteral(values)=>{
    let map=expected.and_then(|t|concrete(t).ok()).filter(|t|t.name=="Map");
    let key=map.as_ref().and_then(|t|t.arguments.first()).map(type_name).transpose()?;
    let value=map.as_ref().and_then(|t|t.arguments.get(1)).map(type_name).transpose()?;
    Expr::MapLiteral(values.iter().map(|(k,v)|Ok((self.expr(k,locals,key.as_deref())?,self.expr(v,locals,value.as_deref())?)))
     .collect::<Result<Vec<_>>>()?)
   }
   Expr::BinaryLiteral(values)=>Expr::BinaryLiteral(values.iter().map(|value|self.expr(value,locals,None)).collect::<Result<Vec<_>>>()?),
   Expr::Comprehension{output,qualifiers}=>{
    let mut scope=locals.clone();let mut rewritten=Vec::new();
    for qualifier in qualifiers{
     let qualifier=match qualifier{
      Qualifier::Generate{name,iterable}=>Qualifier::Generate{name:name.clone(),iterable:self.expr(iterable,&scope,None)?},
      Qualifier::MapGenerate{key,value,iterable}=>Qualifier::MapGenerate{key:key.clone(),value:value.clone(),iterable:self.expr(iterable,&scope,None)?},
      Qualifier::BinaryGenerate{name,iterable}=>Qualifier::BinaryGenerate{name:name.clone(),iterable:self.expr(iterable,&scope,None)?},
      Qualifier::Filter(value)=>Qualifier::Filter(self.expr(value,&scope,Some("bool"))?),
     };
     self.bind_qualifier(&qualifier,&mut scope)?;rewritten.push(qualifier);
    }
    let family=expected.and_then(|t|concrete(t).ok());
    let output=match output{
     ComprehensionOutput::List(value)=>{
      let hint=family.as_ref().filter(|t|t.name=="Vec").and_then(|t|t.arguments.first()).map(type_name).transpose()?;
      ComprehensionOutput::List(Box::new(self.expr(value,&scope,hint.as_deref())?))
     }
     ComprehensionOutput::Map{key,value}=>{
      let map=family.as_ref().filter(|t|t.name=="Map");
      let key_hint=map.and_then(|t|t.arguments.first()).map(type_name).transpose()?;
      let value_hint=map.and_then(|t|t.arguments.get(1)).map(type_name).transpose()?;
      ComprehensionOutput::Map{key:Box::new(self.expr(key,&scope,key_hint.as_deref())?),value:Box::new(self.expr(value,&scope,value_hint.as_deref())?)}
     }
     ComprehensionOutput::Binary(values)=>ComprehensionOutput::Binary(values.iter()
      .map(|value|self.expr(value,&scope,None)).collect::<Result<Vec<_>>>()?),
    };
    Expr::Comprehension{output,qualifiers:rewritten}
   }
   Expr::Index{base,index}=>Expr::Index{
    base:Box::new(self.expr(base,locals,None)?),index:Box::new(self.expr(index,locals,None)?),
   },
   Expr::Slice{base,start,end}=>Expr::Slice{
    base:Box::new(self.expr(base,locals,None)?),
    start:start.as_ref().map(|s|self.expr(s,locals,None).map(Box::new)).transpose()?,
    end:end.as_ref().map(|s|self.expr(s,locals,None).map(Box::new)).transpose()?,
   },
   Expr::Call{callee,arguments}=>{
    if matches!(callee.as_ref(),Expr::Variable(n)if n=="fn_ref"){
     if let Some(Expr::Variable(target))=arguments.first(){if self.templates.contains_key(target){return self.reference(target,&arguments[1..],locals,expected);}}
    }
    let call_name=match callee.as_ref(){
     Expr::Variable(name)=>Some(name.as_str()),_=>None
    };
    let template=call_name.and_then(|name|self.templates.get(name)).cloned();
    let signature=call_name.and_then(|name|self.signatures.get(name)).cloned()
     .or_else(||self.infer(callee,locals).and_then(|t|concrete(&t).ok()).filter(|t|t.name=="Fn").map(|mut t|{let out=t.arguments.pop();(t.arguments,out)}))
     .or_else(||call_name.and_then(|name|self.enum_constructor(name))
      .map(|(owner,payload)|(payload.cloned().into_iter().collect(),Some(typ(owner)))));
    // Gather constraints before recursively specializing child calls.
    // This also propagates Option<T>/Result<T,E> contextual arguments
    // into an inner generic call, without guessing an erased ABI.
    let mut hints=HashMap::<String,String>::new();
    if let Some(template)=&template{
     let variables=template.type_params.iter().cloned()
      .collect::<HashSet<_>>();
     if let (Some(expected),Some(output))=(expected,&template.output){
      bind_formal(output,expected,&variables,&mut hints)?;
     }
     for (parameter,arg) in template.params.iter().zip(arguments.iter()){
      if deferred_numeric_literal(arg){continue;}
      let hint=resolved_hint(&parameter.ty,&variables,&hints);
      if let Some(actual)=self.infer_argument(arg,locals,hint.as_deref()){
       bind_formal(&parameter.ty,&actual,&variables,&mut hints)?;
      }
     }
    }
    let mut args=Vec::with_capacity(arguments.len());
    for (index,arg) in arguments.iter().enumerate(){
     let map_argument=if matches!(call_name,Some("map_put"|"map_get"|"map_has"|"map_remove"))&&index>0{
      arguments.first().and_then(|first|self.infer(first,locals)).and_then(|t|concrete(&t).ok())
       .filter(|t|t.name=="Map").and_then(|t|t.arguments.get(index-1).cloned()).map(|t|type_name(&t)).transpose()?
     }else{None};
     let vector_element=if matches!(call_name,Some("vec_push"|"vec_insert")){
      arguments.first().and_then(|first|self.infer(first,locals))
       .and_then(|t|concrete(&t).ok()).filter(|t|t.name=="Vec")
       .and_then(|t|t.arguments.first().cloned()).and_then(|t|type_name(&t).ok())
     }else{None};
     let string_argument=match call_name{
      Some("str_push"|"str_contains"|"str_starts_with"|"str_ends_with"|"str_find"|"str_eq"|"str_concat")=>index<=1,
      Some("str_insert")=>index==0||index==2,
      Some("str_replace_range")=>index==0||index==3,
      Some("str_remove_range"|"str_truncate"|"str_clear"|"str_is_empty"|"str_slice"|"str_clone"|"str_len")=>index==0,
      _=>false,
     };
     let sum_payload=if index==0{
      expected.and_then(|name|concrete(name).ok()).and_then(|family|{
       let slot=match (family.name.as_str(),call_name){
        ("Option",Some("Some"))|("Result",Some("Ok"))=>0,
        ("Result",Some("Err"))=>1,_=>return None,
       };
       family.arguments.get(slot).and_then(|payload|type_name(payload).ok())
      })
     }else{None};
     let arg_expected=if map_argument.is_some(){map_argument
     }else if match call_name{
       Some("binary_concat"|"binary_extend")=>index<=1,
       Some("binary_push"|"binary_slice"|"binary_clear")=>index==0,
       _=>false,
      }{Some("Binary".to_owned())
     }else if string_argument{
      Some("String".to_owned())
     }else if call_name==Some("clone")&&arguments.len()==1{
      expected.map(str::to_owned)
     }else if sum_payload.is_some(){
      sum_payload
     }else if vector_element.is_some()&&
        ((call_name==Some("vec_push")&&index==1)||(call_name==Some("vec_insert")&&index==2)){
      vector_element
     }else if let Some(template)=&template{
      template.params.get(index).and_then(|p|
       resolved_hint(&p.ty,&template.type_params.iter().cloned().collect(),&hints)
      )
     }else{
      signature.as_ref().and_then(|(parameters,_)|
       parameters.get(index).and_then(|p|type_name(p).ok())
      )
     };
     args.push(self.expr(arg,locals,arg_expected.as_deref())?);
    }
    let rewritten_callee=match callee.as_ref(){
     Expr::Variable(name) if template.is_some()=>
      Expr::Variable(self.request(name,&args,locals,expected)?),
     other=>self.expr(other,locals,None)?,
    };
    Expr::Call{callee:Box::new(rewritten_callee),arguments:args}
   }
   other=>other.clone(),
  })
 }
 fn body(&mut self,body:&[Statement],
  locals:&mut HashMap<String,String>,return_type:Option<&str>
 )->Result<Vec<Statement>>{
  self.body_tail(body,locals,return_type,false)
 }
 // Keep explicit return context in every nested block, but only the
 // function body's final expression is an implicit return value.
 fn body_tail(&mut self,body:&[Statement],
  locals:&mut HashMap<String,String>,return_type:Option<&str>,tail_returns:bool
 )->Result<Vec<Statement>>{
  let mut result=Vec::with_capacity(body.len());
  for (index,statement) in body.iter().enumerate(){
   result.push(match statement{
    Statement::Let{name,ty,value}=>{
     let declared=ty.as_ref().map(type_name).transpose()?;
     let value=self.expr(value,locals,declared.as_deref())?;
     let kind=if let Some(kind)=declared{kind}else{
      self.infer(&value,locals).ok_or_else(||
       Error(format!("cannot infer local {name} in generic profile"))
      )?
     };
     if locals.contains_key(name){
      return fail(format!("generic specialization shadows local {name}"));
     }
     locals.insert(name.clone(),kind);
     Statement::Let{name:name.clone(),ty:ty.clone(),value}
    }
    Statement::Expr(expr)=>{
     let expected=if tail_returns&&index+1==body.len(){return_type}else{None};
     Statement::Expr(self.expr(expr,locals,expected)?)
    }
    Statement::Return(value)=>Statement::Return(
     value.as_ref().map(|e|self.expr(e,locals,return_type)).transpose()?
    ),
    Statement::Block(inner)=>{
     Statement::Block(self.body(inner,&mut locals.clone(),return_type)?)
    }
    Statement::If{condition,then_body,else_body}=>Statement::If{
     condition:self.expr(condition,locals,Some("bool"))?,
     then_body:self.body(then_body,&mut locals.clone(),return_type)?,
     else_body:self.body(else_body,&mut locals.clone(),return_type)?,
    },
    Statement::While{condition,body}=>Statement::While{
     condition:self.expr(condition,locals,Some("bool"))?,
     body:self.body(body,&mut locals.clone(),return_type)?,
    },
    Statement::For{name,iterable,body}=>{
     let iterable=self.expr(iterable,locals,None)?;
     let sequence=self.infer(&iterable,locals).and_then(|ty|concrete(&ty).ok())
      .ok_or_else(||Error("cannot infer for iterable type in generic profile".into()))?;
     if !matches!(sequence.name.as_str(),"Array"|"Slice"|"Vec"){
      return fail("for traversal requires an array, slice or Vec");
     }
     let element=sequence.arguments.first().ok_or_else(||Error("for iterable has no element type".into()))?;
     let mut inner=locals.clone();
     if name!="_"{
      if inner.contains_key(name){return fail(format!("for binding shadows local {name}"));}
      inner.insert(name.clone(),type_name(element)?);
     }
     Statement::For{name:name.clone(),iterable,body:self.body(body,&mut inner,return_type)?}
    }
    Statement::Break=>Statement::Break,
    Statement::Continue=>Statement::Continue,
    Statement::Match{scrutinee,arms}=>{
     let scrutinee=self.expr(scrutinee,locals,None)?;
     let shape=self.infer(&scrutinee,locals)
      .and_then(|ty|concrete(&ty).ok());
     let arms=arms.iter().map(|arm|{
      let mut arm_locals=locals.clone();
      if let (Some(shape),Pattern::Variant{name,binding:Some(binding)})=
       (&shape,&arm.pattern){
       let payload=match (shape.name.as_str(),name.as_str()){
        ("Option","Some")|("Result","Ok")=>shape.arguments.first(),
        ("Result","Err")=>shape.arguments.get(1),
        _=>self.enum_constructor(name)
         .filter(|(owner,_)|*owner==shape.name).and_then(|(_,payload)|payload),
       };
       if let Some(payload)=payload{
        if binding!="_"{
         if arm_locals.contains_key(binding){
          return fail(format!("generic pattern binding shadows local {binding}"));
         }
         arm_locals.insert(binding.clone(),type_name(payload)?);
        }
       }
      }
      Ok(MatchArm{pattern:arm.pattern.clone(),
       body:self.body(&arm.body,&mut arm_locals,return_type)?})
     }).collect::<Result<Vec<_>>>()?;
     Statement::Match{scrutinee,arms}
    }
   });
  }
  Ok(result)
 }
 fn rewrite_function(&mut self,mut function:Function,force:bool)->Result<Function>{
  let references_templates=contains_generic_call(&function.body,&self.templates);
  if !references_templates && !force{return Ok(function);}
  let mut locals=HashMap::new();
  for parameter in &function.params{
   locals.insert(parameter.name.clone(),type_name(&parameter.ty)?);
  }
  let returned=function.output.as_ref().map(type_name).transpose()?;
  function.body=self.body_tail(&function.body,&mut locals,returned.as_deref(),true)?;
  Ok(function)
 }
}
/// Expand reachable generic functions into concrete ordinary functions.
/// Invoked before HIR and by standalone MIR/LLVM entry points.
pub fn specialize(program:&Program)->Result<Program>{
 let mut state=State{
  types:program.types.clone(),
  templates:HashMap::new(),signatures:HashMap::new(),
  used_names:HashSet::new(),seen:HashSet::new(),
  instances:HashMap::new(),
  todo:VecDeque::new(),
 };
 for name in ucellc_parser::value_builtins::NAMES{let(args,result)=ucellc_parser::value_builtins::signature(name).unwrap();state.signatures.insert((*name).into(),(args,Some(result)));state.used_names.insert((*name).into());}
 for item in &program.items{
  match item{
   Item::Function(function)=>{
    if function.name.starts_with(PREFIX){
     return fail("reserved generic specialization symbol prefix");
    }
    if !state.used_names.insert(function.name.clone()){
     return fail(format!("duplicate function: {}",function.name));
    }
    if function.type_params.is_empty(){
     state.signatures.insert(function.name.clone(),(
      function.params.iter().map(|p|p.ty.clone()).collect(),
      function.output.clone()
     ));
    }else{
     if function.type_params.len()>8{
      return fail("generic functions support at most eight type parameters");
     }
     if !symbol(&function.name)||function.type_params.iter().any(|p|
      !symbol(p)||builtin_type_name(p)||p.starts_with("__ucell_")
     ){
      return fail("generic type parameters require distinct non-scalar identifiers");
     }
     validate_template_signature(function,&state.types)?;
     state.templates.insert(function.name.clone(),function.clone());
    }
   }
   Item::Actor(_)=>{},
  }
 }
 // No generic declaration: preserve all existing non-generic
 // language paths byte-for-byte, including Actor, async and
 // aggregate-typed functions beyond the scalar profile.
 if state.templates.is_empty(){return Ok(program.clone());}
 let mut items=Vec::new();
 for item in &program.items{
  match item{
   Item::Function(f) if !f.type_params.is_empty()=>{},
   Item::Function(f)=>items.push(Item::Function(
    state.rewrite_function(f.clone(),false)?
   )),
   Item::Actor(actor)=>{
    let mut actor=actor.clone();
    let state_type=format!("{PREFIX}actor_state_{}",actor.name);
    state.types.push(TypeDecl::Struct(ucellc_parser::StructDecl{name:state_type.clone(),fields:actor.state.iter().map(|field|ucellc_parser::Parameter{name:field.name.clone(),ty:field.ty.clone()}).collect(),public:false}));
    for handler in &mut actor.handlers{
     if !handler.type_params.is_empty(){return fail("Actor Handler signatures must remain concrete");}
     if contains_generic_call(&handler.body,&state.templates){
      let mut locals=handler.params.iter().map(|parameter|Ok((parameter.name.clone(),type_name(&parameter.ty)?))).collect::<Result<HashMap<_,_>>>()?;
      locals.insert("state".into(),state_type.clone());
      let returned=handler.output.as_ref().map(type_name).transpose()?;
      handler.body=state.body_tail(&handler.body,&mut locals,returned.as_deref(),true)?;
     }
    }
    if actor.upgrades.iter().any(|upgrade|contains_generic_call(&upgrade.body,&state.templates)){return fail("generic calls in native upgrade hooks remain unsupported");}
    items.push(Item::Actor(actor));
   },
  }
 }
 while let Some((name,bindings,generated))=state.todo.pop_front(){
  let original=state.templates.get(&name).ok_or_else(||
   Error("generic template vanished during specialization".into())
  )?.clone();
  let mut instance=original.clone();
  instance.name=generated;
  instance.type_params.clear();
  instance.type_bounds.clear();
  instance.params=original.params.iter().map(|p|Ok(
   ucellc_parser::Parameter{name:p.name.clone(),
    ty:substitute(&p.ty,&bindings)?}
  )).collect::<Result<Vec<_>>>()?;
  instance.output=original.output.as_ref()
   .map(|ty|substitute(ty,&bindings)).transpose()?;
  fn substitute_body_types(
   body:&mut [Statement],bindings:&HashMap<String,String>
  )->Result<()>{
   for stmt in body{
    match stmt{
      Statement::Let{ty:Some(t),..}=>{
       *t=substitute(t,bindings)?;
      }
     Statement::Block(body)|Statement::While{body,..}|Statement::For{body,..}=>
      substitute_body_types(body,bindings)?,
     Statement::If{then_body,else_body,..}=>{
      substitute_body_types(then_body,bindings)?;
      substitute_body_types(else_body,bindings)?;
     }
     Statement::Match{arms,..}=>{
      for arm in arms{substitute_body_types(&mut arm.body,bindings)?;}
     }
     _=>{},
    }
   }
   Ok(())
  }
  substitute_body_types(&mut instance.body,&bindings)?;
  items.push(Item::Function(state.rewrite_function(instance,true)?));
 }
 // Keep entry source order, and append stable specialization discovery
 // order. Never leave template declarations unresolved in LLVM input.
 Ok(Program{module:program.module.clone(),imports:program.imports.clone(),types:program.types.clone(),items})
}
#[cfg(test)]
mod tests{
 #[test]
 fn async_generic_instances_preserve_suspension_flags_bounds_and_reuse(){
  let program=ucellc_parser::parse("async fn echo<T>(value:T)->T{return value;} async fn forward<T>(value:T)->T{return await echo(value);} async fn main()->String{let a=await forward(\"kept\");let b=await echo(\"second\");return a;}").unwrap();
  let output=specialize(&program).unwrap();
  let instances=output.items.iter().filter_map(|item|match item{Item::Function(function) if function.name.starts_with(PREFIX)=>Some(function),_=>None}).collect::<Vec<_>>();
  assert_eq!(instances.len(),2);assert!(instances.iter().all(|function|function.is_async&&function.type_params.is_empty()));
  for invalid in ["async fn integer<T:Integer>(value:T)->T{return value;} async fn main()->bool{return await integer(true);}","async fn free<T>()->T{return free();} async fn main(){await free();}"]{
   assert!(specialize(&ucellc_parser::parse(invalid).unwrap()).is_err());
  }
 }
 use super::*;
 use ucellc_parser::parse;
 #[test]
 fn scalar_generics_keep_array_lengths_slice_elements_and_literal_context(){
  let program=parse(r#"
   fn id<T>(value:T)->T{value}
   fn first<T>(values:[T;2])->T{values[0]}
   fn head<T>(values:[T])->T{values[0]}
   fn make()->[u64;2]{[id(7),id(9)]}
   fn read(values:[u64])->u64{head(values)}
   fn value()->u64{first(make())}
  "#).unwrap();
  let expanded=specialize(&program).unwrap();
  for name in ["__ucell_mono_id__u64","__ucell_mono_first__u64","__ucell_mono_head__u64"]{
   assert!(expanded.items.iter().any(|item|matches!(item,Item::Function(f) if f.name==name)),"{name}");
  }
  crate::nested::lower(&expanded).unwrap();
 }
 #[test]
 fn scalar_generics_preserve_nominal_declarations_and_field_context(){
  let program=parse(r#"
   struct Count{value:u64}
   enum Reading{Missing,Number(u64)}
   fn id<T>(value:T)->T{value}
   fn make()->Count{Count{value:id(7)}}
   fn reading()->Reading{Reading::Number(id(9))}
   fn read(count:Count)->u64{id(count.value)}
  "#).unwrap();
  let expanded=specialize(&program).unwrap();
  assert_eq!(expanded.types,program.types);
  assert!(expanded.items.iter().any(|item|matches!(item,
   Item::Function(f) if f.name=="__ucell_mono_id__u64"
  )));
  assert!(!expanded.items.iter().any(|item|matches!(item,
   Item::Function(f) if f.name=="__ucell_mono_id__i64"
  )));
  crate::nested::lower(&expanded).unwrap();
 }
 #[test]
 fn nested_generic_descriptors_round_trip_and_reject_unbalanced_types(){
  let nested=Type{
   name:"Option".into(),arguments:vec![Type{
    name:"Result".into(),arguments:vec![
     Type{name:"u64".into(),arguments:vec![]},
     Type{
      name:"Option".into(),
      arguments:vec![Type{name:"bool".into(),arguments:vec![]}]
     },
    ]
   }]
  };
  let descriptor=type_name(&nested).unwrap();
  assert_eq!(descriptor,"Option<Result<u64,Option<bool>>>");
  assert_eq!(concrete(&descriptor).unwrap(),nested);
  for invalid in [
   "Result<u64,Option<bool>",
   "Result<u64,Option<bool>>,bool>",
   "Result<u64>",
   "Option<Result<u64,bool>,i64>",
   "Option<unit>",
   "Result<u64,,bool>",
  ]{
   assert!(concrete(invalid).is_err(),"{invalid}");
  }
 }
 #[test]
 fn nested_option_result_generics_preserve_concrete_type_tree(){
  let program=parse(
   "fn echo<T,E>(value:Option<Result<T,E>>)->Option<Result<T,E>>{return value;} \
    fn swap<T,E>(value:Result<Option<T>,E>)->Result<Option<T>,E>{return value;} \
    fn main()->Option<Result<u64,bool>>{ \
     let value:Option<Result<u64,bool>>=Some(Ok(7)); \
     let other:Result<Option<u64>,bool>=Ok(Some(9)); \
     let copied:Result<Option<u64>,bool>=swap(other); \
     return echo(value);}"
  ).unwrap();
  let expanded=specialize(&program).unwrap();
  let function=expanded.items.iter().find_map(|item|match item{
   Item::Function(f) if f.name=="__ucell_mono_echo__u64_bool"=>Some(f),
   _=>None,
  }).expect("nested Option<Result<T,E>> instance");
  assert_eq!(type_name(&function.params[0].ty).unwrap(),
   "Option<Result<u64,bool>>");
  assert_eq!(type_name(function.output.as_ref().unwrap()).unwrap(),
   "Option<Result<u64,bool>>");
  assert!(expanded.items.iter().any(|item|matches!(item,
   Item::Function(f) if f.name=="__ucell_mono_swap__u64_bool"
  )));
 }
 #[test]
 fn nested_constructor_return_context_infers_scalar_variables(){
  let program=parse(
   "fn echo<T,E>(value:Option<Result<T,E>>)->Option<Result<T,E>>{return value;} \
    fn main()->Option<Result<u64,bool>>{return echo(Some(Ok(7)));}"
  ).unwrap();
  let expanded=specialize(&program).unwrap();
  assert!(expanded.items.iter().any(|item|matches!(item,
   Item::Function(f) if f.name=="__ucell_mono_echo__u64_bool"
  )));
 }
 #[test]
 fn generic_type_nesting_budget_is_explicit(){
  let mut ty="T".to_string();
  for _ in 0..17{ty=format!("Option<{ty}>");}
  let source=format!("fn deep<T>(value:{ty})->i64{{return 1;}}");
  assert!(specialize(&parse(&source).unwrap()).is_err());
 }
 #[test]
 fn shallow_option_result_templates_specialize_to_concrete_native_abi(){
  let program=parse(
   "fn wrap<T>(value:T)->Option<T>{return Some(value);} \
    fn forward<T>(value:Option<T>)->Option<T>{return value;} \
    fn propagate<T,E>(value:Result<T,E>)->Result<T,E>{return value;} \
    fn main()->Option<i64>{let value:Option<i64>=wrap(7); \
    let next:Option<i64>=forward(value); \
    let response:Result<i64,bool>=Ok(9); \
    let ignored:Result<i64,bool>=propagate(response);return next;}"
  ).unwrap();
  let out=specialize(&program).unwrap();
  for (name,expected) in [
   ("__ucell_mono_wrap__i64","Option"),
   ("__ucell_mono_forward__i64","Option"),
   ("__ucell_mono_propagate__i64_bool","Result"),
  ]{
   let f=out.items.iter().find_map(|item|match item{
    Item::Function(f) if f.name==name=>Some(f),_=>None
   }).unwrap_or_else(||panic!("missing specialization: {name}"));
   assert_eq!(f.output.as_ref().unwrap().name,expected);
   assert!(f.type_params.is_empty());
  }
  assert!(!out.items.iter().any(|item|matches!(item,
   Item::Function(f) if matches!(f.name.as_str(),"wrap"|"forward"|"propagate")
  )));
 }
 #[test]
 fn option_return_context_drives_u64_specialization_and_reuses_it(){
  let out=specialize(&parse(
   "fn box_value<T:Integer>(value:T)->Option<T>{return Some(value);} \
    fn main()->Option<u64>{let n:Option<u64>=box_value(7);return box_value(8);}"
  ).unwrap()).unwrap();
  assert_eq!(out.items.iter().filter(|item|matches!(item,
   Item::Function(f) if f.name=="__ucell_mono_box_value__u64"
  )).count(),1);
  assert!(!out.items.iter().any(|item|matches!(item,
   Item::Function(f) if f.name=="__ucell_mono_box_value__i64"
  )));
 }
 #[test]
 fn constructor_literals_are_not_biased_by_generic_argument_order(){
  let source=
   "fn choose<T>(a:Option<T>,b:T)->Option<T>{return a;} \
    fn choose_reverse<T>(b:T,a:Option<T>)->Option<T>{return a;} \
    fn main(){let upper:u64=18446744073709551615; \
    choose(Some(7),upper);choose_reverse(upper,Some(7));}";
  let expanded=specialize(&parse(source).unwrap()).unwrap();
  for name in ["__ucell_mono_choose__u64","__ucell_mono_choose_reverse__u64"]{
   assert!(expanded.items.iter().any(|item|matches!(item,
    Item::Function(f) if f.name==name
   )),"missing specialization: {name}");
  }
  assert!(!expanded.items.iter().any(|item|matches!(item,
   Item::Function(f) if f.name=="__ucell_mono_choose__i64"
  )));
 }
 #[test]
 fn variant_bindings_supply_concrete_generic_arguments_per_arm(){
  let ast=parse("fn identity<T>(value:T)->T{return value;}
   fn read(value:Result<u64,bool>)->u64{
    match value{
     Ok(payload)=>{return identity(payload);},
     Err(payload)=>{let flag:bool=identity(payload);return 0;}
    }
   }
   fn optional(value:Option<u64>)->u64{
    match value{Some(payload)=>{return identity(payload);},None=>{return 0;}}
   }").unwrap();
  let output=specialize(&ast).unwrap();
  for name in ["__ucell_mono_identity__u64","__ucell_mono_identity__bool"]{
   assert_eq!(output.items.iter().filter(|item|matches!(item,
    Item::Function(f) if f.name==name)).count(),1);
  }
  crate::tagged::lower(&output).unwrap();
 }
 #[test]
 fn nested_variant_bindings_preserve_payload_types_without_leaking_scope(){
  let ast=parse("fn identity<T>(value:T)->T{return value;}
   fn read(value:Option<Result<u64,bool>>)->u64{
    match value{
     Some(inner)=>{match inner{
      Ok(number)=>{return identity(number);},
      Err(reason)=>{let flag:bool=identity(reason);return 0;}
     }},None=>{return 0;}
    }
   }").unwrap();
  let output=specialize(&ast).unwrap();
  crate::nested::lower(&output).unwrap();
  let invalid=parse("fn identity<T>(value:T)->T{return value;}
   fn read(value:Option<u64>)->u64{
    match value{Some(payload)=>{identity(payload);},None=>{}}
    return identity(payload);
   }").unwrap();
  assert!(specialize(&invalid).is_err(),"arm binding must not escape");
 }
 #[test]
 fn shallow_sum_constructors_infer_from_context_without_temp_locals(){
  let source=
   "fn forward<T>(x:Option<T>)->Option<T>{return x;} \
    fn pass<T,E>(x:Result<T,E>)->Result<T,E>{return x;} \
    fn a()->Option<i64>{return forward(Some(7));} \
    fn b()->Option<u64>{return forward(Some(7));} \
    fn c()->Option<bool>{return forward(None());} \
    fn d()->Result<u64,bool>{return pass(Ok(7));} \
    fn e()->Result<i64,bool>{return pass(Err(true));}";
  let output=specialize(&parse(source).unwrap()).unwrap();
  for name in [
   "__ucell_mono_forward__i64",
   "__ucell_mono_forward__u64",
   "__ucell_mono_forward__bool",
   "__ucell_mono_pass__u64_bool",
   "__ucell_mono_pass__i64_bool",
  ]{
   assert!(output.items.iter().any(|item|matches!(item,
    Item::Function(f) if f.name==name
   )),"missing contextual constructor specialization: {name}");
  }
 }
 #[test]
 fn generic_sum_templates_reject_invalid_types_or_inconsistent_payloads(){
  for invalid in [
   "fn bad<T>(x:Vec<T,bool>)->Option<T>{return None();}",
   "fn bad<T>(x:Option<T,bool>)->Option<T>{return None();}",
   "fn bad<T>(x:Result<T>)->Option<T>{return None();}",
   "fn bad<T>(x:Option<String>)->Option<String>{return None();}",
   "fn only_int<T:Integer>(x:Option<T>)->Option<T>{return x;} \
    fn main()->Option<bool>{let v:Option<bool>=Some(true);return only_int(v);}",
   "fn equal<T>(a:Option<T>,b:Option<T>)->Option<T>{return a;} \
    fn main()->Option<i64>{let a:Option<i64>=Some(1); \
    let b:Option<bool>=Some(true);return equal(a,b);}",
  ]{
   assert!(specialize(&parse(invalid).unwrap()).is_err(),"{invalid}");
  }
 }
 #[test]
 fn specializes_bool_i64_and_u64_into_distinct_real_functions(){
  let program=parse(
   "fn identity<T>(x:T)->T { return x; }\n\
    fn i(a:i64)->i64 { return identity(a); }\n\
    fn u(a:u64)->u64 { return identity(a); }\n\
    fn b(a:bool)->bool { return identity(a); }"
  ).unwrap();
  let result=specialize(&program).unwrap();
  let names=result.items.iter().filter_map(|item|match item{
   Item::Function(f)=>Some(f.name.as_str()),_=>None
  }).collect::<Vec<_>>();
  assert!(names.contains(&"__ucell_mono_identity__i64"));
  assert!(names.contains(&"__ucell_mono_identity__u64"));
  assert!(names.contains(&"__ucell_mono_identity__bool"));
  assert!(!names.contains(&"identity"));
 }
 #[test]
 fn integer_generic_constraints_select_native_integer_only_instances(){
  let good=parse(
   "fn twice<T:Integer>(x:T)->T{return x+x;} \
    fn a(v:i64)->i64{return twice(v);} \
    fn b(v:u64)->u64{return twice(v);}"
  ).unwrap();
  let program=specialize(&good).unwrap();
  assert!(program.items.iter().any(|item|matches!(item,
   Item::Function(f) if f.name=="__ucell_mono_twice__i64"
  )));
  assert!(program.items.iter().any(|item|matches!(item,
   Item::Function(f) if f.name=="__ucell_mono_twice__u64"
  )));
  for invalid in [
   "fn twice<T:Integer>(x:T)->T{return x;} fn main()->bool{return twice(true);}",
   "fn not<T:Bool>(x:T)->T{return x;} fn main()->i64{return not(3);}",
   "fn unsupported<T:Hash>(x:T)->T{return x;} fn main()->i64{return 1;}",
  ]{
   assert!(specialize(&parse(invalid).unwrap()).is_err(),
    "constraint error should reject: {invalid}");
  }
 }
 #[test]
 fn expected_u64_context_specializes_positive_literals_without_i64_casts(){
  let program=parse(
   "fn id<T>(x:T)->T{return x;} \
    fn u()->u64{let value:u64=id(7);return value;} \
    fn main()->u64{return id(id(9));}"
  ).unwrap();
  let result=specialize(&program).unwrap();
  assert!(result.items.iter().any(|item|matches!(item,
   Item::Function(f) if f.name=="__ucell_mono_id__u64"
  )));
  assert!(!result.items.iter().any(|item|matches!(item,
   Item::Function(f) if f.name=="__ucell_mono_id__i64"
  )));
 }
 #[test]
 fn implicit_tail_context_specializes_u64_literals_and_nested_calls(){
  let program=parse(
   "fn id<T>(x:T)->T{x} \
    fn direct()->u64{id(7)} \
    fn nested()->u64{id(id(9))}"
  ).unwrap();
  let result=specialize(&program).unwrap();
  assert_eq!(result.items.iter().filter(|item|matches!(item,
   Item::Function(f) if f.name=="__ucell_mono_id__u64"
  )).count(),1);
  assert!(!result.items.iter().any(|item|matches!(item,
   Item::Function(f) if f.name=="__ucell_mono_id__i64"
  )));
  crate::lower_functions(&result).unwrap();
 }
 #[test]
 fn implicit_option_tail_context_guides_nested_generic_calls(){
  let program=parse(
   "fn box_value<T:Integer>(value:T)->Option<T>{Some(value)} \
    fn forward<T>(value:Option<T>)->Option<T>{value} \
    fn optional()->Option<u64>{box_value(7)} \
    fn forwarded()->Option<u64>{forward(box_value(9))}"
  ).unwrap();
  let result=specialize(&program).unwrap();
  for name in ["__ucell_mono_box_value__u64","__ucell_mono_forward__u64"]{
   assert_eq!(result.items.iter().filter(|item|matches!(item,
    Item::Function(f) if f.name==name
   )).count(),1,"missing or duplicated specialization: {name}");
  }
  assert!(!result.items.iter().any(|item|matches!(item,
   Item::Function(f) if f.name.ends_with("__i64")
  )));
  crate::tagged::lower(&result).unwrap();
 }
 #[test]
 fn nested_statement_blocks_do_not_inherit_implicit_tail_context(){
  let program=parse(
   "fn id<T>(x:T)->T{return x;} \
    fn value(flag:bool)->u64{ \
     if flag{id(1);}else{id(2);} \
     {id(3);} \
     while false{id(4);} \
     match flag{true=>{id(5);},false=>{id(6);}} \
     id(7) \
    }"
  ).unwrap();
  let result=specialize(&program).unwrap();
  for name in ["__ucell_mono_id__i64","__ucell_mono_id__u64"]{
   assert_eq!(result.items.iter().filter(|item|matches!(item,
    Item::Function(f) if f.name==name
   )).count(),1,"wrong block or tail context: {name}");
  }
  crate::lower_functions(&result).unwrap();
 }
 #[test]
 fn implicit_tail_context_does_not_coerce_a_signed_variable(){
  let program=parse(
   "fn id<T>(x:T)->T{return x;} fn value(x:i64)->u64{id(x)}"
  ).unwrap();
  assert!(specialize(&program).is_err(),
   "an implicit u64 return must not reinterpret an i64 argument");
 }
 #[test]
 fn templates_used_only_in_while_condition_are_not_dropped(){
  let source="fn id<T>(x:T)->T{return x;} \
    fn main()->i64{let n:i64=0;while id(false){n+=1;}return n;}";
  let output=specialize(&parse(source).unwrap()).unwrap();
  assert!(output.items.iter().any(|item|matches!(item,
   Item::Function(f) if f.name=="__ucell_mono_id__bool"
  )));
 }
 #[test]
 fn outer_concrete_generic_argument_guides_nested_template_expansion(){
  let source="fn id<T>(x:T)->T{return x;} \
    fn same<T>(a:T,b:T)->T{return a;} \
    fn f(x:u64)->u64{return same(id(7),x);}";
  let result=specialize(&parse(source).unwrap()).unwrap();
  let names=result.items.iter().filter_map(|item|match item{
   Item::Function(f)=>Some(f.name.as_str()),_=>None
  }).collect::<Vec<_>>();
  assert!(names.contains(&"__ucell_mono_id__u64"));
  assert!(names.contains(&"__ucell_mono_same__u64"));
  assert!(!names.contains(&"__ucell_mono_id__i64"));
 }
 #[test]
 fn generic_inference_is_not_biased_by_positive_literal_parameter_order(){
  let program=parse(
   "fn same<T>(a:T,b:T)->T{return a;} \
    fn first(x:u64)->u64{return same(7,x);} \
    fn second(x:u64)->u64{return same(x,7);}"
  ).unwrap();
  let result=specialize(&program).unwrap();
  assert!(result.items.iter().any(|item|matches!(item,
   Item::Function(f) if f.name=="__ucell_mono_same__u64"
  )));
  assert!(!result.items.iter().any(|item|matches!(item,
   Item::Function(f) if f.name=="__ucell_mono_same__i64"
  )));
 }
 #[test]
 fn comparison_bool_result_must_not_force_numeric_generic_to_bool(){
  let program=parse(
   "fn id<T>(x:T)->T{return x;} \
    fn main()->bool{return id(7)==7;}"
  ).unwrap();
  let result=specialize(&program).unwrap();
  assert!(result.items.iter().any(|item|matches!(item,
   Item::Function(f) if f.name=="__ucell_mono_id__i64"
  )));
  assert!(!result.items.iter().any(|item|matches!(item,
   Item::Function(f) if f.name=="__ucell_mono_id__bool"
  )));
 }
 #[test]
 fn specialization_is_memoized_for_nested_generic_calls(){
  let program=parse(
   "fn id<T>(x:T)->T { return x; }\n\
    fn call(a:i64)->i64 { return id(id(a)); }"
  ).unwrap();
  let result=specialize(&program).unwrap();
  assert_eq!(result.items.iter().filter(|item|matches!(item,
   Item::Function(f) if f.name=="__ucell_mono_id__i64"
  )).count(),1);
 }
 #[test]
 fn unused_generic_templates_must_still_have_valid_inferable_signatures(){
  for bad in [
   "fn f<T>(x:i64)->i64{return x;}",
   "fn f<T>(x:NotDeclared)->i64{return 1;}",
   "fn f<T>(x:Vec<T,bool>)->T{return x;}",
   "fn f<i64>(x:i64)->i64{return x;}",
  ]{
   assert!(specialize(&parse(bad).unwrap()).is_err(),
    "unused unsafe generic declaration accepted: {bad}");
  }
 }
 #[test]
 fn modules_without_generics_preserve_the_existing_ast(){
  let program=parse(
   "fn text(x:String)->String{return x;} async fn event(x:i64)->i64{return x;}"
  ).unwrap();
  assert_eq!(specialize(&program).unwrap(),program);
 }
 #[test]
 fn rejects_unknown_inference_conflicts_and_unsupported_aggregates(){
  for source in [
   "fn choose<T>(x:T,y:T)->T{return x;} fn f(a:i64,b:bool)->i64{return choose(a,b);}",
   "fn empty<T>()->T{return 1;} fn f(){empty();}",
   "fn bad<T>(x:Vec<T>)->T{return x;} fn f(a:i64)->i64{return bad(a);}",
   "async fn generic<T:Hash>(x:T)->T{return x;}",
  ]{
   let parsed=parse(source).unwrap();
   assert!(specialize(&parsed).is_err(),"should fail closed: {source}");
  }
 }
}
