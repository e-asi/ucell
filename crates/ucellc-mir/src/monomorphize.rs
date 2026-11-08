//! Closed-world, deterministic scalar-variable generic specialization.
//!
//! Generic type variables still resolve only to i64/u64/bool.
//! Source signatures can now recursively contain Option/Result
//! constructors (bounded to depth 16). The specialization pass
//! preserves their complete concrete Type tree; only shallow sums
//! are accepted by the current executable Tagged MIR/LLVM ABI.
//!
//! This is not a general trait/ADT system. Native nested-sum execution,
//! Actor/async generics, non-scalar type variables, dynamic dictionary
//! dispatch and cross-CodeImage generic ABIs remain unsupported.
//! Invalid or incompletely inferred profiles fail closed.
use std::collections::{HashMap,HashSet,VecDeque};
use ucellc_parser::{Program,Item,Function,Statement,Expr,Type,MatchArm,Pattern};

#[derive(Debug,Clone,PartialEq,Eq)]
pub struct Error(pub String);
type Result<T>=std::result::Result<T,Error>;
fn fail<T>(message:impl Into<String>)->Result<T>{Err(Error(message.into()))}

/// Validate ALL template signatures, including unused functions.
/// Delayed code generation is not permission to silently accept a
/// free, unbound or unsupported type parameter in a public ABI.
/// Scalar type variables may be wrapped by recursive Option/Result
/// constructors. This validates source specialization only; nested
/// function ABIs remain rejected by the native tagged code generator.
const MAX_GENERIC_TYPE_DEPTH:usize=16;
fn validate_profile_type(
 ty:&Type,declared:&HashSet<String>,used:&mut HashSet<String>
)->Result<()>{
 fn validate(ty:&Type,declared:&HashSet<String>,
  used:&mut HashSet<String>,depth:usize
 )->Result<()>{
  if depth>MAX_GENERIC_TYPE_DEPTH{
   return fail("generic sum type exceeds maximum nesting depth");
  }
  if ty.arguments.is_empty(){
   if declared.contains(&ty.name){used.insert(ty.name.clone());return Ok(());}
   if scalar(&ty.name){return Ok(());}
   return fail(format!("unsupported type {} in generic signature",ty.name));
  }
  let count=match ty.name.as_str(){
   "Option"=>1,"Result"=>2,
   _=>return fail("generic profile supports only Option/Result type constructors"),
  };
  if ty.arguments.len()!=count{
   return fail("generic Option/Result has invalid type arity");
  }
  for arg in &ty.arguments{validate(arg,declared,used,depth+1)?;}
  Ok(())
 }
 validate(ty,declared,used,0)
}
/// Validate ALL template signatures, even templates not instantiated.
fn validate_template_signature(function:&Function)->Result<()>{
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
  if !symbol(name)||scalar(name)||
     matches!(name.as_str(),"Option"|"Result"|"unit"|"String")||
     !declared.insert(name.clone()){
   return fail(format!("invalid generic type parameter: {name}"));
  }
 }
 let mut used=HashSet::new();
 for parameter in &function.params{
  validate_profile_type(&parameter.ty,&declared,&mut used)?;
 }
 if let Some(result)=&function.output{
  validate_profile_type(result,&declared,&mut HashSet::new())?;
 }
 for generic in &function.type_params{
  if !used.contains(generic){
   return fail(format!(
    "generic parameter {generic} cannot be inferred from function arguments"
   ));
  }
 }
 Ok(())
}
const MAX_SPECIALIZATIONS:usize=256;
const PREFIX:&str="__ucell_mono_";
fn scalar(name:&str)->bool{matches!(name,"i64"|"u64"|"bool")}
fn bound_allows(bound:Option<&str>,kind:&str)->bool{
 match bound{
  None|Some("Scalar")=>scalar(kind),
  Some("Integer")=>matches!(kind,"i64"|"u64"),
  Some("Bool")=>kind=="bool",
  _=>false,
 }
}
fn type_name(ty:&Type)->Result<String>{
 fn canonical(ty:&Type,depth:usize)->Result<String>{
  if depth>MAX_GENERIC_TYPE_DEPTH{
   return fail("concrete generic type exceeds maximum depth");
  }
  match (ty.name.as_str(),ty.arguments.as_slice()){
   (name,[]) if scalar(name)=>Ok(name.into()),
   (name,[]) if depth==0&&matches!(name,"unit"|"String")=>Ok(name.into()),
   ("Option",[value])=>Ok(format!(
    "Option<{}>",canonical(value,depth+1)?
   )),
   ("Result",[ok,err])=>Ok(format!(
    "Result<{},{}>",canonical(ok,depth+1)?,canonical(err,depth+1)?
   )),
   _=>fail(format!("invalid concrete generic type {}",ty.name)),
  }
 }
 canonical(ty,0)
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
  if depth==0&&matches!(name,"unit"|"String"){return Ok(typ(name));}
  if let Some(inner)=name.strip_prefix("Option<")
    .and_then(|s|s.strip_suffix('>')){
   let child=parse(inner,depth+1)?;
   return Ok(Type{name:"Option".into(),arguments:vec![child]});
  }
  if let Some(inner)=name.strip_prefix("Result<")
    .and_then(|s|s.strip_suffix('>')){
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
    name:"Result".into(),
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
 let name=bindings.get(&ty.name).cloned().unwrap_or_else(||ty.name.clone());
 let arguments=ty.arguments.iter().map(|a|substitute(a,bindings))
  .collect::<Result<Vec<_>>>()?;
 let output=Type{name,arguments};
 type_name(&output)?; // never leak an unresolved type variable into native ABI
 Ok(output)
}
/// Bind scalar type parameters through recursive Option/Result type
/// trees. Every concrete child and constructor must agree exactly.
fn bind_formal(
 formal:&Type,actual:&str,variables:&HashSet<String>,
 bindings:&mut HashMap<String,String>
)->Result<()>{
 if formal.arguments.is_empty()&&variables.contains(&formal.name){
  if !scalar(actual){return fail("generic type variable must resolve to a scalar");}
  match bindings.get(&formal.name){
   Some(bound) if bound!=actual=>
    return fail(format!("conflicting inferred types for {}",formal.name)),
   _=>{bindings.insert(formal.name.clone(),actual.into());}
  }
  return Ok(());
 }
 let actual=concrete(actual)?;
 if formal.name!=actual.name||formal.arguments.len()!=actual.arguments.len(){
  return fail("generic argument or return type mismatch");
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
  Expr::Call{callee,arguments} if
    matches!(callee.as_ref(),Expr::Variable(name) if
     matches!(name.as_str(),"None"|"Ok"|"Err"))=>
   arguments.len()<=1,
  Expr::Call{callee,arguments} if arguments.len()==1&&
     matches!(callee.as_ref(),Expr::Variable(name) if name=="Some")=>
   deferred_numeric_literal(&arguments[0]),
  _=>false,
 }
}
/// Detect references to template symbols through all supported
/// control-flow constructs. Unsupported async/Actor code must NEVER
/// retain a dangling call after template definitions are erased.
fn contains_generic_call(body:&[Statement],templates:&HashMap<String,Function>)->bool{
 fn expr(e:&Expr,templates:&HashMap<String,Function>)->bool{
  match e{
   Expr::Call{callee,arguments}=>{
    matches!(callee.as_ref(),Expr::Variable(name) if templates.contains_key(name))||
    expr(callee,templates)||arguments.iter().any(|a|expr(a,templates))
   }
   Expr::Binary{left,right,..}=>expr(left,templates)||expr(right,templates),
   Expr::Unary{operand,..}|Expr::Group(operand)=>expr(operand,templates),
   Expr::Field{base,..}=>expr(base,templates),
   _=>false,
  }
 }
 body.iter().any(|statement|match statement{
  Statement::Let{value,..}|Statement::Expr(value)=>expr(value,templates),
  Statement::Return(value)=>value.as_ref().is_some_and(|v|expr(v,templates)),
  Statement::Block(body)=>contains_generic_call(body,templates),
  Statement::While{condition,body}=>expr(condition,templates)||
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
 templates:HashMap<String,Function>,
 signatures:HashMap<String,Signature>,
 used_names:HashSet<String>,
 seen:HashSet<String>,
 todo:VecDeque<(String,HashMap<String,String>,String)>,
}
impl State{
 fn infer(&self,expr:&Expr,locals:&HashMap<String,String>)->Option<String>{
  match expr{
   Expr::Integer(_)=>Some("i64".into()),
   Expr::UnsignedInteger(_)=>Some("u64".into()),
   Expr::Boolean(_)=>Some("bool".into()),
   Expr::Variable(name)=>locals.get(name).cloned(),
   Expr::Group(inner)=>self.infer(inner,locals),
   Expr::Unary{operator,operand}=>match operator.as_str(){
    "!"=>Some("bool".into()),"-"=>self.infer(operand,locals),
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
    let Expr::Variable(name)=callee.as_ref() else{return None;};
    if name=="Some"&&arguments.len()==1{
     return self.infer(&arguments[0],locals).and_then(|ty|
      concrete(&ty).ok().map(|_|format!("Option<{ty}>"))
     );
    }
    self.signatures.get(name).and_then(|(_,output)|
     output.as_ref().and_then(|t|type_name(t).ok())
    )
   }
   Expr::Field{..}|Expr::String(_)=>None,
  }
 }
 /// Nullary/partial constructors cannot infer all sum parameters
 /// independently. A concrete expected recursive type supplies the
 /// missing context, still subject to subsequent HIR/MIR validation.
 fn infer_argument(
  &self,expr:&Expr,locals:&HashMap<String,String>,expected:Option<&str>
 )->Option<String>{
  let inferred=self.infer(expr,locals);
  let Some(expected)=expected else{return inferred;};
  let Ok(family)=concrete(expected) else{return inferred;};
  let Expr::Call{callee,arguments}=expr else{return inferred;};
  let Expr::Variable(name)=callee.as_ref() else{return inferred;};
  let payload=match (family.name.as_str(),name.as_str(),arguments.as_slice()){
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
  // constrain scalar type variables before integer literal inference.
  if let (Some(result),Some(expected))=(&function.output,expected){
   bind_formal(result,expected,&variables,&mut bindings)?;
  }
  // First bind nonliteral arguments to concrete types. Positive i64
  // literals are context-polymorphic between i64 and u64; defer them
  // until all other arguments and expected-return hints are known.
  for (formal,argument) in function.params.iter().zip(arguments){
   if deferred_numeric_literal(argument){continue;}
   let hint=substitute(&formal.ty,&bindings).ok()
    .and_then(|ty|type_name(&ty).ok());
   let actual=self.infer_argument(argument,locals,hint.as_deref())
    .ok_or_else(||
     Error(format!("cannot infer argument type for generic {name}"))
    )?;
   bind_formal(&formal.ty,&actual,&variables,&mut bindings)?;
  }
  for (formal,argument) in function.params.iter().zip(arguments){
   let hint=substitute(&formal.ty,&bindings).ok()
    .and_then(|ty|type_name(&ty).ok());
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
   if !bound_allows(function.type_bounds[index].as_deref(),kind){
    return fail(format!(
     "type {kind} violates constraint {:?} on {parameter} in {name}",
     function.type_bounds[index]
    ));
   }
   suffix.push(kind.clone());
  }
  if !symbol(name){return fail("generic function must have ASCII LLVM-safe name");}
  let generated=format!("{PREFIX}{name}__{}",suffix.join("_"));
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
   self.signatures.insert(generated.clone(),signature);
   self.todo.push_back((name.into(),bindings,generated.clone()));
  }
  Ok(generated)
 }
 fn expr(&mut self,expr:&Expr,locals:&HashMap<String,String>,
  expected:Option<&str>)->Result<Expr>{
  Ok(match expr{
   Expr::Unary{operator,operand}=>Expr::Unary{
    operator:operator.clone(),operand:Box::new(self.expr(operand,locals,expected)?)
   },
   Expr::Binary{operator,left,right}=>{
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
   Expr::Call{callee,arguments}=>{
    let call_name=match callee.as_ref(){
     Expr::Variable(name)=>Some(name.as_str()),_=>None
    };
    let template=call_name.and_then(|name|self.templates.get(name)).cloned();
    let signature=call_name.and_then(|name|self.signatures.get(name)).cloned();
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
      let hint=substitute(&parameter.ty,&hints).ok()
       .and_then(|ty|type_name(&ty).ok());
      if let Some(actual)=self.infer_argument(arg,locals,hint.as_deref()){
       bind_formal(&parameter.ty,&actual,&variables,&mut hints)?;
      }
     }
    }
    let mut args=Vec::with_capacity(arguments.len());
    for (index,arg) in arguments.iter().enumerate(){
     let arg_expected=if let Some(template)=&template{
      template.params.get(index).and_then(|p|
       substitute(&p.ty,&hints).ok()
        .and_then(|ty|type_name(&ty).ok())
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
  let mut result=Vec::with_capacity(body.len());
  for statement in body{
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
    Statement::Expr(expr)=>Statement::Expr(self.expr(expr,locals,None)?),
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
        _=>None,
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
  if function.is_async{
   if references_templates{
    return fail("generic calls from async functions require continuation ABI specialization");
   }
   return Ok(function);
  }
  if !references_templates && !force{return Ok(function);}
  let mut locals=HashMap::new();
  for parameter in &function.params{
   locals.insert(parameter.name.clone(),type_name(&parameter.ty)?);
  }
  let returned=function.output.as_ref().map(type_name).transpose()?;
  function.body=self.body(&function.body,&mut locals,returned.as_deref())?;
  Ok(function)
 }
}
/// Expand reachable generic scalar functions into ordinary functions.
/// Invoked before HIR and by standalone MIR/LLVM entry points.
pub fn specialize(program:&Program)->Result<Program>{
 let mut state=State{
  templates:HashMap::new(),signatures:HashMap::new(),
  used_names:HashSet::new(),seen:HashSet::new(),
  todo:VecDeque::new(),
 };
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
     if function.is_async||function.type_params.len()>8{
      return fail("generic async functions or too many type parameters unsupported");
     }
     if !symbol(&function.name)||function.type_params.iter().any(|p|
      !symbol(p)||scalar(p)||
      matches!(p.as_str(),"Option"|"Result"|"unit"|"String")
     ){
      return fail("generic type parameters require distinct non-scalar identifiers");
     }
     validate_template_signature(function)?;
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
    if actor.handlers.iter().any(|h|contains_generic_call(&h.body,&state.templates))||
       actor.upgrades.iter().any(|u|contains_generic_call(&u.body,&state.templates)){
     return fail("generic calls from Actor handlers/upgrades need dedicated native Actor specialization");
    }
    items.push(Item::Actor(actor.clone()));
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
     Statement::Block(body)|Statement::While{body,..}=>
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
 Ok(Program{module:program.module.clone(),imports:program.imports.clone(),items})
}
#[cfg(test)]
mod tests{
 use super::*;
 use ucellc_parser::parse;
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
   "Option<Option<String>>",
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
   "fn bad<T>(x:Vec<T>)->Option<T>{return None();}",
   "fn bad<T>(x:Option<T,bool>)->Option<T>{return None();}",
   "fn bad<T>(x:Result<T>)->Option<T>{return None();}",
   "fn bad<T>(x:Option<String>)->Option<T>{return None();}",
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
   "fn f<T>(x:Vec<T>)->T{return x;}",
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
   "fn empty<T>()->T{return 1;} fn f()->i64{return empty();}",
   "fn bad<T>(x:Vec<T>)->T{return x;} fn f(a:i64)->i64{return bad(a);}",
   "async fn generic<T>(x:T)->T{return x;}",
  ]{
   let parsed=parse(source).unwrap();
   assert!(specialize(&parsed).is_err(),"should fail closed: {source}");
  }
 }
}
