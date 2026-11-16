//! Recursive-descent .cer AST and Pratt expression parser.
use std::ops::Range;
use std::collections::HashSet;
use ucellc_lexer::{tokenize,Kind,Token};
pub mod comprehension;
pub mod value_builtins;
mod anonymous;
pub fn is_anonymous_name(name:&str)->bool{name.starts_with("__ucell_lambda_")}

#[derive(Clone,Debug,PartialEq,Eq)]
pub struct Diagnostic{pub span:Range<usize>,pub message:String}
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct Program{
 pub module:Option<String>,
 /// Explicit dotted module dependencies, resolved only by the
 /// bounded multi-file project linker (never network-loaded).
 pub imports:Vec<String>,
 pub types:Vec<TypeDecl>,
 pub items:Vec<Item>,
}
#[derive(Clone,Debug,PartialEq,Eq)]
pub enum TypeDecl{Struct(StructDecl),Enum(EnumDecl)}
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct StructDecl{pub name:String,pub fields:Vec<Parameter>,pub public:bool}
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct EnumDecl{pub name:String,pub variants:Vec<EnumVariant>,pub public:bool}
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct EnumVariant{pub name:String,pub payload:Option<Type>}
#[derive(Clone,Debug,PartialEq,Eq)]
pub enum Item{Function(Function),Actor(Actor)}
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct Type{pub name:String,pub arguments:Vec<Type>}
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct Parameter{pub name:String,pub ty:Type}
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct Function{
 pub name:String,pub type_params:Vec<String>,
 /// Optional built-in constraint parallel to type_params. None permits
 /// supported concrete values, including Owned/nominal types. Scalar is
 /// i64/u64/bool, Integer is i64/u64 and Bool is bool. No trait dispatch.
 pub type_bounds:Vec<Option<String>>,pub is_async:bool,pub public:bool,pub message_id:Option<u32>,
 pub params:Vec<Parameter>,pub output:Option<Type>,pub body:Vec<Statement>,
}
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct Actor{
 pub name:String,pub state_version:Option<u32>,
 pub params:Vec<Parameter>,pub state:Vec<StateField>,
 pub handlers:Vec<Function>,pub upgrades:Vec<UpgradeDecl>,
}
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct StateField{pub id:Option<u32>,pub name:String,pub ty:Type,pub initial:Expr}
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct UpgradeDecl{pub from:u32,pub to:u32,pub old_parameter:String,pub body:Vec<Statement>}
#[derive(Clone,Debug,PartialEq,Eq)]
pub enum Statement{
 Let{name:String,ty:Option<Type>,value:Expr},
 Return(Option<Expr>),Expr(Expr),Block(Vec<Statement>),
 Match{scrutinee:Expr,arms:Vec<MatchArm>},
 If{condition:Expr,then_body:Vec<Statement>,else_body:Vec<Statement>},
 While{condition:Expr,body:Vec<Statement>},
 For{name:String,iterable:Expr,body:Vec<Statement>},
 Break,Continue,
}
#[derive(Clone,Debug,PartialEq,Eq)]
pub enum Pattern{
 Wildcard,Bool(bool),Integer(i64),UnsignedInteger(u64),
 /// Built-in sum or qualified enum variant, with an optional payload binding.
 Variant{name:String,binding:Option<String>},
}
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct MatchArm{pub pattern:Pattern,pub body:Vec<Statement>}
#[derive(Clone,Debug,PartialEq,Eq)]
pub enum ComprehensionOutput{
 List(Box<Expr>),Map{key:Box<Expr>,value:Box<Expr>},Binary(Vec<Expr>),
}
#[derive(Clone,Debug,PartialEq,Eq)]
pub enum Qualifier{
 Generate{name:String,iterable:Expr},
 MapGenerate{key:String,value:String,iterable:Expr},
 BinaryGenerate{name:String,iterable:Expr},Filter(Expr),
}
#[derive(Clone,Debug,PartialEq,Eq)]
pub enum Expr{
 Integer(i64),UnsignedInteger(u64),Boolean(bool),String(String),Variable(String),
 Unary{operator:String,operand:Box<Expr>},
 Binary{operator:String,left:Box<Expr>,right:Box<Expr>},
 Call{callee:Box<Expr>,arguments:Vec<Expr>},
 Field{base:Box<Expr>,name:String},
 Record{name:String,fields:Vec<(String,Expr)>},
 Array(Vec<Expr>),
 MapLiteral(Vec<(Expr,Expr)>),BinaryLiteral(Vec<Expr>),
 Comprehension{output:ComprehensionOutput,qualifiers:Vec<Qualifier>},
 Index{base:Box<Expr>,index:Box<Expr>},
 Slice{base:Box<Expr>,start:Option<Box<Expr>>,end:Option<Box<Expr>>},
 Group(Box<Expr>),
}
enum Declaration{Item(Item),Type(TypeDecl)}
struct Parser{tokens:Vec<Token>,pos:usize,diagnostics:Vec<Diagnostic>,lifted:Vec<Function>,type_scope:Vec<(String,Option<String>)>}
impl Parser{
 fn at(&self,s:&str)->bool{
  match &self.current().kind{Kind::Ident(v)=>v==s,Kind::Symbol(v)=>*v==s,_=>false}
 }
 fn current(&self)->&Token{&self.tokens[self.pos.min(self.tokens.len()-1)]}
 fn eof(&self)->bool{matches!(self.current().kind,Kind::Eof)}
 fn advance(&mut self){if !self.eof(){self.pos+=1;}}
 fn eat(&mut self,s:&str)->bool{if self.at(s){self.advance();true}else{false}}
 fn fail<T>(&self,message:impl Into<String>)->Result<T,Diagnostic>{
  Err(Diagnostic{span:self.current().span.clone(),message:message.into()})
 }
 fn expect(&mut self,s:&str)->Result<(),Diagnostic>{
  if self.eat(s){Ok(())}else{self.fail(format!("expected {s}"))}
 }
 /// In a type, consume one closing byte from >> or >= and leave the
 /// remaining token/span for its caller. Expression/binary parsing
 /// continues to see the original operators outside a type context.
 fn type_close(&mut self)->Result<(),Diagnostic>{
  if self.at(">>"){
   let token=&mut self.tokens[self.pos];token.kind=Kind::Symbol(">");token.span.start+=1;Ok(())
  }else if self.at(">="){
   let token=&mut self.tokens[self.pos];
   token.kind=Kind::Symbol("=");
   token.span.start+=1;
   Ok(())
  }else{self.expect(">")}
 }
 fn name(&mut self)->Result<String,Diagnostic>{
  if let Kind::Ident(name)=self.current().kind.clone(){
   // Loop control words must not be reused as function, module,
   // variable or pattern binding identifiers.
   if matches!(name.as_str(),"break"|"continue"|"for"|"in"){
    return self.fail("reserved loop control keyword is not an identifier");
   }
   self.advance();Ok(name)
  }else{self.fail("expected identifier")}
 }
 fn qualified_name(&mut self)->Result<String,Diagnostic>{
  let mut name=self.name()?;
  while self.eat("::"){name.push_str("::");name.push_str(&self.name()?);}
  Ok(name)
 }
 fn declared_type_name(&mut self)->Result<String,Diagnostic>{
  let name=self.name()?;
  if matches!(name.as_str(),"i64"|"u64"|"bool"|"String"|"string"|
     "Text"|"unit"|"Option"|"Result"|"Array"|"Slice"|"Vec"|"Map"|"Binary"){
   return self.fail(format!("cannot redefine built-in type: {name}"));
  }
  Ok(name)
 }
 fn struct_decl(&mut self,public:bool)->Result<StructDecl,Diagnostic>{
  let name=self.declared_type_name()?;
  self.expect("{")?;
  let mut fields=Vec::new();let mut seen=HashSet::new();
  while !self.at("}")&&!self.eof(){
   if fields.len()>=64{return self.fail("struct exceeds 64 fields");}
   let name=self.name()?;
   if !seen.insert(name.clone()){
    return self.fail(format!("duplicate struct field: {name}"));
   }
   self.expect(":")?;
   fields.push(Parameter{name,ty:self.ty()?});
   if !self.eat(","){break;}
  }
  self.expect("}")?;
  if fields.is_empty(){return self.fail("struct requires at least one field");}
  Ok(StructDecl{name,fields,public})
 }
 fn enum_decl(&mut self,public:bool)->Result<EnumDecl,Diagnostic>{
  let name=self.declared_type_name()?;
  self.expect("{")?;
  let mut variants=Vec::new();let mut seen=HashSet::new();
  while !self.at("}")&&!self.eof(){
   if variants.len()>=64{return self.fail("enum exceeds 64 variants");}
   let name=self.name()?;
   if !seen.insert(name.clone()){
    return self.fail(format!("duplicate enum variant: {name}"));
   }
   let payload=if self.eat("("){
    let ty=if self.at(")"){None}else{Some(self.ty()?)};
    self.expect(")")?;ty
   }else{None};
   variants.push(EnumVariant{name,payload});
   if !self.eat(","){break;}
  }
  self.expect("}")?;
  if variants.is_empty(){return self.fail("enum requires at least one variant");}
  Ok(EnumDecl{name,variants,public})
 }
 fn integer(&mut self)->Result<u32,Diagnostic>{
  if let Kind::Integer(value)=self.current().kind{
   let n=u32::try_from(value).map_err(|_|Diagnostic{
    span:self.current().span.clone(),message:"expected non-negative u32".into()})?;
   self.advance();Ok(n)
  }else{self.fail("expected integer")}
 }
 /// Bounded recursion keeps malformed deeply nested type expressions
 /// from exhausting the compiler's call stack during parsing.
 fn ty(&mut self)->Result<Type,Diagnostic>{
  self.ty_bounded(0)
 }
 fn array_length(&mut self)->Result<Type,Diagnostic>{
  match self.current().kind{
   Kind::Integer(length) if (0..=32).contains(&length)=>{
    self.advance();Ok(Type{name:length.to_string(),arguments:Vec::new()})
   }
   _=>self.fail("array length must be an integer from 0 to 32"),
  }
 }
 fn ty_bounded(&mut self,depth:usize)->Result<Type,Diagnostic>{
  const MAX_TYPE_DEPTH:usize=32;
  const MAX_TYPE_ARGUMENTS:usize=32;
  if depth>=MAX_TYPE_DEPTH{
   return self.fail("type nesting exceeds maximum depth of 32");
  }
  if self.eat("["){
   let element=self.ty_bounded(depth+1)?;
   let result=if self.eat(";"){
    Type{name:"Array".into(),arguments:vec![element,self.array_length()?]}
   }else{Type{name:"Slice".into(),arguments:vec![element]}};
   self.expect("]")?;
   return Ok(result);
  }
  let name=self.qualified_name()?;
  let mut arguments=Vec::new();
  if self.eat("<"){
   if name=="Array"{
    let element=self.ty_bounded(depth+1)?;
    self.expect(",")?;
    let length=self.array_length()?;
    self.type_close()?;
    return Ok(Type{name,arguments:vec![element,length]});
   }
   if self.at(">"){return self.fail("generic type requires at least one argument");}
   loop{
    if arguments.len()>=MAX_TYPE_ARGUMENTS{
     return self.fail("too many generic type arguments (maximum 32)");
    }
    arguments.push(self.ty_bounded(depth+1)?);
    if !self.eat(","){break;}
   }
   self.type_close()?;
  }
  Ok(Type{name,arguments})
 }
 fn params(&mut self)->Result<Vec<Parameter>,Diagnostic>{
  self.expect("(")?;let mut out=Vec::new();
  let mut seen=std::collections::HashSet::new();
  while !self.at(")"){
   let name=self.name()?;
   if !seen.insert(name.clone()){
    return self.fail(format!("duplicate parameter name: {name}"));
   }
   if out.len()>=256{
    return self.fail("too many parameters (maximum 256)");
   }
   self.expect(":")?;let ty=self.ty()?;
   out.push(Parameter{name,ty});
   if !self.eat(","){break;}
  }
  self.expect(")")?;Ok(out)
 }
 fn block(&mut self)->Result<Vec<Statement>,Diagnostic>{
  self.expect("{")?;
  let mut statements=Vec::new();
  while !self.at("}")&&!self.eof(){statements.push(self.statement()?);}
  self.expect("}")?;Ok(statements)
 }
 fn function(&mut self,public:bool,async_flag:bool,on:bool)->Result<Function,Diagnostic>{
  let message_id=if on&&self.eat("@"){
   self.expect("id")?;self.expect("(")?;
   let value=self.integer()?;self.expect(")")?;Some(value)
  }else{None};
  let name=self.name()?;
  let mut type_params=Vec::new();
  let mut type_bounds=Vec::new();
  if self.eat("<"){
   if on{return self.fail("generic Actor handlers are not yet supported");}
   if self.at(">") {return self.fail("generic declaration requires type parameters");}
   loop{
    let parameter=self.name()?;
    if type_params.iter().any(|p|p==&parameter){
     return self.fail("duplicate generic type parameter");
    }
    type_params.push(parameter);
    let bound=if self.eat(":"){Some(self.name()?)}else{None};
    type_bounds.push(bound);
    if type_params.len()>8{return self.fail("too many generic parameters (maximum 8)");}
    if !self.eat(","){break;}
   }
   self.expect(">")?;
  }
  let params=if self.at("("){self.params()?}else if on{Vec::new()}
   else{return self.fail("expected function parameters");};
  let output=if self.eat("->"){Some(self.ty()?)}else{None};
  let previous=std::mem::replace(&mut self.type_scope,type_params.iter().cloned().zip(type_bounds.iter().cloned()).collect());
  let body=self.block();self.type_scope=previous;let body=body?;
  Ok(Function{name,type_params,type_bounds,is_async:async_flag,public,message_id,params,output,body})
 }
/// Fills in missing ids in declaration order and rejects duplicates.
/// An explicit id always wins, so a frozen wire id survives reordering
/// while new members can simply omit the annotation.
fn assign_ids<T>(
 items:&mut [T],
 get:impl Fn(&T)->Option<u32>,
 set:impl Fn(&mut T,u32),
){
 // Only fills gaps. A duplicate explicit id stays a later-stage
 // diagnostic so there is a single error channel for that case.
 let mut used:std::collections::HashSet<u32>=
  items.iter().filter_map(&get).collect();
 let mut next=1u32;
 for item in items.iter_mut(){
  if get(item).is_none(){
   while used.contains(&next){next+=1;}
   set(item,next);
   used.insert(next);
   next+=1;
  }
 }
}
 fn actor(&mut self)->Result<Actor,Diagnostic>{
  let name=self.name()?;
  let params=if self.at("("){self.params()?}else{Vec::new()};
  self.expect("{")?;
  let mut state=Vec::new();let mut handlers=Vec::new();let mut upgrades=Vec::new();
  while !self.at("}")&&!self.eof(){
   if self.eat("state"){
    self.expect("{")?;
    while !self.at("}")&&!self.eof(){
     let id=if self.eat("@"){
      self.expect("id")?;self.expect("(")?;
      let id=self.integer()?;self.expect(")")?;Some(id)
     }else{None};
     let name=self.name()?;self.expect(":")?;let ty=self.ty()?;
     self.expect("=")?;let initial=self.expression(0)?;
     state.push(StateField{id,name,ty,initial});
     if !self.eat(","){self.eat(";");}
    }
    self.expect("}")?;
   }else if self.eat("async"){
    // Tolerate the retired `on` keyword so pre-v2 sources still parse.
    let _=self.eat("on");
    handlers.push(self.function(false,true,true)?);
   }else if self.eat("upgrade"){
    self.expect("from")?;let from=self.integer()?;
    // `upgrade from 1 { ... }` is the canonical form: the target
    // version is derived from the actor's @state_version, and the old
    // state binds implicitly as `old`. The legacy `to N (old: Type)`
    // spelling still parses but its parameter type was always dropped.
    let to=if self.eat("to"){self.integer()?}else{0};
    let old_parameter=if self.eat("("){
     let name=self.name()?;self.expect(":")?;
     let _old_ty=self.ty()?;self.expect(")")?;
     name
    }else{"old".to_string()};
    if self.eat("->"){let _return_type=self.ty()?;}
    let body=self.block()?;
    upgrades.push(UpgradeDecl{from,to,old_parameter,body});
   }else{
    // Anything that is not state/async/upgrade is a message handler.
    // `on` used to be mandatory here but carried no disambiguation;
    // it is still accepted so pre-v2 sources keep parsing.
    let _=self.eat("on");
    handlers.push(self.function(false,false,true)?);
   }
  }
  self.expect("}")?;
  Self::assign_ids(&mut state,|f|f.id,|f,id|f.id=Some(id));
  Self::assign_ids(&mut handlers,|h|h.message_id,|h,id|h.message_id=Some(id));
  Ok(Actor{name,state_version:None,params,state,handlers,upgrades})
 }
 fn match_pattern(&mut self)->Result<Pattern,Diagnostic>{
  if self.eat("_"){return Ok(Pattern::Wildcard);}
  if self.eat("true"){return Ok(Pattern::Bool(true));}
  if self.eat("false"){return Ok(Pattern::Bool(false));}
  if matches!(self.current().kind,Kind::Ident(_))&&
     matches!(self.tokens.get(self.pos+1).map(|t|&t.kind),Some(Kind::Symbol("::"))){
   let name=self.qualified_name()?;
   let binding=if self.eat("("){
    let binding=if self.at(")"){None}else{Some(self.name()?)};
    self.expect(")")?;binding
   }else{None};
   return Ok(Pattern::Variant{name,binding});
  }
  if matches!(self.current().kind,Kind::Ident(ref name) if
    matches!(name.as_str(),"Some"|"None"|"Ok"|"Err")){
   let name=self.name()?;
   // A nullary variant is a valid standalone pattern. Keep None()
   // for compatibility with the existing constructor spelling.
   if name=="None"&&!self.at("("){
    return Ok(Pattern::Variant{name,binding:None});
   }
   self.expect("(")?;
   let binding=if self.at(")"){None}else{Some(self.name()?)};
   self.expect(")")?;
   if (name=="None")!=binding.is_none(){
    return self.fail("Some/Ok/Err require one binding; None requires none");
   }
   return Ok(Pattern::Variant{name,binding});
  }
  let negative=self.eat("-");
  match self.current().kind{
   Kind::Integer(value)=>{
    self.advance();
    let literal=if negative{value.checked_neg().ok_or_else(||
     Diagnostic{span:self.current().span.clone(),message:"pattern integer overflow".into()}
    )?}else{value};
    Ok(Pattern::Integer(literal))
   }
   Kind::UnsignedInteger(value)=>{
    self.advance();
    if negative{
     if value==i64::MAX as u64+1{
      Ok(Pattern::Integer(i64::MIN))
     }else{self.fail("negative pattern overflows i64")}
    }else{Ok(Pattern::UnsignedInteger(value))}
   }
   _=>self.fail("expected literal bool/integer or _ pattern"),
  }
 }
 fn match_statement(&mut self)->Result<Statement,Diagnostic>{
  let scrutinee=self.expression(0)?;
  self.expect("{")?;
  let mut arms=Vec::new();
  while !self.at("}")&&!self.eof(){
   let pattern=self.match_pattern()?;
   self.expect("=>")?;
   let body=self.block()?;
   arms.push(MatchArm{pattern,body});
   if !self.eat(",")&&!self.at("}"){return self.fail("expected comma after match arm");}
  }
  self.expect("}")?;
  if arms.is_empty(){return self.fail("match requires at least one arm");}
  self.eat(";");
  Ok(Statement::Match{scrutinee,arms})
 }
 fn statement(&mut self)->Result<Statement,Diagnostic>{
  if self.eat("match"){return self.match_statement();}
  if self.eat("let"){
   let name=self.name()?;
   let ty=if self.eat(":"){Some(self.ty()?)}else{None};
   self.expect("=")?;let value=self.expression(0)?;
   self.expect(";")?;return Ok(Statement::Let{name,ty,value});
  }
  if self.eat("return"){
   if self.eat(";"){return Ok(Statement::Return(None));}
   let value=self.expression(0)?;self.expect(";")?;
   return Ok(Statement::Return(Some(value)));
  }
  if self.eat("if"){
   let condition=self.expression(0)?;
   let then_body=self.block()?;
   let else_body=if self.eat("else"){
    if self.at("if"){vec![self.statement()?]}else{self.block()?}
   }else{Vec::new()};
   return Ok(Statement::If{condition,then_body,else_body});
  }
  if self.eat("while"){
   let condition=self.expression(0)?;let body=self.block()?;
   return Ok(Statement::While{condition,body});
  }
  if self.eat("for"){
   let name=self.name()?;self.expect("in")?;
   let iterable=self.expression(0)?;let body=self.block()?;
   return Ok(Statement::For{name,iterable,body});
  }
  if self.eat("break"){self.expect(";")?;return Ok(Statement::Break);}
  if self.eat("continue"){self.expect(";")?;return Ok(Statement::Continue);}
  if self.at("{"){return Ok(Statement::Block(self.block()?));}
  let expression=self.expression(0)?;
  if !self.eat(";")&&!self.at("}"){return self.fail("expected semicolon");}
  Ok(Statement::Expr(expression))
 }
 fn qualifiers(&mut self,close:&str)->Result<Vec<Qualifier>,Diagnostic>{
  let mut qualifiers=Vec::new();
  while !self.at(close)&&!self.eof(){
   if qualifiers.len()>=64{return self.fail("comprehension exceeds 64 qualifiers");}
   let next=self.tokens.get(self.pos+1).map(|token|token.kind.clone());
   let qualifier=if self.eat("<<"){
    let name=self.name()?;self.expect(">>")?;self.expect("<=")?;
    Qualifier::BinaryGenerate{name,iterable:self.expression(0)?}
   }else if matches!(next,Some(Kind::Symbol("<-"))){
    let name=self.name()?;self.expect("<-")?;
    Qualifier::Generate{name,iterable:self.expression(0)?}
   }else if matches!(next,Some(Kind::Symbol(":="))){
    let key=self.name()?;self.expect(":=")?;let value=self.name()?;self.expect("<-")?;
    Qualifier::MapGenerate{key,value,iterable:self.expression(0)?}
   }else{Qualifier::Filter(self.expression(0)?)};
   qualifiers.push(qualifier);
   if !self.eat(","){break;}
  }
  self.expect(close)?;Ok(qualifiers)
 }
 fn list_expression(&mut self)->Result<Expr,Diagnostic>{
  if self.eat("]"){return Ok(Expr::Array(Vec::new()));}
  let first=self.expression(3)?;
  if self.eat("||"){
   return Ok(Expr::Comprehension{output:ComprehensionOutput::List(Box::new(first)),qualifiers:self.qualifiers("]")?});
  }
  let mut values=vec![first];
  while self.eat(",")&&!self.at("]"){
   if values.len()>=32{return self.fail("array literal exceeds 32 elements");}
   values.push(self.expression(0)?);
  }
  self.expect("]")?;Ok(Expr::Array(values))
 }
 fn map_expression(&mut self)->Result<Expr,Diagnostic>{
  self.expect("{")?;
  if self.eat("}"){return Ok(Expr::MapLiteral(Vec::new()));}
  let key=self.expression(3)?;self.expect("=>")?;let value=self.expression(3)?;
  if self.eat("||"){
   return Ok(Expr::Comprehension{output:ComprehensionOutput::Map{key:Box::new(key),value:Box::new(value)},qualifiers:self.qualifiers("}")?});
  }
  let mut values=vec![(key,value)];
  while self.eat(",")&&!self.at("}"){
   let key=self.expression(3)?;self.expect("=>")?;let value=self.expression(3)?;values.push((key,value));
  }
  self.expect("}")?;Ok(Expr::MapLiteral(values))
 }
 fn binary_expression(&mut self)->Result<Expr,Diagnostic>{
  let mut values=Vec::new();
  loop{
   if self.eat(">>"){return Ok(Expr::BinaryLiteral(values));}
   if self.eat("||"){
    return Ok(Expr::Comprehension{output:ComprehensionOutput::Binary(values),qualifiers:self.qualifiers(">>")?});
   }
   values.push(self.expression(3)?);
   if self.eat(","){continue;}
   if !self.at("||")&&!self.at(">>"){return self.fail("expected comma, || or >> in binary");}
  }
 }
 fn expression(&mut self,min_power:u8)->Result<Expr,Diagnostic>{
  let mut lhs=if self.eat("fn"){self.anonymous()?
  }else if self.eat("await"){
   Expr::Unary{operator:"await".into(),operand:Box::new(self.expression(25)?)}
  }else if self.eat("&"){
   Expr::Unary{operator:"&".into(),operand:Box::new(self.expression(25)?)}
  }else if self.eat("-"){
   // Only i64::MIN has a decimal magnitude beyond i64::MAX that
   // is representable after applying a leading minus.
   if matches!(self.current().kind,Kind::UnsignedInteger(n)
      if n==i64::MAX as u64+1){
    self.advance();
    Expr::Integer(i64::MIN)
   }else{
    Expr::Unary{operator:"-".into(),operand:Box::new(self.expression(25)?)}
   }
  }else if self.eat("!"){
   Expr::Unary{operator:"!".into(),operand:Box::new(self.expression(25)?)}
  }else if self.eat("["){self.list_expression()?
  }else if self.eat("#"){self.map_expression()?
  }else if self.eat("<<"){self.binary_expression()?
  }else if self.eat("("){
   let value=self.expression(0)?;self.expect(")")?;Expr::Group(Box::new(value))
  }else{
   let token=self.current().clone();self.advance();
   match token.kind{
    Kind::Integer(value)=>Expr::Integer(value),
    Kind::UnsignedInteger(value)=>Expr::UnsignedInteger(value),
    Kind::String(value)=>Expr::String(value),
    Kind::Ident(name) if name=="true"=>Expr::Boolean(true),
    Kind::Ident(name) if name=="false"=>Expr::Boolean(false),
    Kind::Ident(name) if matches!(name.as_str(),"break"|"continue"|"for"|"in")=>
     return Err(Diagnostic{span:token.span,message:"reserved loop control keyword is not an identifier".into()}),
    Kind::Ident(mut name)=>{
     while self.eat("::"){name.push_str("::");name.push_str(&self.name()?);}
     // A nonempty explicit field list identifies a record literal. A
     // plain name before an if/while/for/match block remains a variable.
     if self.at("{")&&
        matches!(self.tokens.get(self.pos+1).map(|t|&t.kind),Some(Kind::Ident(_)))&&
        matches!(self.tokens.get(self.pos+2).map(|t|&t.kind),Some(Kind::Symbol(":"))){
      self.advance();
      let mut fields=Vec::new();let mut seen=HashSet::new();
      while !self.at("}")&&!self.eof(){
       if fields.len()>=64{return self.fail("record literal exceeds 64 fields");}
       let field=self.name()?;
       if !seen.insert(field.clone()){
        return self.fail(format!("duplicate record literal field: {field}"));
       }
       self.expect(":")?;
       fields.push((field,self.expression(0)?));
       if !self.eat(","){break;}
      }
      self.expect("}")?;
      Expr::Record{name,fields}
     }else{Expr::Variable(name)}
    },
    _=>return Err(Diagnostic{span:token.span,message:"expected expression".into()}),
   }
  };
  loop{
   // Postfix propagation binds tighter than arithmetic and assignment.
   // It is represented as an explicit AST operator so that HIR can
   // validate its enclosing Option/Result return ABI before any
   // backend attempts a lowering.
   if self.at("?")&&30>=min_power{
    self.advance();
    lhs=Expr::Unary{operator:"try".into(),operand:Box::new(lhs)};
    continue;
   }
   if self.at("(")&&30>=min_power{
    self.advance();let mut arguments=Vec::new();
    while !self.at(")"){
     arguments.push(self.expression(0)?);
     if !self.eat(","){break;}
    }
    self.expect(")")?;
    lhs=Expr::Call{callee:Box::new(lhs),arguments};continue;
   }
   if self.at(".")&&30>=min_power{
    self.advance();let name=self.name()?;
    lhs=Expr::Field{base:Box::new(lhs),name};continue;
   }
   if self.at("[")&&30>=min_power{
    self.advance();
    let start=if self.at(".."){None}else{Some(Box::new(self.expression(0)?))};
    if self.eat(".."){
     let end=if self.at("]"){None}else{Some(Box::new(self.expression(0)?))};
     self.expect("]")?;
     lhs=Expr::Slice{base:Box::new(lhs),start,end};
    }else{
     self.expect("]")?;
     lhs=Expr::Index{base:Box::new(lhs),index:start.expect("index expression parsed")};
    }
    continue;
   }
   let (l,r,op)=match &self.current().kind{
    Kind::Symbol(op)=>match *op{
     "="|"+="|"-="|"*="|"/="=>(1,1,*op),
     "||"=>(2,3,*op),"&&"=>(4,5,*op),
     "=="|"!="=>(6,7,*op),
     "<"|"<="|">"|">="=>(8,9,*op),
     "+"|"-"=>(10,11,*op),
     "*"|"/"|"%"=>(12,13,*op),
     _=>break,
    },
    _=>break,
   };
   if l<min_power{break;}
   self.advance();
   let rhs=self.expression(r)?;
   lhs=Expr::Binary{operator:op.into(),left:Box::new(lhs),right:Box::new(rhs)};
  }
  Ok(lhs)
 }
 /// Top-level attributes are semantic metadata, NEVER discard them
 /// without checking. Version identity must survive into the HIR.
 fn attributes(&mut self)->Result<Option<u32>,Diagnostic>{
  let mut state_version=None;
  while self.eat("@"){
   let name=self.name()?;
   match name.as_str(){
    "state_version"=>{
     self.expect("(")?;
     let value=self.integer()?;
     if value==0{return self.fail("state_version must be positive");}
     self.expect(")")?;
     if state_version.replace(value).is_some(){
      return self.fail("duplicate @state_version");
     }
    }
    _=>return self.fail(format!("unknown item attribute @{name}")),
   }
  }
  Ok(state_version)
 }
 fn program(&mut self)->Result<Program,Vec<Diagnostic>>{
  let module=if self.eat("module"){
   let mut name=match self.name(){Ok(name)=>name,Err(e)=>return Err(vec![e])};
   while self.eat("."){
    let segment=match self.name(){Ok(n)=>n,Err(e)=>return Err(vec![e])};
    name.push('.');name.push_str(&segment);
   }
   if let Err(e)=self.expect(";"){return Err(vec![e]);}
   Some(name)
  }else{None};
  let mut imports=Vec::new();
  while self.eat("import"){
   let path=(||->Result<String,Diagnostic>{
    let mut path=self.name()?;
    while self.eat("."){
     path.push('.');path.push_str(&self.name()?);
    }
    self.expect(";")?;
    Ok(path)
   })();
   let path=match path{Ok(name)=>name,Err(e)=>return Err(vec![e])};
   if imports.contains(&path){
    return Err(vec![Diagnostic{
     span:self.current().span.clone(),message:"duplicate module import".into()
    }]);
   }
   imports.push(path);
   if imports.len()>128{
    return Err(vec![Diagnostic{
     span:self.current().span.clone(),message:"too many module imports".into()
    }]);
   }
  }
  let mut items=Vec::new();let mut types=Vec::new();
  // Name uniqueness is per module, across functions, Actors and type
  // declarations. Keep an indexed set instead of rescanning every previous
  // declaration (quadratic on large generated source files).
  let mut item_names=HashSet::new();
  while !self.eof(){
   let start=self.pos;
   let result=(||{
    let state_version=self.attributes()?;
    // `pub` was removed from the surface language. It is still consumed
    // and ignored so pre-v2 sources keep parsing: single-file
    // compilation never consulted it, and multi-file projects derive
    // visibility from the module graph rather than this flag.
    let _=self.eat("pub");
    let async_flag=self.eat("async");
    // `fn` is optional: a bare identifier followed by a parameter list
    // is a function declaration. The keyword is still accepted for
    // readability; Actor, struct and enum declarations retain keywords.
    if self.eat("fn"){
     if state_version.is_some(){
      return self.fail("@state_version applies to actor only");
     }
     Ok(Declaration::Item(Item::Function(self.function(true,async_flag,false)?)))
    }else if self.eat("struct"){
     if async_flag{return self.fail("struct cannot be async");}
     if state_version.is_some(){return self.fail("@state_version applies to actor only");}
     Ok(Declaration::Type(TypeDecl::Struct(self.struct_decl(true)?)))
    }else if self.eat("enum"){
     if async_flag{return self.fail("enum cannot be async");}
     if state_version.is_some(){return self.fail("@state_version applies to actor only");}
     Ok(Declaration::Type(TypeDecl::Enum(self.enum_decl(true)?)))
    }else if self.eat("actor"){
     if async_flag{return self.fail("actor cannot be async");}
     let mut actor=self.actor()?;
     actor.state_version=state_version;
     // A derived upgrade target must match the version this file
     // declares; without one, assume a single-step advance.
     for upgrade in &mut actor.upgrades{
      if upgrade.to==0{
       upgrade.to=state_version.unwrap_or(upgrade.from+1);
      }
     }
     Ok(Declaration::Item(Item::Actor(actor)))
    }else if matches!(self.current().kind,Kind::Ident(_)){
     if state_version.is_some(){
      return self.fail("@state_version applies to actor only");
     }
     Ok(Declaration::Item(Item::Function(self.function(true,async_flag,false)?)))
    }else{self.fail("expected function, actor, struct or enum")}
   })();
   match result{
    Ok(declaration)=>{
     // One source module must not publish two declarations under the
     // same name. Later lowering and project linking use name-keyed
     // symbol tables, so silently keeping both would be ambiguous.
     let name=match &declaration{
      Declaration::Item(Item::Function(function))=>&function.name,
      Declaration::Item(Item::Actor(actor))=>&actor.name,
      Declaration::Type(TypeDecl::Struct(declaration))=>&declaration.name,
      Declaration::Type(TypeDecl::Enum(declaration))=>&declaration.name,
     };
     if !item_names.insert(name.clone()){
      self.diagnostics.push(Diagnostic{
       span:self.tokens[start].span.clone(),
       message:format!("duplicate top-level declaration: {name}"),
      });
     }else{
      match declaration{
       Declaration::Item(item)=>items.push(item),
       Declaration::Type(declaration)=>types.push(declaration),
      }
     }
    },
    Err(err)=>{
     self.diagnostics.push(err);
     while !self.eof()&&!self.at("fn")&&!self.at("actor")&&
        !self.at("struct")&&!self.at("enum"){self.advance();}
     if self.pos==start&&!self.eof(){self.advance();}
    }
   }
  }
  for function in std::mem::take(&mut self.lifted){
   if item_names.insert(function.name.clone()){items.push(Item::Function(function));}
   else if !items.iter().any(|i|matches!(i,Item::Function(existing)if *existing==function)){
    self.diagnostics.push(Diagnostic{span:0..0,message:"anonymous function identity collision".into()});
   }
  }
  if self.diagnostics.is_empty(){Ok(Program{module,imports,types,items})}
  else{Err(std::mem::take(&mut self.diagnostics))}
 }
}
pub fn parse(source:&str)->Result<Program,Vec<Diagnostic>>{
 let tokens=tokenize(source).map_err(|errors|errors.into_iter()
    .map(|e|Diagnostic{span:e.span,message:e.message}).collect::<Vec<_>>())?;
 if let Some(token)=tokens.iter().find(|t|matches!(&t.kind,Kind::Ident(n)if is_anonymous_name(n))){return Err(vec![Diagnostic{span:token.span.clone(),message:"anonymous compiler identifiers are reserved".into()}]);}
 Parser{tokens,pos:0,diagnostics:Vec::new(),lifted:vec![],type_scope:vec![]}.program()
}
#[cfg(test)]
mod tests{
 use super::*;
 #[test]
 fn array_and_slice_type_syntax_has_one_canonical_ast(){
  let canonical=parse("fn value(input:[u64;32],view:[bool])->[u64;0]{[]}").unwrap();
  for source in [
   "fn value(input:Array<u64,32>,view:Slice<bool>)->Array<u64,0>{[]}",
   "fn value(input:[u64;0x20],view:[bool])->[u64;0b0]{[]}",
   "fn value(input:Array<u64,0b100000>,view:Slice<bool>)->Array<u64,0o0>{[]}",
  ]{assert_eq!(parse(source).unwrap(),canonical,"type spelling: {source}");}
  let Item::Function(function)=&canonical.items[0] else{panic!("function")};
  assert_eq!(function.params[0].ty,Type{name:"Array".into(),arguments:vec![
   Type{name:"u64".into(),arguments:vec![]},
   Type{name:"32".into(),arguments:vec![]},
  ]});
  assert_eq!(function.params[1].ty,Type{name:"Slice".into(),arguments:vec![
   Type{name:"bool".into(),arguments:vec![]},
  ]});
  assert_eq!(function.body,vec![Statement::Expr(Expr::Array(vec![]))]);
  // The existing >= split applies when an Array type ends immediately
  // before an assignment, without turning expression >= into two tokens.
  assert_eq!(parse("fn main(){let a:Array<u64,0>=[];}").unwrap(),
   parse("fn main(){let a:Array<u64,0> = [];}").unwrap());
 }
 #[test]
 fn array_literals_keep_nested_values_and_expression_precedence(){
  let ast=parse("fn values(){let items=[[1+2,3],[4,5,],];let empty:[i64;0]=[];}").unwrap();
  let Item::Function(function)=&ast.items[0] else{panic!("function")};
  let Statement::Let{value:Expr::Array(rows),..}=&function.body[0] else{panic!("nested array")};
  assert_eq!(rows.len(),2);
  let Expr::Array(first)=&rows[0] else{panic!("row array")};
  assert!(matches!(&first[0],Expr::Binary{operator,left,right}
   if operator=="+"&&left.as_ref()==&Expr::Integer(1)&&right.as_ref()==&Expr::Integer(2)));
  assert_eq!(first[1],Expr::Integer(3));
  assert!(matches!(&function.body[1],Statement::Let{value:Expr::Array(values),..} if values.is_empty()));
 }
 #[test]
 fn indexing_and_all_half_open_slice_forms_preserve_optional_bounds(){
  let ast=parse(r#"
   fn values(){
    let full=a[..];let tail=a[start..];let head=a[..end];
    let part=a[start..end];let item=a[index+1];let text="中文"[..];
   }
  "#).unwrap();
  let Item::Function(function)=&ast.items[0] else{panic!("function")};
  for (index,has_start,has_end) in [(0,false,false),(1,true,false),(2,false,true),(3,true,true)]{
   let Statement::Let{value:Expr::Slice{base,start,end},..}=&function.body[index] else{panic!("slice")};
   assert_eq!(base.as_ref(),&Expr::Variable("a".into()));
   assert_eq!(start.as_ref().map(|e|e.as_ref()),has_start.then(||Expr::Variable("start".into())).as_ref());
   assert_eq!(end.as_ref().map(|e|e.as_ref()),has_end.then(||Expr::Variable("end".into())).as_ref());
  }
  assert!(matches!(&function.body[4],Statement::Let{value:Expr::Index{index,..},..}
   if matches!(index.as_ref(),Expr::Binary{operator,..} if operator=="+")));
  assert!(matches!(&function.body[5],Statement::Let{value:Expr::Slice{base,start:None,end:None},..}
   if matches!(base.as_ref(),Expr::String(text) if text=="中文")));
 }
 #[test]
 fn indexing_and_slicing_chain_with_existing_postfix_operators(){
  let ast=parse("fn value()->i64{make()[1..limit][0].value}").unwrap();
  let Item::Function(function)=&ast.items[0] else{panic!("function")};
  let Statement::Expr(Expr::Field{base,name})=&function.body[0] else{panic!("field")};
  assert_eq!(name,"value");
  let Expr::Index{base,index}=base.as_ref() else{panic!("index")};
  assert_eq!(index.as_ref(),&Expr::Integer(0));
  let Expr::Slice{base,start:Some(start),end:Some(end)}=base.as_ref() else{panic!("slice")};
  assert_eq!(start.as_ref(),&Expr::Integer(1));
  assert_eq!(end.as_ref(),&Expr::Variable("limit".into()));
  assert!(matches!(base.as_ref(),Expr::Call{..}));
 }
 #[test]
 fn array_lengths_and_literals_are_bounded_at_32(){
  for count in [0usize,32,33]{
   let values=(0..count).map(|i|i.to_string()).collect::<Vec<_>>().join(",");
   assert_eq!(parse(&format!("fn main(){{let values=[{values}];}}")).is_ok(),count<=32);
   for ty in [format!("[u64;{count}]"),format!("Array<u64,{count}>")]{
    assert_eq!(parse(&format!("fn main(input:{ty}){{}}")).is_ok(),count<=32);
   }
  }
  for source in [
   "fn main(input:[i64;-1]){}","fn main(input:[i64;18446744073709551615]){}",
   "fn main(input:[i64;N]){}","fn main(input:[i64;1+1]){}",
   "fn main(input:Array<i64,-1>){}","fn main(input:Array<i64,2,3>){}",
  ]{assert!(parse(source).is_err(),"invalid fixed length accepted: {source}");}
 }
 #[test]
 fn array_syntax_rejects_repeat_inclusive_ranges_and_empty_indices(){
  for source in [
   "fn main(){let values=[1;3];}","fn main(){let value=a[];}",
   "fn main(){let value=a[1,2];}","fn main(){let value=a[..=2];}",
   "fn main(){let value=a[1..=2];}","fn main(){let value=a[1..2..3];}",
   "fn main(){let values=[1,,2];}","fn main(input:[i64;]){}",
  ]{assert!(parse(source).is_err(),"unsupported array syntax accepted: {source}");}
 }
 #[test]
 fn struct_enum_declarations_and_qualified_variants_preserve_ast(){
  let ast=parse(r#"
   module shapes;
   struct Point{x:i64,y:u64,}
   pub enum Choice{Empty,Value(Point),}
   fn build()->Choice{
    let point:Point=Point{x:1,y:2};
    return Choice::Value(point);
   }
   fn empty()->Choice{Choice::Empty}
   fn read(choice:Choice)->i64{
    match choice{
     Choice::Empty=>{return 0;},
     Choice::Value(point)=>{return point.x;}
    }
   }
  "#).unwrap();
  assert_eq!(ast.module.as_deref(),Some("shapes"));
  assert_eq!(ast.types.len(),2);
  let TypeDecl::Struct(point)=&ast.types[0] else{panic!("Point struct")};
  assert_eq!(point.name,"Point");assert!(point.public);
  assert_eq!(point.fields,vec![
   Parameter{name:"x".into(),ty:Type{name:"i64".into(),arguments:vec![]}},
   Parameter{name:"y".into(),ty:Type{name:"u64".into(),arguments:vec![]}},
  ]);
  let TypeDecl::Enum(choice)=&ast.types[1] else{panic!("Choice enum")};
  assert_eq!(choice.name,"Choice");assert!(choice.public);
  assert_eq!(choice.variants,vec![
   EnumVariant{name:"Empty".into(),payload:None},
   EnumVariant{name:"Value".into(),payload:Some(Type{name:"Point".into(),arguments:vec![]})},
  ]);
  let Item::Function(build)=&ast.items[0] else{panic!("build function")};
  assert!(matches!(&build.body[0],Statement::Let{value:Expr::Record{name,fields},..}
   if name=="Point"&&fields==&vec![("x".into(),Expr::Integer(1)),("y".into(),Expr::Integer(2))]));
  assert!(matches!(&build.body[1],Statement::Return(Some(Expr::Call{callee,arguments}))
   if matches!(callee.as_ref(),Expr::Variable(name) if name=="Choice::Value")&&
    arguments==&vec![Expr::Variable("point".into())]));
  let Item::Function(empty)=&ast.items[1] else{panic!("empty function")};
  assert_eq!(empty.body,vec![Statement::Expr(Expr::Variable("Choice::Empty".into()))]);
  let Item::Function(read)=&ast.items[2] else{panic!("read function")};
  let Statement::Match{arms,..}=&read.body[0] else{panic!("match statement")};
  assert_eq!(arms[0].pattern,Pattern::Variant{name:"Choice::Empty".into(),binding:None});
  assert_eq!(arms[1].pattern,Pattern::Variant{name:"Choice::Value".into(),binding:Some("point".into())});
 }
 #[test]
 fn record_literals_keep_nested_values_and_postfix_field_access(){
  let ast=parse(r#"
   struct Point{x:i64}
   struct Container{point:Point}
   make()->Container{Container{point:Point{x:7}}}
   get()->i64{Point{x:9}.x}
  "#).unwrap();
  let Item::Function(make)=&ast.items[0] else{panic!("make function")};
  assert!(matches!(&make.body[0],Statement::Expr(Expr::Record{name,fields})
   if name=="Container"&&matches!(&fields[0].1,Expr::Record{name,..} if name=="Point")));
  let Item::Function(get)=&ast.items[1] else{panic!("get function")};
  assert!(matches!(&get.body[0],Statement::Expr(Expr::Field{base,name})
   if name=="x"&&matches!(base.as_ref(),Expr::Record{name,..} if name=="Point")));
 }
 #[test]
 fn record_lookahead_does_not_consume_control_flow_blocks(){
  let ast=parse(r#"
   fn run(flag:bool,value:Choice){
    if flag{}
    while flag{break;}
    match value{Choice::Empty=>{},Choice::Value(point)=>{}}
   }
   actor Worker{state{count:i64=0} Run(){if true{} return;}}
  "#).unwrap();
  let Item::Function(run)=&ast.items[0] else{panic!("run function")};
  assert!(matches!(&run.body[0],Statement::If{condition:Expr::Variable(name),..} if name=="flag"));
  assert!(matches!(&run.body[1],Statement::While{condition:Expr::Variable(name),..} if name=="flag"));
  assert!(matches!(&run.body[2],Statement::Match{scrutinee:Expr::Variable(name),..} if name=="value"));
  assert!(matches!(&ast.items[1],Item::Actor(actor) if actor.handlers[0].message_id==Some(1)));
 }
 #[test]
 fn type_declarations_share_the_top_level_symbol_namespace(){
  for source in [
   "struct Point{x:i64} struct Point{y:u64}",
   "enum Choice{Empty} enum Choice{Value(i64)}",
   "struct Value{x:i64} enum Value{Empty}",
   "enum Value{Empty} struct Value{x:i64}",
   "fn Point(){} struct Point{x:i64}",
   "struct Point{x:i64} Point(){}",
   "actor Choice{} enum Choice{Empty}",
   "enum Choice{Empty} actor Choice{}",
  ]{
   let errors=parse(source).unwrap_err();
   assert!(errors.iter().any(|error|error.message.starts_with("duplicate top-level declaration:")),
    "missing declaration collision: {source}: {errors:?}");
  }
 }
 #[test]
 fn declarations_and_literals_reject_duplicate_or_implicit_members(){
  for source in [
   "struct Point{x:i64,x:u64}",
   "enum Choice{Empty,Empty}",
   "fn main(){let p=Point{x:1,x:2};}",
   "struct Point{}",
   "enum Choice{}",
   "struct Point{x:i64=1}",
   "enum Choice{Value(i64,bool)}",
   "fn main(){let x:i64=1;let p=Point{x};}",
   "fn main(){let p=Point{};}",
   "fn main(){match value{Choice::Value(left,right)=>{}}}",
   "async struct Point{x:i64}",
   "async enum Choice{Empty}",
   "@state_version(1) struct Point{x:i64}",
   "@state_version(1) enum Choice{Empty}",
  ]{assert!(parse(source).is_err(),"invalid type syntax accepted: {source}");}
 }
 #[test]
 fn builtin_type_names_cannot_be_redeclared(){
  for name in ["i64","u64","bool","String","string","Text","unit","Option","Result","Array","Slice"]{
   for source in [format!("struct {name}{{x:i64}}"),format!("enum {name}{{Empty}}")]{
    let errors=parse(&source).unwrap_err();
    assert!(errors.iter().any(|error|error.message.contains("cannot redefine built-in type")),
     "missing builtin collision: {source}: {errors:?}");
   }
  }
 }
 #[test]
 fn aggregate_member_counts_are_bounded_at_64(){
  for count in [64usize,65]{
   let fields=(0..count).map(|i|format!("f{i}:i64")).collect::<Vec<_>>().join(",");
   let variants=(0..count).map(|i|format!("V{i}(i64)")).collect::<Vec<_>>().join(",");
   let values=(0..count).map(|i|format!("f{i}:{i}")).collect::<Vec<_>>().join(",");
   for source in [format!("struct Point{{{fields}}}"),format!("enum Choice{{{variants}}}"),
     format!("fn main(){{let point=Point{{{values}}};}}")]{
    assert_eq!(parse(&source).is_ok(),count==64,"aggregate member limit: {source}");
   }
  }
 }
 #[test]
 fn generic_type_closers_do_not_require_space_before_assignment(){
  for ty in ["Option<i64>","Option<Result<u64,bool>>"]{
   let compact=parse(&format!("fn main(){{let value:{ty}=None();}}")).unwrap();
   let spaced=parse(&format!("fn main(){{let value:{ty} = None();}}")).unwrap();
   assert_eq!(compact,spaced);
  }
  let compact=parse("actor A{state{x:Option<i64>=None()}}").unwrap();
  let spaced=parse("actor A{state{x:Option<i64> = None()}}").unwrap();
  assert_eq!(compact,spaced);
 }
 #[test]
 fn type_closer_splitting_preserves_comparison_operators(){
  let ast=parse("fn main(n:i64)->bool{let x:Option<i64>=None();return n>=2;}").unwrap();
  let Item::Function(f)=&ast.items[0] else{panic!("function");};
  assert!(matches!(&f.body[1],Statement::Return(Some(Expr::Binary{operator,..})) if operator==">="));
 }
 #[test]
 fn type_closer_splitting_preserves_error_byte_spans(){
  let source="fn main(){let 值:Option<i64>=;}";
  let errors=parse(source).unwrap_err();
  let start=source.find(';').unwrap();
  assert_eq!(errors[0].span,start..start+1);
 }
 #[test]
 fn dotted_utf8_module_names_are_parsed_as_full_paths(){
  let parsed=parse("module game.玩家.math; pub fn add(n:i64)->i64 { return n; }").unwrap();
  assert_eq!(parsed.module,Some("game.玩家.math".into()));
  assert!(parse("module game.; fn main() {}").is_err());
 }
 #[test]
 fn function_precedence(){
  let p=parse("module m; fn main() -> i64 { let x = 1 + 2 * 3; return x; }").unwrap();
  assert_eq!(p.module,Some("m".into()));
  let Item::Function(f)=&p.items[0] else{panic!("function expected");};
  assert!(matches!(f.body[0],Statement::Let{..}));
 }
 #[test]
 fn actor_state_version_is_retained_and_unknown_attributes_fail_closed(){
  let ast=parse("@state_version(2) pub actor User { state { count:u64=0 } upgrade from 1 to 2 (old: UserV1) { return old; } }").unwrap();
  let Item::Actor(actor)=&ast.items[0] else{panic!("actor");};
  assert_eq!(actor.state_version,Some(2));
  assert!(parse("@state_version(0) actor A {}").is_err());
  assert!(parse("@state_version(2) @state_version(3) actor A {}").is_err());
  assert!(parse("@unknown(1) actor A {}").is_err());
  assert!(parse("@state_version(2) fn main() {}").is_err());
 }
 #[test]
 fn top_level_symbol_index_handles_large_unique_module(){
  let mut source=String::new();
  for n in 0..512{
   source.push_str(&format!("fn item_{n}() {{}}\n"));
  }
  let parsed=parse(&source).unwrap();
  assert_eq!(parsed.items.len(),512);
  source.push_str("fn item_0() {}");
  assert!(parse(&source).is_err());
 }
 #[test]
 fn top_level_symbol_names_are_unique_across_item_kinds(){
  assert!(parse("fn f() {} fn f(x:i64) {}").is_err());
  assert!(parse("actor A {} actor A {}").is_err());
  assert!(parse("fn Same() {} actor Same {}").is_err());
  assert!(parse("actor Same {} fn Same() {}").is_err());
  let parsed=parse("fn a() {} actor A {} fn b() {}").unwrap();
  assert_eq!(parsed.items.len(),3);
 }
 #[test]
 fn large_u64_match_patterns_and_i64_minimum_are_parsed_exactly(){
  let ast=parse(
   "fn main(x:u64)->u64{match x{18446744073709551615=>{return 1;},_=>{return 2;}}}"
  ).unwrap();
  let Item::Function(f)=&ast.items[0] else{panic!("function");};
  let Statement::Match{arms,..}=&f.body[0] else{panic!("match");};
  assert_eq!(arms[0].pattern,Pattern::UnsignedInteger(u64::MAX));
  let signed=parse("fn main()->i64{return -9223372036854775808;}").unwrap();
  let Item::Function(f)=&signed.items[0] else{panic!("function");};
  assert!(matches!(f.body[0],Statement::Return(Some(Expr::Integer(i64::MIN)))));
  assert!(parse("fn main()->i64{return -18446744073709551615;}").is_ok());
  // Parsing a negative u64 magnitude is syntactically possible;
  // semantic checking and lowering must reject its signed type.
  let pattern=parse("fn main(x:i64)->i64{match x{-9223372036854775808=>{return 1;},_=>{return 0;}}}").unwrap();
  let Item::Function(f)=&pattern.items[0] else{panic!("function");};
  let Statement::Match{arms,..}=&f.body[0] else{panic!("match");};
  assert_eq!(arms[0].pattern,Pattern::Integer(i64::MIN));
 }
 #[test]
 fn large_u64_literal_is_preserved_in_ast_without_signed_truncation(){
  let ast=parse("fn main()->u64{return 18446744073709551615;}").unwrap();
  let Item::Function(f)=&ast.items[0] else{panic!("function");};
  let Statement::Return(Some(Expr::UnsignedInteger(n)))=&f.body[0]
   else{panic!("u64 literal");};
  assert_eq!(*n,u64::MAX);
  assert!(parse("fn main()->u64{return 18446744073709551616;}").is_err());
 }
 #[test]
 fn bounded_type_nesting_and_generic_arity(){
  let nested=(0..31).fold("i64".to_owned(),|inner,_|format!("Option<{inner}>"));
  assert!(parse(&format!("fn f(x:{nested}) {{ return; }}")).is_ok());
  let excessive=format!("Option<{nested}>");
  assert!(parse(&format!("fn f(x:{excessive}) {{ return; }}")).is_err());
  let args=(0..32).map(|_|"i64").collect::<Vec<_>>().join(",");
  assert!(parse(&format!("fn f(x:Tuple<{args}>) {{ return; }}")).is_ok());
  assert!(parse(&format!("fn f(x:Tuple<{args},i64>) {{ return; }}")).is_err());
  assert!(parse("fn f(x:Option<>) { return; }").is_err());
  // Every parser type entrypoint must share the same depth bound.
  assert!(parse(&format!("fn f()->{excessive} {{ return; }}")).is_err());
  assert!(parse(&format!("actor A {{ state {{ x:{excessive}=0 }} }}")).is_err());
 }
 #[test]
 fn parameter_bindings_must_be_unique_in_every_callable(){
  assert!(parse("fn duplicate(x:i64,x:u64)->i64 { return 1; }").is_err());
  assert!(parse("actor A(x:i64,x:i64) {}").is_err());
  assert!(parse("actor A { on Ping(x:i64,x:i64) { return; } }").is_err());
  let accepted=parse("fn valid(x:i64,y:i64)->i64 { return x; }").unwrap();
  let Item::Function(function)=&accepted.items[0] else{panic!("function");};
  assert_eq!(function.params.len(),2);
 }
 #[test]
 fn callable_parameter_count_is_bounded(){
  let arguments=(0..257).map(|i|format!("p{i}:i64"))
   .collect::<Vec<_>>().join(",");
  let oversized=format!("fn f({arguments}) {{ return; }}");
  assert!(parse(&oversized).is_err());
  let valid=(0..256).map(|i|format!("p{i}:i64"))
   .collect::<Vec<_>>().join(",");
  assert!(parse(&format!("fn f({valid}) {{ return; }}")).is_ok());
 }
 #[test]
 fn actor_state_and_upgrade(){
  let p=parse("actor Player(id: u64) { state { gold: i64 = 0, energy: u64 = 100 } on Deposit(amount: i64) -> i64 { state.gold += amount; return state.gold; } upgrade from 1 to 2 (old: PlayerV1) -> PlayerV2 { return old; } }").unwrap();
  let Item::Actor(actor)=&p.items[0] else{panic!("actor expected");};
  assert_eq!(actor.state.len(),2);
  assert_eq!(actor.handlers.len(),1);
  assert_eq!(actor.upgrades.len(),1);
 }
 #[test]
 fn match_literal_patterns_and_nested_arms_are_preserved(){
  let source="fn pick(n:i64)->i64 { match n { -5 => { return 1; }, 0 => { return 2; }, _ => { if true { return 3; } else { return 4; } }, } }";
  let parsed=parse(source).unwrap();
  let Item::Function(function)=&parsed.items[0] else{panic!("function");};
  let Statement::Match{arms,..}=&function.body[0] else{panic!("match");};
  assert_eq!(arms.len(),3);
  assert_eq!(arms[0].pattern,Pattern::Integer(-5));
  assert_eq!(arms[1].pattern,Pattern::Integer(0));
  assert_eq!(arms[2].pattern,Pattern::Wildcard);
 }
 #[test]
 fn rejects_match_missing_arrow_or_bad_pattern(){
  assert!(parse("fn f(x:i64) { match x { 1 { return; } } }").is_err());
  assert!(parse("fn f(x:i64) { match x { what => { return; } } }").is_err());
  assert!(parse("fn f(x:i64) { match x { } }").is_err());
 }
 #[test]
 fn dotted_imports_are_preserved_and_duplicate_imports_fail(){
  let ast=parse(
   "module app.main; import app.math; import app.strings; fn main()->i64{return 1;}"
  ).unwrap();
  assert_eq!(ast.imports,vec!["app.math","app.strings"]);
  assert!(parse("module app.main; import app.math; import app.math; fn f() {}").is_err());
  assert!(parse("module app.main; import app.; fn f() {}").is_err());
 }
 #[test]
 fn postfix_propagation_parses_with_correct_precedence(){
  let ast=parse(
   "fn get()->Result<i64,bool>{return Ok(2);}     fn run()->Result<i64,bool>{let n:i64=get()?+3;return Ok(n);}"
  ).unwrap();
  let Item::Function(f)=&ast.items[1] else{panic!("function");};
  let Statement::Let{value:Expr::Binary{left,..},..}=&f.body[0]
   else{panic!("expected plus expression");};
  assert!(matches!(left.as_ref(),
   Expr::Unary{operator,operand} if operator=="try"&&
    matches!(operand.as_ref(),Expr::Call{..})
  ));
  assert!(parse("fn broken()->i64{return ?; }").is_err());
 }
 #[test]
 fn bounded_builtin_generic_constraints_are_retained(){
  let ast=parse(
   "fn twice<T:Integer>(n:T)->T{return n+n;} \
    fn id<A:Scalar,B:Bool>(a:A,b:B)->A{return a;}"
  ).unwrap();
  let Item::Function(f)=&ast.items[0] else{panic!("expected function");};
  assert_eq!(f.type_params,vec!["T"]);
  assert_eq!(f.type_bounds,vec![Some("Integer".into())]);
  let Item::Function(g)=&ast.items[1] else{panic!("expected function");};
  assert_eq!(g.type_bounds,vec![
   Some("Scalar".into()),Some("Bool".into())
  ]);
  assert!(parse("fn bad<T:>(n:T)->T{return n;}").is_err());
 }
 #[test]
 fn generic_function_parameters_are_preserved(){
  let ast=parse("fn identity<T>(value:T)->T { return value; } fn pair<A,B>(a:A,b:B)->A { return a; }").unwrap();
  let Item::Function(f)=&ast.items[0] else{panic!("function");};
  assert_eq!(f.type_params,vec!["T"]);
  assert_eq!(f.params[0].ty.name,"T");
  let Item::Function(pair)=&ast.items[1] else{panic!("function");};
  assert_eq!(pair.type_params,vec!["A","B"]);
  for invalid in [
   "fn id<T,T>(x:T)->T { return x; }",
   "fn id<>(x:i64)->i64 { return x; }",
   "actor A { on Run<T>(x:T) {} }",
  ]{
   assert!(parse(invalid).is_err(),"must reject: {invalid}");
  }
 }
 #[test]
 fn bare_none_pattern_is_nullary_but_some_requires_payload(){
  let source="fn f(x:Option<i64>)->Option<i64>{match x{Some(n)=>{return Some(n);},None=>{return None();}}}";
  let program=parse(source).unwrap();
  let Item::Function(f)=&program.items[0] else{panic!("function")};
  let Statement::Match{arms,..}=&f.body[0] else{panic!("match")};
  assert_eq!(arms[1].pattern,Pattern::Variant{name:"None".into(),binding:None});
  assert!(parse("fn f(x:Option<i64>){match x{Some=>{}}}").is_err());
 }
 #[test]
 fn parses_sum_match_and_rejects_invalid_variant_arity(){
  let ast=parse("fn f(x:Option<i64>)->Option<i64>{match x {Some(value)=>{return Some(value);},None()=>{return None();}}}").unwrap();
  let Item::Function(f)=&ast.items[0] else{panic!("function")};
  let Statement::Match{arms,..}=&f.body[0] else{panic!("match")};
  assert_eq!(arms[0].pattern,Pattern::Variant{name:"Some".into(),binding:Some("value".into())});
  assert_eq!(arms[1].pattern,Pattern::Variant{name:"None".into(),binding:None});
  for source in [
   "fn f(x:Option<i64>){match x {Some()=>{}}}",
   "fn f(x:Option<i64>){match x {None(n)=>{}}}",
   "fn f(x:Result<i64,bool>){match x {Err()=>{}}}",
  ]{assert!(parse(source).is_err(),"invalid arity: {source}");}
 }
 #[test]
 fn parses_break_continue_as_explicit_control_flow_statements(){
  let parsed=parse(r#"
   fn main()->i64{
    let i:i64=0;
    while i<10{
     i+=1;
     if i==3{continue;}
     if i==9{break;}
    }
    return i;
   }
  "#).unwrap();
  let Item::Function(function)=&parsed.items[0] else{panic!("fn")};
  let Statement::While{body,..}=&function.body[1] else{panic!("while")};
  assert!(matches!(&body[1],Statement::If{then_body,..}
   if matches!(then_body.first(),Some(Statement::Continue))));
  assert!(matches!(&body[2],Statement::If{then_body,..}
   if matches!(then_body.first(),Some(Statement::Break))));
  assert!(parse("fn main(){break}").is_err());
  assert!(parse("fn main(){continue}").is_err());
  assert!(parse("fn break()->i64{return 1;}").is_err());
  assert!(parse("fn continue()->i64{return 1;}").is_err());
  assert!(parse("fn main()->i64{let break:i64=2;return 1;}").is_err());
 }
 #[test]
 fn catches_bad_syntax(){assert!(parse("fn a( {").is_err());}
}
