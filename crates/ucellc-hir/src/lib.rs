//! Early semantic checking. Not yet full ownership/effect/borrow checking.
use std::collections::{HashMap,HashSet};
use ucellc_parser::{Actor,Expr,Function,Item,Program,Statement,Type,Pattern};

#[derive(Debug,Clone,PartialEq,Eq)]
pub enum Ty{
 I64,U64,Bool,String,Unit,
 Option(Box<Ty>),Result(Box<Ty>,Box<Ty>),
 Other(String)
}
impl Ty{
 pub fn from_ast(t:&Type)->Self{
  match t.name.as_str(){
   "i64"=>Self::I64,"u64"=>Self::U64,"bool"=>Self::Bool,
   "String"|"string"=>Self::String,"unit"=>Self::Unit,
   "Option" if t.arguments.len()==1=>
    Self::Option(Box::new(Self::from_ast(&t.arguments[0]))),
   "Result" if t.arguments.len()==2=>
    Self::Result(Box::new(Self::from_ast(&t.arguments[0])),
      Box::new(Self::from_ast(&t.arguments[1]))),
   name=>Self::Other(name.into()),
  }
 }
}
#[derive(Debug,Clone,PartialEq,Eq)]
pub struct Diagnostic{pub code:&'static str,pub message:String}
fn err(code:&'static str,message:impl Into<String>)->Diagnostic{
 Diagnostic{code,message:message.into()}
}
/// Parse-time generic syntax is not sufficient to prove a valid
/// built-in sum type. Reject naked/incorrectly parameterized types
/// during semantic checking rather than silently erasing their ABI.
fn validate_type(ty:&Type,errors:&mut Vec<Diagnostic>){
 let count=match ty.name.as_str(){
  "Option"=>Some(1),"Result"=>Some(2),
  "i64"|"u64"|"bool"|"String"|"string"|"unit"=>Some(0),
  _=>None,
 };
 if let Some(expected)=count{
  if ty.arguments.len()!=expected{
   errors.push(err("TypeArity",format!(
    "type {} requires {expected} type arguments, got {}",
    ty.name,ty.arguments.len()
   )));
  }
 }
 for arg in &ty.arguments{validate_type(arg,errors);}
}
fn compatible(expected:&Ty,actual:&Ty,expr:&Expr)->bool{
 expected==actual||
 (expected==&Ty::U64&&actual==&Ty::I64&&matches!(expr,Expr::Integer(n) if *n>=0))
}
fn numeric_pair(lhs:&Ty,rhs:&Ty,left:&Expr,right:&Expr)->Option<Ty>{
 if lhs==rhs&&matches!(lhs,Ty::I64|Ty::U64){return Some(lhs.clone());}
 if lhs==&Ty::U64&&compatible(lhs,rhs,right){return Some(Ty::U64);}
 if rhs==&Ty::U64&&compatible(rhs,lhs,left){return Some(Ty::U64);}
 None
}
struct Context<'a>{
 locals:HashMap<String,Ty>,
 fields:HashMap<String,Ty>,
 functions:&'a HashMap<String,(Vec<Ty>,Ty)>,
 diagnostics:Vec<Diagnostic>,
 return_ty:Ty,
 loop_depth:usize,
}
impl Context<'_>{
 /// Context-directed construction of algebraic values. Option and
 /// Result tags are semantically distinct; their inactive payloads
 /// can NEVER stand in for a successful value.
 fn resolve_expected(&mut self,expr:&Expr,expected:Option<&Ty>)->Ty{
  if let Expr::Group(inner)=expr{
   return self.resolve_expected(inner,expected);
  }
  // A bare `None` denotes the same nullary constructor as `None()`;
  // it takes its type from the enclosing expected type.
  if matches!(expr,Expr::Variable(name) if name=="None"){
   if let Some(option@Ty::Option(_))=expected{
    return option.clone();
   }
   self.diagnostics.push(err("UnknownName",
    "bare None requires an Option context; write None() here"));
   return Ty::Other("<error>".into());
  }
  if let Expr::Call{callee,arguments}=expr{
   if let Expr::Variable(name)=callee.as_ref(){
    let payload=match (name.as_str(),expected){
     ("Some",Some(Ty::Option(value)))=>Some((Some(value.as_ref()),0usize)),
     ("None",Some(Ty::Option(_)))=>Some((None,0usize)),
     ("Ok",Some(Ty::Result(value,_)))=>Some((Some(value.as_ref()),0usize)),
     ("Err",Some(Ty::Result(_,error)))=>Some((Some(error.as_ref()),0usize)),
     _=>None,
    };
    if let Some((kind,_))=payload{
     let count=usize::from(kind.is_some());
     if arguments.len()!=count{
      self.diagnostics.push(err("VariantArity",format!(
       "{name} requires {count} arguments"
      )));
      return Ty::Other("<error>".into());
     }
     if let Some(payload)=kind{
      let actual=self.resolve_expected(&arguments[0],Some(payload));
      if !compatible(payload,&actual,&arguments[0]){
       self.diagnostics.push(err("TypeMismatch",format!(
        "{name} expects {payload:?}, got {actual:?}"
       )));
      }
     }
     return expected.expect("constructor type checked").clone();
    }
    if matches!(name.as_str(),"Some"|"None"|"Ok"|"Err"){
     self.diagnostics.push(err("VariantContext",format!(
      "{name} needs an explicit Option<T> or Result<T,E> expected type"
     )));
     return Ty::Other("<error>".into());
    }
   }
  }
  if let Expr::Unary{operator,operand}=expr{
   if operator=="try"{
    // Nested construction, e.g. Some(5)?, can only infer its sum
    // discriminator from the current function's return family.
    // Ordinary calls still retain their own fully declared type.
    let enclosing=self.return_ty.clone();
    let input=self.resolve_expected(operand,Some(&enclosing));
    return match (&self.return_ty,input){
     (Ty::Option(_),Ty::Option(value))=>*value,
     (Ty::Result(_,outer_error),Ty::Result(value,error))=>{
      if outer_error!=&error{
       self.diagnostics.push(err("TryErrorType",
        "Result ? error type must match the enclosing function error type"));
      }
      *value
     }
     (Ty::Option(_),_)|(Ty::Result(_,_),_)=>{
      self.diagnostics.push(err("TryOperand",
       "? requires the matching Option<T> or Result<T,E> operand"));
      Ty::Other("<error>".into())
     }
     _=>{
      self.diagnostics.push(err("TryReturn",
       "? may only be used inside an Option or Result returning function"));
      Ty::Other("<error>".into())
     }
    };
   }
  }
  self.resolve(expr)
 }
 fn resolve(&mut self,expr:&Expr)->Ty{
  match expr{
   Expr::Integer(_)=>Ty::I64,Expr::UnsignedInteger(_)=>Ty::U64,
   Expr::Boolean(_)=>Ty::Bool,
   Expr::String(_)=>Ty::String,
   Expr::Variable(name)=>{
    if name=="state"{return Ty::Other("ActorState".into());}
    // Bare None with no expected type: report the missing context
    // instead of a confusing "undefined variable: None".
    if name=="None"{
     self.diagnostics.push(err("UnknownName",
      "bare None requires an annotation, e.g. let x: Option<i64> = None;"));
     return Ty::Option(Box::new(Ty::Other("<error>".into())));
    }
    self.locals.get(name).cloned().unwrap_or_else(||{
     self.diagnostics.push(err("UnknownName",format!("undefined variable: {name}")));
     Ty::Other("<error>".into())
    })
   }
   Expr::Field{base,name}=>{
    if matches!(base.as_ref(),Expr::Variable(s) if s=="state"){
     self.fields.get(name).cloned().unwrap_or_else(||{
      self.diagnostics.push(err("UnknownField",format!("unknown Actor field: {name}")));
      Ty::Other("<error>".into())
     })
    }else{
     self.diagnostics.push(err("UnsupportedField","arbitrary record member access is not yet typed"));
     Ty::Other("<error>".into())
    }
   }
   Expr::Group(inner)=>self.resolve_expected(inner,None),
   Expr::Unary{operator,operand}=>{
    if operator=="try"{return self.resolve_expected(expr,None);}
    let value=self.resolve(operand);
    if operator=="await"{
     // Type the immediate result of a known awaitable call. A future typed
     // effect system will distinguish synchronous values from Future<T>.
     // For the bootstrap continuation pass, this is only provisional.
     return value;
    }
    if operator=="&"{
     return Ty::Other("<borrowed-reference>".into());
    }
    let expected=if operator=="!"{Ty::Bool}else{Ty::I64};
    if value!=expected{self.diagnostics.push(err("TypeMismatch",format!("{operator} needs {expected:?}, got {value:?}")));}
    expected
   }
   Expr::Call{callee,arguments}=>{
    if matches!(callee.as_ref(),Expr::Variable(name) if
     matches!(name.as_str(),"Some"|"None"|"Ok"|"Err")){
     return self.resolve_expected(expr,None);
    }
    let Expr::Variable(name)=callee.as_ref() else{
     self.diagnostics.push(err("InvalidCall","call target must be a function name"));return Ty::Other("<error>".into());
    };
    if name=="print"{for arg in arguments{self.resolve(arg);}return Ty::Unit;}
    // Typed numeric output. Overloading `print` on the static argument
    // type would need name resolution after inference; separate
    // intrinsic names keep every call unambiguously typed.
    if matches!(name.as_str(),"print_i64"|"print_u64"|"print_bool"){
     let expected=match name.as_str(){
      "print_i64"=>Ty::I64,"print_u64"=>Ty::U64,_=>Ty::Bool,
     };
     if arguments.len()!=1{
      self.diagnostics.push(err("ArgumentCount",format!("{name} expects one argument")));
     }
     for arg in arguments{
      let actual=self.resolve(arg);
      if actual!=expected{
       self.diagnostics.push(err("TypeMismatch",
        format!("{name} expects {expected:?}, got {actual:?}")));
      }
     }
     return Ty::Unit;
    }
    if name=="assert"{
     if arguments.len()!=1{self.diagnostics.push(err("ArgumentCount","assert expects one argument"));}
     for arg in arguments{
      if self.resolve(arg)!=Ty::Bool{self.diagnostics.push(err("TypeMismatch","assert expects bool"));}
     }
     return Ty::Unit;
    }
    let Some((params,return_ty))=self.functions.get(name) else{
     self.diagnostics.push(err("UnknownFunction",format!("unknown function: {name}")));
     return Ty::Other("<error>".into());
    };
    let params=params.clone();let result=return_ty.clone();
    if params.len()!=arguments.len(){self.diagnostics.push(err("ArgumentCount",format!("{name} expects {} arguments",params.len())));}
    for (index,arg) in arguments.iter().enumerate(){
     // Tagged constructors inside calls must inherit the formal
     // parameter type: pass(Some(7)) is just as well-typed as
     // let value:Option<i64>=Some(7);pass(value).
     let actual=self.resolve_expected(arg,params.get(index));
     if let Some(expected)=params.get(index){
      if !compatible(expected,&actual,arg){
       self.diagnostics.push(err("TypeMismatch",format!("argument {index}: expected {expected:?}, got {actual:?}")));
      }
     }
    }
    result
   }
   Expr::Binary{operator,left,right}=>{
    if matches!(operator.as_str(),"="|"+="|"-="|"*="|"/="){
     if !matches!(left.as_ref(),Expr::Variable(_)|Expr::Field{..}){
      self.diagnostics.push(err("InvalidAssignment","assignment target is not a place"));
     }
     let lhs=self.resolve(left);
     // Assignment inherits its destination's concrete type, just like
     // let/return/call arguments. Without this, a typed Option local
     // rejects 'value = Some(3)' as an untyped constructor.
     let rhs=self.resolve_expected(right,Some(&lhs));
     if !compatible(&lhs,&rhs,right){
      self.diagnostics.push(err("TypeMismatch","incompatible assignment types"));
     }
     if operator!="="&&!matches!(&lhs,Ty::I64|Ty::U64){
      self.diagnostics.push(err("CompoundAssignmentType",
       "compound assignment is only supported for i64/u64"));
     }
     return lhs;
    }
    let left_ty=self.resolve(left);let right_ty=self.resolve(right);
    match operator.as_str(){
     "+"|"-"|"*"|"/"|"%"=>{
      if let Some(ty)=numeric_pair(&left_ty,&right_ty,left,right){ty}
      else{
       self.diagnostics.push(err("TypeMismatch",
        "integer arithmetic expects matching i64/u64 operands"));
       Ty::Other("<error>".into())
      }
     }
     "=="|"!="=>{
      if left_ty!=right_ty&&numeric_pair(&left_ty,&right_ty,left,right).is_none(){
       self.diagnostics.push(err("TypeMismatch","comparison requires compatible types"));
      }
      Ty::Bool
     }
     "<"|"<="|">"|">="=>{
      if numeric_pair(&left_ty,&right_ty,left,right).is_none(){
       self.diagnostics.push(err("TypeMismatch","ordering expects matching integers"));
      }
      Ty::Bool
     }
     "&&"|"||"=>{
      if left_ty!=Ty::Bool||right_ty!=Ty::Bool{
       self.diagnostics.push(err("TypeMismatch","logic expects bool operands"));
      }
      Ty::Bool
     }
     _=>{self.diagnostics.push(err("UnknownOperator","unknown operator"));Ty::Other("<error>".into())}
    }
   }
  }
 }
 fn stmt(&mut self,s:&Statement){
  match s{
   Statement::Let{name,ty,value}=>{
    if let Some(ty)=ty{validate_type(ty,&mut self.diagnostics);}
    let expected=ty.as_ref().map(Ty::from_ast);
    let actual=self.resolve_expected(value,expected.as_ref());
    let selected=expected.unwrap_or_else(||actual.clone());
    if !compatible(&selected,&actual,value){
     self.diagnostics.push(err("TypeMismatch",format!("let {name}: {selected:?} cannot hold {actual:?}")));
    }
    if self.locals.insert(name.clone(),selected).is_some(){
     self.diagnostics.push(err("DuplicateBinding",format!("duplicate binding {name}")));
    }
   }
   Statement::Return(expr)=>{
    let result_type=self.return_ty.clone();
    let actual=expr.as_ref().map(|e|self.resolve_expected(e,Some(&result_type)))
     .unwrap_or(Ty::Unit);
    let accepted=expr.as_ref().is_some_and(|e|compatible(&self.return_ty,&actual,e))||
      (expr.is_none()&&self.return_ty==Ty::Unit);
    if !accepted{
     self.diagnostics.push(err("ReturnType",format!("expected {:?}, got {actual:?}",self.return_ty)));
    }
   }
   Statement::Expr(expr)=>{self.resolve(expr);}
   Statement::Block(body)=>{
    let original=self.locals.clone();
    for s in body{self.stmt(s);}
    self.locals=original;
   }
   Statement::If{condition,then_body,else_body}=>{
    if self.resolve(condition)!=Ty::Bool{
     self.diagnostics.push(err("TypeMismatch","if condition must be bool"));
    }
    let original=self.locals.clone();
    for s in then_body{self.stmt(s);}
    self.locals=original.clone();
    for s in else_body{self.stmt(s);}
    self.locals=original;
   }
   Statement::While{condition,body}=>{
    if self.resolve(condition)!=Ty::Bool{
     self.diagnostics.push(err("TypeMismatch","while condition must be bool"));
    }
    let original=self.locals.clone();
    self.loop_depth+=1;
    for s in body{self.stmt(s);}
    self.loop_depth-=1;
    self.locals=original;
   }
   Statement::Break|Statement::Continue=>{
    if self.loop_depth==0{
     self.diagnostics.push(err("LoopControlOutsideLoop",
      "break and continue are only permitted inside while loops"));
    }
   }
   Statement::Match{scrutinee,arms}=>{
    // A directly constructed sum has no intrinsic Result/Option type.
    // Match the same strict contextual convention as tagged MIR: only
    // the current function's explicit sum return type can provide it.
    // Grouping is transparent to contextual type propagation.
    fn direct_variant(expr:&Expr)->bool{
     match expr{
      Expr::Group(inner)=>direct_variant(inner),
      Expr::Call{callee,..}=>matches!(callee.as_ref(),
       Expr::Variable(name) if matches!(
        name.as_str(),"Some"|"None"|"Ok"|"Err"
       )),
      _=>false,
     }
    }
    let expected=if direct_variant(scrutinee)&&
     matches!(self.return_ty,Ty::Option(_)|Ty::Result(_,_)){
     Some(self.return_ty.clone())
    }else{None};
    let scrutinee_ty=self.resolve_expected(scrutinee,expected.as_ref());
    let mut bool_seen=HashSet::new();
    let mut integers=HashSet::new();
    let mut wide_integers=HashSet::new();
    let mut wildcard=false;
    let mut variants=HashSet::new();
    let original=self.locals.clone();
    for (index,arm) in arms.iter().enumerate(){
     self.locals=original.clone();
     let already_complete=match &scrutinee_ty{
      Ty::Bool=>bool_seen.len()==2,
      Ty::Option(_)=>variants.contains("Some")&&variants.contains("None"),
      Ty::Result(_,_)=>variants.contains("Ok")&&variants.contains("Err"),
      _=>false,
     };
     if wildcard||already_complete{
      self.diagnostics.push(err("UnreachablePattern",
       format!("match arm {index} is unreachable")));
     }
     match &arm.pattern{
      Pattern::Wildcard=>{
       wildcard=true;
      }
      Pattern::Bool(value)=>{
       if scrutinee_ty!=Ty::Bool{
        self.diagnostics.push(err("PatternTypeMismatch",
         format!("boolean pattern for {scrutinee_ty:?}")));
       }
       if !bool_seen.insert(*value){
        self.diagnostics.push(err("UnreachablePattern",
         format!("duplicate boolean pattern {value}")));
       }
      }
      Pattern::Integer(value)=>{
       if !matches!(scrutinee_ty,Ty::I64|Ty::U64)||
        (scrutinee_ty==Ty::U64&&*value<0){
        self.diagnostics.push(err("PatternTypeMismatch",
         format!("integer pattern {value} for {scrutinee_ty:?}")));
       }
       if !integers.insert(*value){
        self.diagnostics.push(err("UnreachablePattern",
         format!("duplicate integer pattern {value}")));
       }
      }
      Pattern::UnsignedInteger(value)=>{
       if scrutinee_ty!=Ty::U64{
        self.diagnostics.push(err("PatternTypeMismatch",
         format!("unsigned integer pattern {value} for {scrutinee_ty:?}")));
       }
       if !wide_integers.insert(*value){
        self.diagnostics.push(err("UnreachablePattern",
         format!("duplicate unsigned integer pattern {value}")));
       }
      }
      Pattern::Variant{name,binding}=>{
       let payload=match (&scrutinee_ty,name.as_str()){
        (Ty::Option(t),"Some")=>Some(Some((**t).clone())),
        (Ty::Option(_),"None")=>Some(None),
        (Ty::Result(t,_),"Ok")=>Some(Some((**t).clone())),
        (Ty::Result(_,e),"Err")=>Some(Some((**e).clone())),
        _=>None,
       };
       if let Some(payload)=payload{
        if !variants.insert(name.clone()){
         self.diagnostics.push(err("UnreachablePattern",
          format!("duplicate variant pattern {name}")));
        }
        if payload.is_some()!=binding.is_some(){
         self.diagnostics.push(err("PatternTypeMismatch",
          format!("wrong variant binding arity for {name}")));
        }
        if let (Some(ty),Some(var))=(payload,binding){
         // A payload wildcard accepts the variant but does not add
         // an accessible variable to the arm's lexical scope.
         if var!="_"{
          if original.contains_key(var){
           self.diagnostics.push(err("DuplicateBinding",
            format!("pattern binding shadows existing local {var}")));
          }else{
           self.locals.insert(var.clone(),ty);
          }
         }
        }
       }else{
        self.diagnostics.push(err("PatternTypeMismatch",
         format!("variant {name} for {scrutinee_ty:?}")));
       }
      }
     }
     for stmt in &arm.body{self.stmt(stmt);}
     self.locals=original.clone();
    }
    let sum_complete=match &scrutinee_ty{
     Ty::Option(_)=>variants.contains("Some")&&variants.contains("None"),
     Ty::Result(_,_)=>variants.contains("Ok")&&variants.contains("Err"),
     _=>false,
    };
    if !(wildcard||sum_complete||scrutinee_ty==Ty::Bool&&bool_seen.len()==2){
     self.diagnostics.push(err("NonExhaustiveMatch",
      "match requires exhaustive patterns or a final wildcard"));
    }
   }

  }
 }
}
/// Conservative CFG return coverage for all syntax currently emitted
/// by the scalar and Actor frontends. A while loop never proves a
/// return (its condition might be false), and a nonexhaustive integer
/// match cannot prove a value even if all listed arms return.
fn block_returns(body:&[Statement])->bool{
 for statement in body{
  if statement_returns(statement){return true;}
 }
 false
}
fn statement_returns(statement:&Statement)->bool{
 match statement{
  Statement::Return(_)=>true,
  Statement::Block(body)=>block_returns(body),
  Statement::If{then_body,else_body,..}=>!else_body.is_empty()&&
   block_returns(then_body)&&block_returns(else_body),
  Statement::Match{arms,..}=>{
   let exhaustive=arms.iter().any(|arm|matches!(&arm.pattern,Pattern::Wildcard))||
    (arms.iter().any(|arm|matches!(&arm.pattern,Pattern::Bool(true)))&&
     arms.iter().any(|arm|matches!(&arm.pattern,Pattern::Bool(false))))||
    (arms.iter().any(|arm|matches!(&arm.pattern,Pattern::Variant{name,..} if name=="Some"))&&
     arms.iter().any(|arm|matches!(&arm.pattern,Pattern::Variant{name,..} if name=="None")))||
    (arms.iter().any(|arm|matches!(&arm.pattern,Pattern::Variant{name,..} if name=="Ok"))&&
     arms.iter().any(|arm|matches!(&arm.pattern,Pattern::Variant{name,..} if name=="Err")));
   exhaustive&&!arms.is_empty()&&arms.iter().all(|arm|block_returns(&arm.body))
  }
  Statement::Let{..}|Statement::Expr(_)|Statement::While{..}|
  Statement::Break|Statement::Continue=>false,
 }
}
fn has_try_expr(expr:&Expr)->bool{
 match expr{
  Expr::Unary{operator,operand}=>operator=="try"||has_try_expr(operand),
  Expr::Binary{left,right,..}=>has_try_expr(left)||has_try_expr(right),
  Expr::Group(inner)|Expr::Field{base:inner,..}=>has_try_expr(inner),
  Expr::Call{callee,arguments}=>has_try_expr(callee)||
   arguments.iter().any(has_try_expr),
  _=>false,
 }
}
fn has_try_statements(body:&[Statement])->bool{
 body.iter().any(|statement|match statement{
  Statement::Let{value,..}|Statement::Expr(value)=>has_try_expr(value),
  Statement::Return(value)=>value.as_ref().is_some_and(has_try_expr),
  Statement::Block(body)=>has_try_statements(body),
  Statement::If{condition,then_body,else_body}=>has_try_expr(condition)||
   has_try_statements(then_body)||has_try_statements(else_body),
  Statement::While{condition,body}=>has_try_expr(condition)||
   has_try_statements(body),
  Statement::Break|Statement::Continue=>false,
  Statement::Match{scrutinee,arms}=>has_try_expr(scrutinee)||
   arms.iter().any(|arm|has_try_statements(&arm.body)),
 })
}
fn is_sum_type(ty:&Type)->bool{
 matches!(ty.name.as_str(),"Option"|"Result")||
 ty.arguments.iter().any(is_sum_type)
}
fn check_fn(
 f:&Function, fields:&HashMap<String,Ty>,
 functions:&HashMap<String,(Vec<Ty>,Ty)>,in_actor:bool
)->Vec<Diagnostic>{
 let mut diagnostics=Vec::new();
 // Native Actor continuations and async functions do not yet have
 // a tagged value frame ABI or rollback-safe ? early-return lowering.
 // Reject explicitly at HIR instead of accepting and silently
 // generating a scalar/old-frame continuation.
 if (f.is_async||in_actor)&&(
  has_try_statements(&f.body)||
  f.output.as_ref().is_some_and(is_sum_type)||
  f.params.iter().any(|parameter|is_sum_type(&parameter.ty))
 ){
  diagnostics.push(err("SumBackendUnsupported",
   "Option/Result and ? are not yet supported in Actor/async code generation"));
 }
 let mut locals=HashMap::new();
 for param in &f.params{
  validate_type(&param.ty,&mut diagnostics);
  if locals.insert(param.name.clone(),Ty::from_ast(&param.ty)).is_some(){
   diagnostics.push(err("DuplicateParameter",format!("duplicate parameter {}",param.name)));
  }
 }
 if let Some(output)=&f.output{validate_type(output,&mut diagnostics);}
 let mut ctx=Context{locals,fields:fields.clone(),functions,diagnostics,
  return_ty:f.output.as_ref().map(Ty::from_ast).unwrap_or(Ty::Unit),
  loop_depth:0};
 // The final expression of a value-returning function is an implicit
 // return, so it is checked against the declared return type instead
 // of being resolved without context. Without this, `None` and `Some`
 // in tail position could not infer their payload type.
 let total=f.body.len();
 for (index,stmt) in f.body.iter().enumerate(){
  if index+1==total&&f.output.is_some(){
   if let Statement::Expr(expr)=stmt{
    let expected=ctx.return_ty.clone();
    let actual=ctx.resolve_expected(expr,Some(&expected));
    if !compatible(&expected,&actual,expr){
     ctx.diagnostics.push(err("ReturnType",format!(
      "implicit return of {actual:?} cannot satisfy {expected:?}")));
    }
    continue;
   }
  }
  ctx.stmt(stmt);
 }
 // A non-unit function must return on EVERY reachable control-flow
 // path. Previously a branch-only return could fall through the
 // native LLVM function, which is an ABI and type-safety hazard.
 // A trailing expression is the implicit return value, so it counts
 // as a return path here; its type is enforced during MIR lowering.
 let tail_returns=matches!(f.body.last(),Some(Statement::Expr(_)));
 if f.output.is_some()&&ctx.return_ty!=Ty::Unit&&
    !block_returns(&f.body)&&!tail_returns{
  ctx.diagnostics.push(err("MissingReturn",format!(
   "function {} can fall through without returning {:?}",f.name,ctx.return_ty
  )));
 }
 ctx.diagnostics
}
fn check_actor(actor:&Actor,funcs:&HashMap<String,(Vec<Ty>,Ty)>)->Vec<Diagnostic>{
 let mut errs=Vec::new();let mut fields=HashMap::new();
 let mut field_ids=HashSet::new();
 for field in &actor.state{
  if let Some(id)=field.id{
   if id==0||!field_ids.insert(id){
    errs.push(err("InvalidStateFieldId",
     format!("zero or duplicate state field ID {id}")));
   }
  }
  validate_type(&field.ty,&mut errs);
  let ty=Ty::from_ast(&field.ty);
  if fields.insert(field.name.clone(),ty.clone()).is_some(){
   errs.push(err("DuplicateField",format!("duplicate field {}",field.name)));
  }
  let literal_ty=match &field.initial{
   Expr::Integer(_)=>Ty::I64,Expr::UnsignedInteger(_)=>Ty::U64,
   Expr::Boolean(_)=>Ty::Bool,
   Expr::String(_)=>Ty::String,_=>Ty::Other("<expression>".into()),
  };
  if !compatible(&ty,&literal_ty,&field.initial){
   errs.push(err("TypeMismatch",format!("invalid initializer for {}",field.name)));
  }
 }
 let mut handler_ids=HashSet::new();
 for handler in &actor.handlers{
  if let Some(id)=handler.message_id{
   if id==0||!handler_ids.insert(id){
    errs.push(err("InvalidHandlerId",
     format!("zero or duplicate handler message ID {id}")));
   }
  }
  errs.extend(check_fn(handler,&fields,funcs,true));
 }
 let mut edges=HashSet::new();
 for upgrade in &actor.upgrades{
  if upgrade.from==0||upgrade.from>=upgrade.to||
     !edges.insert((upgrade.from,upgrade.to))||
     actor.state_version.is_some_and(|version|upgrade.to>version){
   errs.push(err("InvalidUpgrade",
    format!("invalid, duplicate or out-of-range upgrade {} -> {} for declared {:?}",upgrade.from,upgrade.to,actor.state_version)));
  }
 }
 errs
}
pub fn check(program:&Program)->Vec<Diagnostic>{
 let mut errors=Vec::new();let mut functions=HashMap::new();let mut names=HashSet::new();
 if !program.imports.is_empty(){
  errors.push(err("UnlinkedImports",
   "module imports must be resolved with the project linker before HIR"));
 }
 for item in &program.items{
  let name=match item{Item::Function(f)=>&f.name,Item::Actor(a)=>&a.name};
  if !names.insert(name.clone()){errors.push(err("DuplicateItem",format!("duplicate item {name}")));}
  if let Item::Function(f)=item{
   // Constructors are contextual language forms. A user function
   // cannot shadow one and silently change the shape of a tagged sum.
   if matches!(f.name.as_str(),"Some"|"None"|"Ok"|"Err"){
    errors.push(err("ReservedConstructor",format!(
     "{} is a reserved tagged variant constructor",f.name
    )));
   }
   functions.insert(f.name.clone(),(f.params.iter().map(|p|Ty::from_ast(&p.ty)).collect(),
    f.output.as_ref().map(Ty::from_ast).unwrap_or(Ty::Unit)));
  }
 }
 for item in &program.items{
  match item{
   Item::Function(f)=>{
    if !f.type_params.is_empty(){
     errors.push(err("GenericNotSpecialized",format!(
      "function {} must be specialized before HIR type checking",f.name
     )));
    }else{
     errors.extend(check_fn(f,&HashMap::new(),&functions,false));
    }
   },
   Item::Actor(actor)=>errors.extend(check_actor(actor,&functions)),
  }
 }
 errors
}
#[cfg(test)]
mod tests{
 use super::*;
 use ucellc_parser::parse;
 #[test]
 fn nested_option_result_construction_and_pattern_binding_keep_types(){
  let source=r#"
   fn identity(x:Option<Result<u64,bool>>)->Option<Result<u64,bool>>{
    match x {
     Some(inner)=>{
      match inner {
       Ok(number)=>{return Some(Ok(number));},
       Err(reason)=>{return Some(Err(reason));}
      }
     },
     None=>{return None();}
    }
   }
   fn main()->Option<Result<u64,bool>>{
    let original:Option<Result<u64,bool>>=Some(Ok(18446744073709551615));
    return identity(original);
   }
  "#;
  let ast=parse(source).unwrap();
  assert!(check(&ast).is_empty(),"{:?}",check(&ast));
 }
 #[test]
 fn nested_sum_constructor_rejects_inner_payload_or_family_mismatch(){
  for source in [
   "fn main()->Option<Result<u64,bool>>{return Some(Ok(false));}",
   "fn main()->Option<Result<u64,bool>>{return Some(Some(7));}",
   "fn main()->Result<Option<i64>,bool>{return Err(7);}",
   "fn main()->Option<Result<u64,bool>>{return Ok(7);}",
  ]{
   let ast=parse(source).unwrap();
   assert!(!check(&ast).is_empty(),"{source}");
  }
 }
 #[test]
 fn full_width_u64_match_patterns_are_typed_and_deduplicated(){
  let ok=parse("fn main(x:u64)->u64{match x{18446744073709551615=>{return 1;},_=>{return 0;}}}").unwrap();
  assert!(check(&ok).is_empty());
  let bad=parse("fn main(x:i64)->i64{match x{18446744073709551615=>{return 1;},_=>{return 0;}}}").unwrap();
  assert!(!check(&bad).is_empty());
  let dupe=parse("fn main(x:u64)->u64{match x{18446744073709551615=>{return 1;},18446744073709551615=>{return 2;},_=>{return 0;}}}").unwrap();
  assert!(!check(&dupe).is_empty());
 }
 #[test]
 fn full_width_u64_is_typed_unsigned_and_rejects_signed_returns(){
  let accepted=parse("fn main()->u64{return 18446744073709551615;}").unwrap();
  assert!(check(&accepted).is_empty());
  let rejected=parse("fn main()->i64{return 18446744073709551615;}").unwrap();
  assert!(!check(&rejected).is_empty());
 }

 #[test]
 fn allows_u64_arithmetic_with_unsigned_literal(){
  let ast=parse("actor Account { state { @id(1) balance:u64 = 50 } on @id(1) Add(delta:u64)->u64 { state.balance += 1; state.balance += delta; return state.balance; } }").unwrap();
  assert!(check(&ast).is_empty());
 }
 #[test]
 fn actor_versions_and_stable_ids_are_semantically_checked(){
  let valid=parse("@state_version(2) actor A { state { @id(1) n:u64=0, @id(2) active:bool=true } on @id(3) Read()->u64 { return state.n; } upgrade from 1 to 2 (old: V1) { return old; } }").unwrap();
  assert!(check(&valid).is_empty());
  let duplicate=parse("@state_version(2) actor A { state { @id(1) n:u64=0, @id(1) m:u64=0 } on @id(7) Read() {} on @id(7) Write() {} upgrade from 1 to 3 (old: V1) {} }").unwrap();
  let diagnostics=check(&duplicate);
  assert!(diagnostics.iter().any(|d|d.code=="InvalidStateFieldId"));
  assert!(diagnostics.iter().any(|d|d.code=="InvalidHandlerId"));
  assert!(diagnostics.iter().any(|d|d.code=="InvalidUpgrade"));
 }
 #[test]
 fn typed_sum_assignment_uses_lhs_context_and_checks_compound_ops(){
  let valid=parse(r#"
   fn main()->Option<i64>{
    let count:i64=0;
    let maybe:Option<i64>=None();
    if true{count+=1;maybe=Some(count);}
    else{count=2;maybe=None();}
    return maybe;
   }
  "#).unwrap();
  assert!(check(&valid).is_empty());
  let invalid=parse(r#"
   fn main()->Option<i64>{
    let maybe:Option<i64>=None();
    maybe+=Some(3);
    return maybe;
   }
  "#).unwrap();
  assert!(check(&invalid).iter().any(|d|
   d.code=="CompoundAssignmentType"));
 }
 #[test]
 fn direct_sum_constructor_match_infers_only_declared_return_family(){
  let valid=parse(r#"
   fn choose()->Option<i64>{
    match (Some(4)) {
     Some(value)=>{return Some(value+1);},
     None=>{return None();}
    }
   }
   fn fail()->Result<i64,bool>{
    match Err(false){
     Ok(value)=>{return Ok(value);},
     Err(reason)=>{return Err(reason);}
    }
   }
  "#).unwrap();
  assert!(check(&valid).is_empty());
  let ambiguous=parse(r#"
   fn main()->i64{
    match Some(7){
     Some(value)=>{return value;},
     None=>{return 0;}
    }
   }
  "#).unwrap();
  assert!(check(&ambiguous).iter().any(|d|d.code=="VariantContext"));
  let wrong=parse(r#"
   fn f()->Result<i64,bool>{
    match Some(5) {
     Ok(value)=>{return Ok(value);},
     Err(value)=>{return Err(value);}
    }
   }
  "#).unwrap();
  assert!(check(&wrong).iter().any(|d|d.code=="VariantContext"));
 }
 #[test]
 fn match_exhaustiveness_type_and_unreachable_diagnostics(){
  let good=parse("fn choose(v:bool)->i64 { match v { true => { return 1; }, false => { return 2; } } }").unwrap();
  assert!(check(&good).is_empty());
  let incomplete=parse("fn choose(v:i64) { match v { 1 => { return; } } }").unwrap();
  assert!(check(&incomplete).iter().any(|d|d.code=="NonExhaustiveMatch"));
  let duplicate=parse("fn choose(v:bool) { match v { true => { return; }, true => { return; }, _ => { return; } } }").unwrap();
  assert!(check(&duplicate).iter().any(|d|d.code=="UnreachablePattern"));
  let mismatch=parse("fn choose(v:u64) { match v { -1 => { return; }, _ => { return; } } }").unwrap();
  assert!(check(&mismatch).iter().any(|d|d.code=="PatternTypeMismatch"));
 }
 #[test]
 fn option_result_constructors_and_try_have_distinct_hir_types(){
  let valid=ucellc_parser::parse(
   "fn maybe(flag:bool)->Option<i64>{if flag{return Some(7);}else{return None();}}     fn calc(flag:bool)->Result<i64,bool>{return Ok(9);}     fn use_maybe()->Option<i64>{let n:i64=maybe(true)?;return Some(n);}     fn use_result()->Result<i64,bool>{let n:i64=calc(true)?;return Ok(n);}"
  ).unwrap();
  let errors=check(&valid);
  assert!(errors.is_empty(),"unexpected sum diagnostics: {errors:?}");
 }
 #[test]
 fn asynchronous_actor_sum_effects_fail_explicitly_before_native_lowering(){
  for source in [
   "async fn task()->Result<i64,bool>{return Ok(4);}",
   "actor A { state {} on @id(1) Get()->Option<i64>{return None();} }",
   "actor A { state {} async on @id(1) Get()->Result<i64,bool>{return Ok(3);} }",
  ]{
   let ast=parse(source).unwrap();
   assert!(check(&ast).iter().any(|d|d.code=="SumBackendUnsupported"),
    "unsupported async/actor tagged ABI was admitted: {source}");
  }
 }
 #[test]
 fn sum_constructors_are_not_shadowable_functions(){
  let ast=parse(
   "fn Some(n:i64)->i64{return n;} fn main()->i64{return Some(7);}"
  ).unwrap();
  assert!(check(&ast).iter().any(|d|d.code=="ReservedConstructor"));
 }
 #[test]
 fn sum_constructor_arguments_use_known_function_parameter_types(){
  let ast=parse(
   "fn forward(value:Option<i64>)->Option<i64>{return value;} \
    fn main()->Option<i64>{return forward(Some(7));}"
  ).unwrap();
  let diagnostics=check(&ast);
  assert!(diagnostics.is_empty(),
   "tagged actual should inherit formal type: {diagnostics:?}");
  let bad=parse(
   "fn forward(value:Result<i64,bool>)->Result<i64,bool>{return value;} \
    fn main()->Result<i64,bool>{return forward(Some(7));}"
  ).unwrap();
  assert!(!check(&bad).is_empty(),
   "wrong tagged constructor family must be rejected");
 }
 #[test]
 fn nested_variant_propagation_infers_enclosing_sum_family(){
  let ast=parse(
   "fn value()->Option<i64>{let x:i64=Some(9)?;return Some(x);}     fn error()->Result<i64,bool>{let x:i64=Ok(7)?;return Ok(x);}"
  ).unwrap();
  let d=check(&ast);
  assert!(d.is_empty(),"variant propagation: {d:?}");
 }
 #[test]
 fn contextual_constructors_work_inside_groups_and_nested_sum_values(){
  let ast=ucellc_parser::parse(
   "fn outer()->Option<Result<i64,bool>>{return (Some(Ok(7)));}     fn no_value()->Option<i64>{return (None());}     fn error()->Result<i64,bool>{return (Err(true));}"
  ).unwrap();
  let errors=check(&ast);
  assert!(errors.is_empty(),"nested tagged types: {errors:?}");
 }
 #[test]
 fn try_rejects_mismatched_error_types_and_unwrapped_scalar(){
  let cases=[
   ("fn a()->Result<i64,bool>{return Ok(1);} fn b()->Result<i64,i64>{let n:i64=a()?;return Ok(n);}",
     "TryErrorType"),
   ("fn a()->i64{return 1;} fn b()->Result<i64,bool>{return Ok(a()?);}",
     "TryOperand"),
   ("fn a()->Result<i64,bool>{return Ok(1);} fn b()->i64{return a()?;}",
     "TryReturn"),
   ("fn a()->Option<i64>{return Some(true);}",
     "TypeMismatch"),
   ("fn a()->Result<i64,bool>{return None();}",
     "VariantContext"),
   ("fn a()->Option{return None();}",
     "TypeArity"),
  ];
  for (source,expected) in cases{
   let ast=ucellc_parser::parse(source).unwrap();
   let diagnostics=check(&ast);
   assert!(diagnostics.iter().any(|d|d.code==expected),
    "{expected} missing in {diagnostics:?}");
  }
 }
 #[test]
 fn hir_rejects_unlinked_imports(){
  let ast=parse(
   "module app.main; import app.math; fn main()->i64{return 1;}"
  ).unwrap();
  assert!(check(&ast).iter().any(|d|d.code=="UnlinkedImports"));
 }
 #[test]
 fn hir_rejects_unspecialized_generic_templates(){
  let raw=parse("fn id<T>(x:T)->T{return x;} fn main()->i64{return id(5);}")
   .unwrap();
  assert!(check(&raw).iter().any(|d|d.code=="GenericNotSpecialized"));
 }
 #[test]
 fn nonunit_return_is_required_on_every_control_flow_path(){
  let accepted=[
   "fn f(b:bool)->i64 { if b { return 1; } else { return 2; } }",
   "fn f(b:bool)->i64 { match b { true => { return 1; }, false => { return 2; } } }",
   "fn f(v:i64)->i64 { match v { 1 => { return 1; }, _ => { return 2; } } }",
  ];
  for source in accepted{
   let program=parse(source).unwrap();
   assert!(check(&program).iter().all(|e|e.code!="MissingReturn"),
    "all-path return was rejected: {source}");
  }
  let rejected=[
   "fn f(b:bool)->i64 { if b { return 1; } }",
   "fn f(v:i64)->i64 { match v { 1 => { return 1; }, _ => { let x=2; } } }",
   "fn f(b:bool)->i64 { while b { return 1; } }",
   "fn f()->i64 { let n:i64=3; }",
  ];
  for source in rejected{
   let program=parse(source).unwrap();
   assert!(check(&program).iter().any(|e|e.code=="MissingReturn"),
    "missing return was accepted: {source}");
  }
 }
 #[test]
 fn hir_validates_sum_match_exhaustiveness_and_binding_scope(){
  let source="fn f(input:Result<i64,bool>)->Result<i64,bool>{match input {Ok(n)=>{return Ok(n+1);},Err(e)=>{return Err(e);}}}";
  let diagnostics=check(&parse(source).unwrap());
  assert!(diagnostics.is_empty(),"valid variant match: {diagnostics:?}");
  let bad=[
   ("fn f(x:Option<i64>)->Option<i64>{match x {Some(n)=>{return Some(n);}}}","NonExhaustiveMatch"),
   ("fn f(x:Option<i64>)->Option<i64>{match x {Err(n)=>{return None();},_=>{return None();}}}","PatternTypeMismatch"),
   ("fn f(x:Option<i64>)->Option<i64>{match x {Some(n)=>{return Some(n);},None()=>{return None();}} return Some(n);}","UnknownVariable"),
  ];
  for (src,_expected) in bad{
   assert!(!check(&parse(src).unwrap()).is_empty(),"bad pattern accepted: {src}");
  }
 }
 #[test]
 fn variant_payload_wildcard_is_not_an_accessible_binding(){
  let source=
   "fn f(v:Result<i64,bool>)->Result<i64,bool>{ \
    match v{Ok(_)=>{return Ok(1);},Err(_)=>{return Err(false);}}}";
  assert!(check(&parse(source).unwrap()).is_empty());
  let wrong=
   "fn f(v:Option<i64>)->Option<i64>{ \
    match v{Some(_)=>{return Some(_);},None=>{return None();}}}";
  assert!(!check(&parse(wrong).unwrap()).is_empty());
 }
 #[test]
 fn match_rejects_redundant_boolean_and_sum_wildcards(){
  for source in [
   "fn f(x:bool)->i64{match x{true=>{return 1;},false=>{return 2;},_=>{return 3;}}}",
   "fn f(x:Option<i64>)->i64{match x{Some(n)=>{return n;},None()=>{return 0;},_=>{return 9;}}}",
   "fn f(x:Result<i64,bool>)->i64{match x{Err(e)=>{return 0;},Ok(n)=>{return n;},_=>{return 9;}}}",
  ]{
   let d=check(&parse(source).unwrap());
   assert!(d.iter().any(|d|d.code=="UnreachablePattern"),"{d:?}");
  }
 }
 #[test]
 fn invalid_variant_arm_does_not_inherit_previous_binding(){
  let src="fn f(x:Option<i64>)->i64{match x{Some(n)=>{return n;},Err(e)=>{return n;},_=>{return 0;}}}";
  let d=check(&parse(src).unwrap());
  assert!(!d.is_empty(),"invalid branch unexpectedly passed HIR");
 }
 #[test]
 fn break_continue_require_enclosing_loop_scope(){
  for source in [
   "fn main()->i64{break;return 0;}",
   "fn main()->i64{continue;return 0;}",
   "fn main()->i64{if true{break;}return 0;}"
  ]{
   let diagnostics=check(&parse(source).unwrap());
   assert!(diagnostics.iter().any(|diagnostic|
    diagnostic.code=="LoopControlOutsideLoop"),"{diagnostics:?}");
  }
  let valid=parse(r#"
   fn main()->i64{
    let x:i64=0;
    while x<5{
     if x==1{continue;}
     while x<3{break;}
     break;
    }
    return 1;
   }
  "#).unwrap();
  assert!(!check(&valid).iter().any(|diagnostic|
   diagnostic.code=="LoopControlOutsideLoop"));
 }
 #[test]
 fn rejects_type_error(){
  let ast=parse("fn main() -> i64 { let n: bool = 5; return 3; }").unwrap();
  assert!(check(&ast).iter().any(|e|e.code=="TypeMismatch"));
 }
}
