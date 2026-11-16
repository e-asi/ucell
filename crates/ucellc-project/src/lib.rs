//! Offline, closed-world multi-file .cer static-module linker.
//!
//! A module `game.math` maps to ROOT/game/math.cer; imports must be
//! declared and DAG-acyclic. No network, package registry, dynamic
//! loading or implicit filesystem search. Linker rewrites every
//! cross-module function and nominal type to distinct LLVM-safe names,
//! respecting direct imports and AST visibility metadata, before HIR/MIR/LLVM.
//! Source declarations currently export by default; `pub` is compatibility syntax.
//!
//! Owned and inline values remain inside one synchronous LLVM image.
//! Dynamic projects also allow async main and known async std signatures.
//! Dynamic Actor projects link into one managed program and catalog. This does
//! not establish independently replaceable native CodeImage ABIs.
use std::collections::{HashMap,HashSet};
use std::fs;
use std::path::{Path,PathBuf};
use ucellc_parser::{Program,Item,Function,Statement,Expr,MatchArm,Pattern,Type,TypeDecl,Parameter};
pub mod shell;

#[derive(Clone,Debug,PartialEq,Eq)]
pub struct Error(pub String);
pub type Result<T>=std::result::Result<T,Error>;
fn fail<T>(reason:impl Into<String>)->Result<T>{Err(Error(reason.into()))}
const MAX_MODULES:usize=64;
const MAX_MODULE_BYTES:u64=1024*1024;
const MAX_MODULE_NAME:usize=160;
fn valid_segment(segment:&str)->bool{
 let mut chars=segment.bytes();
 chars.next().is_some_and(|c|c.is_ascii_alphabetic()||c==b'_')&&
 chars.all(|c|c.is_ascii_alphanumeric()||c==b'_')
}
fn valid_module(module:&str)->bool{
 !module.is_empty()&&module.len()<=MAX_MODULE_NAME&&
 module.split('.').all(valid_segment)&&
 module.split('.').count()<=16
}
fn filename(root:&Path,module:&str)->Result<PathBuf>{
 if !valid_module(module){return fail("unsafe or invalid module name");}
 let mut path=root.to_path_buf();
 for segment in module.split('.'){path.push(segment);}
 path.set_extension("cer");
 Ok(path)
}
#[derive(Clone)]
struct Module{
 name:String,
 program:Program,
}
struct Loader{
 root:PathBuf,
 visiting:HashSet<String>,
 loaded:HashSet<String>,
 modules:Vec<Module>,
}
impl Loader{
 fn visit(&mut self,module:&str)->Result<()>{
  if self.loaded.contains(module){return Ok(());}
  if self.visiting.contains(module){
   return fail(format!("cyclic .cer import detected at {module}"));
  }
  if self.loaded.len()+self.visiting.len()>=MAX_MODULES{
   return fail("multi-file project module count exceeds 64");
  }
  let target=filename(&self.root,module)?;
  let metadata=fs::symlink_metadata(&target).map_err(|e|
   Error(format!("cannot stat module {module}: {e}"))
  )?;
  if !metadata.is_file()||metadata.file_type().is_symlink()||
     metadata.len()>MAX_MODULE_BYTES{
   return fail(format!("module {module} is not a bounded regular file"));
  }
  let actual=target.canonicalize().map_err(|e|
   Error(format!("module canonicalization failed: {e}"))
  )?;
  if !actual.starts_with(&self.root){
   return fail("module attempts to escape project source root");
  }
  let source=fs::read_to_string(&target).map_err(|e|
   Error(format!("cannot read module {module}: {e}"))
  )?;
  if source.len() as u64>MAX_MODULE_BYTES{
   return fail(format!("module {module} grew past 1 MiB limit"));
  }
  let parsed=ucellc_parser::parse(&source).map_err(|errors|
   Error(errors.into_iter().map(|e|
    format!("{module}:{}..{}: {}",e.span.start,e.span.end,e.message)
   ).collect::<Vec<_>>().join("\n"))
  )?;
  if parsed.module.as_deref()!=Some(module){
   return fail(format!(
    "module declaration does not match path: expected {module}, found {:?}",
    parsed.module
   ));
  }
  // Cross-module code generation is static inside ONE LLVM image,
  // not a stable DLL/FFI or independently replaceable CodeImage ABI.
  // The whole linked unit chooses one native return ABI.
  self.visiting.insert(module.into());
  for dependency in &parsed.imports{
   if dependency==module{return fail("module cannot import itself");}
   self.visit(dependency)?;
  }
  self.visiting.remove(module);
  self.loaded.insert(module.into());
  self.modules.push(Module{
   name:module.into(),program:parsed
  });
  Ok(())
 }
}
#[derive(Clone)]
struct Export{symbol:String,public:bool}
type Exports=HashMap<String,HashMap<String,Export>>;
#[derive(Clone)]
struct TypeExport{symbol:String,public:bool,variants:Option<HashSet<String>>,actor:bool}
type TypeExports=HashMap<String,HashMap<String,TypeExport>>;
fn reserved_linker(name:&str)->bool{name.starts_with("__ucell_")}
fn builtin(name:&str)->bool{
 if ucellc_async_mir::shared::operation(name){return true;}
 matches!(name,"fn_ref"|"select"|"make_ref"|"ref_eq"|"Some"|"None"|"Ok"|"Err"|"print"|"print_i64"|"print_u64"|"print_bool"|"assert"|
  "clone"|"len"|"str_len"|"str_eq"|"str_concat"|"str_slice"|"str_clone"|
  "str_push"|"str_insert"|"str_remove_range"|"str_replace_range"|"str_truncate"|"str_clear"|
  "str_contains"|"str_starts_with"|"str_ends_with"|"str_find"|"str_is_empty"|
  "vec_new"|"vec_with_capacity"|"vec_from"|"vec_clone"|"vec_capacity"|
  "vec_push"|"vec_insert"|"vec_reserve"|"vec_clear"|"vec_pop"|"vec_remove"|
  "vec_extend"|"vec_truncate"|"vec_reverse"|"vec_swap"|"vec_is_empty"|
  "map_new"|"map_put"|"map_get"|"map_has"|"map_remove"|"map_clear"|"map_is_empty"|
  "binary_new"|"binary_push"|"binary_concat"|"binary_slice"|"binary_extend"|"binary_clear")
}
fn builtin_type(name:&str)->bool{
 matches!(name,"Shared"|"Fn"|"Ref"|"i64"|"u64"|"bool"|"unit"|"String"|"string"|"Text"|"Option"|"Result"|"Array"|"Slice"|"Vec"|"Map"|"Binary"|"Json"|
 "ActorRef"|"MonitorRef"|"ChildRef"|"RemoteRef"|"RemoteMonitorRef"|"ActorExit"|"ActorExitSignal"|
 "SupervisionInfo"|"ChildInfo"|"NodeInfo"|"NodeMonitorRef"|"NodeDown"|"RemoteActorDown")
}
// Actor type operands are syntax, not ordinary variable arguments. Keep their
// positions explicit so a local value sharing a type name is never rewritten.
fn actor_operand(name:&str)->Option<usize>{Some(match name{
 "spawn"|"self"|"supervise"|"supervision"|"supervision_backoff"|"supervision_drain"|"trap_exit"|"receive_exit"|"supervision_info"|
 "whereis"|"remote"|"remote_spawn"|"remote_group_members"|"receive_remote_exit"=>0,
 "stop"|"exit"|"monitor"|"down"|"demonitor"|"link"|"unlink"|"child"|"unsupervise"|
 "child_info"|"child_ready"|"child_status"|"terminate_child"|"restart_child"|
 "register"|"unregister"|"controlling_process"|"remote_down"|"monitor_remote"|"demonitor_remote"|"link_remote"|
 "unlink_remote"|"remote_stop"|"remote_group_join"|"remote_group_leave"=>1,
 _=>return None,
})}
fn actor_operation(name:&str)->bool{
 actor_operand(name).is_some()||matches!(name,"try_request"|"wait_any"|"wait_any_or_shutdown"|"cancel_request"|"send"|"call"|"request"|"receive"|"post"|"supervise_start"|
 "remote_request"|"remote_spawn_start"|"node_name"|"nodes"|"node_info"|"monitor_node"|"node_down"|"demonitor_node")
}
fn encoded_module(module:&str)->String{
 let mut encoded=String::new();
 for segment in module.split('.'){
  encoded.push_str(&segment.len().to_string());encoded.push('_');
  encoded.push_str(segment);encoded.push('_');
 }
 encoded
}
fn mangle(module:&str,function:&str,entry:&str)->Result<String>{
 if !valid_segment(function){return fail("module function needs ASCII LLVM-safe name");}
 if module==entry&&function=="main"{return Ok("main".into());}
 Ok(format!("__ucell_mod_{}_{function}",encoded_module(module)))
}
fn mangle_type(module:&str,name:&str)->Result<String>{
 if !valid_segment(name){return fail("module type needs an ASCII identifier");}
 // The distinct type namespace length-prefixes the final component too.
 Ok(format!("__ucell_type_{}{}_{name}",encoded_module(module),name.len()))
}
fn declaration_name(declaration:&TypeDecl)->(&str,bool){
 match declaration{
  TypeDecl::Struct(declaration)=>(&declaration.name,declaration.public),
  TypeDecl::Enum(declaration)=>(&declaration.name,declaration.public),
 }
}
#[derive(Clone)]
struct Resolver<'a>{module:&'a Module,functions:&'a Exports,types:&'a TypeExports,allow_async:bool,
 locals:HashSet<String>,
 // Only the Shell's compiler-owned AST may carry an already-linked nominal
 // type from a retained binding. Ordinary source projects never enable this.
 trusted_types:Option<&'a HashMap<String,TypeExport>>,
}
impl Resolver<'_>{
 fn type_export(&self,name:&str)->Result<&TypeExport>{
  if let Some(found)=self.trusted_types.and_then(|types|types.get(name)){return Ok(found);}
  // Shell-local declarations retain parser identifiers (including Unicode).
  // File-module names still follow the existing ASCII linker profile.
  if self.trusted_types.is_some()&&!reserved_linker(name){
   if let Some(found)=self.types.get(&self.module.name).and_then(|table|table.get(name)){return Ok(found);}
  }
  let parts=name.split("::").collect::<Vec<_>>();
  if parts.is_empty()||parts.iter().any(|part|!valid_segment(part)||reserved_linker(part)){
   return fail(format!("invalid or reserved type reference {name}"));
  }
  let short=*parts.last().expect("nonempty type reference");
  if parts.len()==1{
   if let Some(found)=self.types.get(&self.module.name).and_then(|table|table.get(short)){
    return Ok(found);
   }
   let mut matched=None;let mut private=None;
   for imported in &self.module.program.imports{
    if let Some(candidate)=self.types.get(imported).and_then(|table|table.get(short)){
     if !candidate.public{private=Some(imported);continue;}
     if matched.replace(candidate).is_some(){return fail(format!("ambiguous imported type: {short}"));}
    }
   }
   if let Some(found)=matched{return Ok(found);}
   if let Some(owner)=private{return fail(format!("private type {owner}::{short} is not importable"));}
   return fail(format!("unresolved type {short} in module {}",self.module.name));
  }
  let owner=parts[..parts.len()-1].join(".");
  if owner!=self.module.name&&!self.module.program.imports.contains(&owner){
   return fail(format!("module {} did not import {owner}",self.module.name));
  }
  let found=self.types.get(&owner).and_then(|table|table.get(short))
   .ok_or_else(||Error(format!("unknown qualified type {name}")))?;
  if owner!=self.module.name&&!found.public{return fail(format!("private type {name}"));}
  Ok(found)
 }
 fn ty(&self,ty:&Type,parameters:&[String])->Result<Type>{
  if parameters.contains(&ty.name){
   if !ty.arguments.is_empty(){return fail("generic type variable cannot have type arguments");}
   return Ok(ty.clone());
  }
  if builtin_type(&ty.name){
   let mut arguments=Vec::new();
   for (index,argument) in ty.arguments.iter().enumerate(){
    if ty.name=="Array"&&index==1{
     let length=argument.name.parse::<usize>().map_err(|_|Error("array length must be a decimal constant".into()))?;
     if !argument.arguments.is_empty()||length>32{return fail("array length exceeds 32 or has type arguments");}
     arguments.push(Type{name:length.to_string(),arguments:Vec::new()});
    }else{arguments.push(self.ty(argument,parameters)?);}
   }
   return Ok(Type{name:ty.name.clone(),arguments});
  }
  let found=self.type_export(&ty.name)?;
  if !ty.arguments.is_empty(){return fail("user-defined struct/enum types are not generic");}
  Ok(Type{name:found.symbol.clone(),arguments:Vec::new()})
 }
 fn function(&self,name:&[String])->Result<String>{
  if name.len()==1&&ucellc_parser::is_anonymous_name(&name[0]){return self.functions.get(&self.module.name).and_then(|t|t.get(&name[0])).map(|e|e.symbol.clone()).ok_or_else(||Error("anonymous helper is missing".into()));}
  let qualified=name.join("::");
  if ucellc_parser::value_builtins::signature(&qualified).is_some(){return Ok(qualified);}
  if self.allow_async&&ucellc_async_mir::builtins::is_builtin(&qualified){return Ok(qualified);}
  if self.allow_async&&name.len()==1&&actor_operation(&qualified){return Ok(qualified);}
  if self.trusted_types.is_some()&&name.len()==1&&!reserved_linker(&name[0]){
   if let Some(found)=self.functions.get(&self.module.name).and_then(|table|table.get(&name[0])){
    return Ok(found.symbol.clone());
   }
  }
  if name.is_empty()||name.iter().any(|part|!valid_segment(part)||reserved_linker(part)){
   return fail("empty, invalid or reserved function reference");
  }
  let function=name.last().expect("nonempty function reference");
  if name.len()==1{
   // Compiler builtins never participate in imported-name resolution.
   if builtin(function){return Ok(function.clone());}
   if let Some(found)=self.functions.get(&self.module.name).and_then(|table|table.get(function)){
    return Ok(found.symbol.clone());
   }
   let mut matched=None;let mut private=None;
   for imported in &self.module.program.imports{
    if let Some(candidate)=self.functions.get(imported).and_then(|table|table.get(function)){
     if !candidate.public{private=Some(imported);continue;}
     if matched.replace(candidate.symbol.clone()).is_some(){return fail(format!("ambiguous imported function: {function}"));}
    }
   }
   if let Some(symbol)=matched{return Ok(symbol);}
   if let Some(owner)=private{return fail(format!("private function {owner}.{function} is not importable"));}
   return fail(format!("unresolved function {function} in module {}",self.module.name));
  }
  let owner=name[..name.len()-1].join(".");
  if owner!=self.module.name&&!self.module.program.imports.contains(&owner){
   return fail(format!("module {} did not import {owner}",self.module.name));
  }
  let found=self.functions.get(&owner).and_then(|table|table.get(function))
   .ok_or_else(||Error(format!("unknown qualified function {owner}.{function}")))?;
  if owner!=self.module.name&&!found.public{return fail(format!("private function {owner}.{function}"));}
  Ok(found.symbol.clone())
 }
 fn constructor(&self,name:&str)->Result<String>{
  let (owner,variant)=name.rsplit_once("::").ok_or_else(||Error("enum constructor must name its type".into()))?;
  let found=self.type_export(owner)?;
  let variants=found.variants.as_ref().ok_or_else(||Error(format!("{owner} is not an enum or Actor")))?;
  if !variants.contains(variant){return fail(format!("unknown enum variant or Actor Handler {name}"));}
  Ok(format!("{}::{variant}",found.symbol))
 }
 fn constructor_candidate(&self,name:&str)->bool{
  let Some((owner,_))=name.rsplit_once("::")else{return false;};
  if self.trusted_types.is_some_and(|types|types.contains_key(owner)){return true;}
  if let Some((module,short))=owner.rsplit_once("::"){
   return self.types.get(&module.replace("::",".")).is_some_and(|table|table.contains_key(short));
  }
  self.types.get(&self.module.name).is_some_and(|table|table.contains_key(owner))||
   self.module.program.imports.iter().any(|imported|
    self.types.get(imported).is_some_and(|table|table.contains_key(owner)))
 }
}
fn segments(expr:&Expr)->Option<Vec<String>>{
 match expr{
  Expr::Variable(name)=>Some(name.split("::").map(str::to_owned).collect()),
  Expr::Field{base,name}=>{let mut parts=segments(base)?;parts.push(name.clone());Some(parts)},
  Expr::Group(inner)=>segments(inner),
  _=>None,
 }
}
fn qualified_callee(expr:&Expr)->bool{
 match expr{
  Expr::Group(inner)=>qualified_callee(inner),
  Expr::Variable(name)=>name.contains("::"),
  _=>false,
 }
}
fn rewrite_expr(expr:&Expr,resolver:&Resolver<'_>)->Result<Expr>{
 if let Expr::Comprehension{output,qualifiers}=expr{
  use ucellc_parser::{Qualifier as Q,ComprehensionOutput as O};
  let mut scope=resolver.clone();let mut rewritten=Vec::new();
  for q in qualifiers{rewritten.push(match q{
   Q::Generate{name,iterable}=>{let iterable=rewrite_expr(iterable,&scope)?;scope.locals.insert(name.clone());Q::Generate{name:name.clone(),iterable}},
   Q::BinaryGenerate{name,iterable}=>{let iterable=rewrite_expr(iterable,&scope)?;scope.locals.insert(name.clone());Q::BinaryGenerate{name:name.clone(),iterable}},
   Q::MapGenerate{key,value,iterable}=>{let iterable=rewrite_expr(iterable,&scope)?;scope.locals.insert(key.clone());scope.locals.insert(value.clone());Q::MapGenerate{key:key.clone(),value:value.clone(),iterable}},
   Q::Filter(e)=>Q::Filter(rewrite_expr(e,&scope)?),
  });}
  let output=match output{O::List(e)=>O::List(Box::new(rewrite_expr(e,&scope)?)),O::Map{key,value}=>O::Map{key:Box::new(rewrite_expr(key,&scope)?),value:Box::new(rewrite_expr(value,&scope)?)},O::Binary(v)=>O::Binary(v.iter().map(|e|rewrite_expr(e,&scope)).collect::<Result<_>>()?)};
  return Ok(Expr::Comprehension{output,qualifiers:rewritten});
 }
 if let Some(rewritten)=ucellc_parser::comprehension::map_children(expr,&mut |child|rewrite_expr(child,resolver)){
  return rewritten;
 }
 Ok(match expr{
  Expr::Array(values)=>Expr::Array(values.iter().map(|value|rewrite_expr(value,resolver)).collect::<Result<Vec<_>>>()?),
  Expr::Index{base,index}=>Expr::Index{
   base:Box::new(rewrite_expr(base,resolver)?),index:Box::new(rewrite_expr(index,resolver)?),
  },
  Expr::Slice{base,start,end}=>Expr::Slice{
   base:Box::new(rewrite_expr(base,resolver)?),
   start:start.as_deref().map(|value|rewrite_expr(value,resolver).map(Box::new)).transpose()?,
   end:end.as_deref().map(|value|rewrite_expr(value,resolver).map(Box::new)).transpose()?,
  },
  Expr::Call{callee,arguments}=>{
   if matches!(callee.as_ref(),Expr::Variable(n)if n=="fn_ref"){
    if !resolver.allow_async{return fail("fn_ref requires the managed/native-segments service profile");}
    let Some((target,captures))=arguments.split_first()else{return fail("fn_ref expects a named function and optional captures");};
    let path=segments(target).ok_or_else(||Error("fn_ref expects a named function".into()))?;
    let mut arguments=vec![Expr::Variable(resolver.function(&path)?)];arguments.extend(captures.iter().map(|e|rewrite_expr(e,resolver)).collect::<Result<Vec<_>>>()?);
    return Ok(Expr::Call{callee:callee.clone(),arguments});
   }
   let path=segments(callee);
   if resolver.allow_async&&(path.is_none()||path.as_ref().is_some_and(|p|resolver.locals.contains(&p[0]))){
    return Ok(Expr::Call{callee:Box::new(rewrite_expr(callee,resolver)?),arguments:arguments.iter().map(|e|rewrite_expr(e,resolver)).collect::<Result<_>>()?});
   }
   let name=segments(callee).ok_or_else(||Error("module profile rejects indirect function call".into()))?;
   let qualified=name.join("::");
   let function=resolver.function(&name);
   let symbol=match function{
    Ok(symbol)=>symbol,
    Err(_) if qualified_callee(callee)&&resolver.constructor_candidate(&qualified)=>resolver.constructor(&qualified)?,
    Err(error)=>return Err(error),
   };
   Expr::Call{callee:Box::new(Expr::Variable(symbol)),
    arguments:arguments.iter().enumerate().map(|(index,value)|{
     if resolver.allow_async&&name.len()==1&&actor_operand(&qualified)==Some(index){
      let Expr::Variable(actor)=value else{return fail(format!("Actor operand for {qualified} must be a type name"));};
      let found=resolver.type_export(actor)?;
      if !found.actor{return fail(format!("{actor} is not an Actor"));}
      return Ok(Expr::Variable(found.symbol.clone()));
     }
     rewrite_expr(value,resolver)
    }).collect::<Result<Vec<_>>>()?}
  }
  Expr::Binary{operator,left,right}=>Expr::Binary{
   operator:operator.clone(),left:Box::new(rewrite_expr(left,resolver)?),right:Box::new(rewrite_expr(right,resolver)?),
  },
  Expr::Unary{operator,operand}=>Expr::Unary{operator:operator.clone(),operand:Box::new(rewrite_expr(operand,resolver)?)},
  Expr::Group(inner)=>Expr::Group(Box::new(rewrite_expr(inner,resolver)?)),
  Expr::Field{base,name}=>Expr::Field{base:Box::new(rewrite_expr(base,resolver)?),name:name.clone()},
  Expr::Record{name,fields}=>{
   let found=resolver.type_export(name)?;
   if found.variants.is_some(){return fail("record literal requires a struct type");}
   Expr::Record{name:found.symbol.clone(),fields:fields.iter().map(|(name,value)|
    Ok((name.clone(),rewrite_expr(value,resolver)?))).collect::<Result<Vec<_>>>()?}
  }
  Expr::Variable(name) if name.contains("::")=>Expr::Variable(resolver.constructor(name)?),
  other=>other.clone(),
 })
}
fn rewrite_body(body:&[Statement],resolver:&Resolver<'_>,parameters:&[String])->Result<Vec<Statement>>{
 let mut scope=resolver.clone();
 body.iter().map(|statement|{let resolver=&scope;let result=match statement{
  Statement::Let{name,ty,value}=>Statement::Let{
   name:name.clone(),ty:ty.as_ref().map(|ty|resolver.ty(ty,parameters)).transpose()?,value:rewrite_expr(value,resolver)?,
  },
  Statement::Return(value)=>Statement::Return(value.as_ref().map(|value|rewrite_expr(value,resolver)).transpose()?),
  Statement::Expr(value)=>Statement::Expr(rewrite_expr(value,resolver)?),
  Statement::Block(body)=>Statement::Block(rewrite_body(body,resolver,parameters)?),
  Statement::If{condition,then_body,else_body}=>Statement::If{
   condition:rewrite_expr(condition,resolver)?,then_body:rewrite_body(then_body,resolver,parameters)?,
   else_body:rewrite_body(else_body,resolver,parameters)?,
  },
  Statement::While{condition,body}=>Statement::While{
   condition:rewrite_expr(condition,resolver)?,body:rewrite_body(body,resolver,parameters)?,
  },
  Statement::For{name,iterable,body}=>Statement::For{
   name:name.clone(),iterable:rewrite_expr(iterable,resolver)?,
   body:{let mut scope=resolver.clone();scope.locals.insert(name.clone());rewrite_body(body,&scope,parameters)?},
  },
  Statement::Break=>Statement::Break,Statement::Continue=>Statement::Continue,
  Statement::Match{scrutinee,arms}=>Statement::Match{
   scrutinee:rewrite_expr(scrutinee,resolver)?,arms:arms.iter().map(|arm|Ok(MatchArm{
    pattern:match &arm.pattern{
     Pattern::Variant{name,binding} if name.contains("::")=>Pattern::Variant{
      name:resolver.constructor(name)?,binding:binding.clone(),
     },
     other=>other.clone(),
    },
    body:{let mut scope=resolver.clone();if let Pattern::Variant{binding:Some(name),..}=&arm.pattern{scope.locals.insert(name.clone());}rewrite_body(&arm.body,&scope,parameters)?},
   })).collect::<Result<Vec<_>>>()?,
  },
 };if let Statement::Let{name,..}=statement{scope.locals.insert(name.clone());}Ok(result)}).collect()
}
fn rewrite_function_body(function:&Function,resolver:&Resolver<'_>)->Result<Vec<Statement>>{
 let mut scope=resolver.clone();scope.locals.extend(function.params.iter().map(|p|p.name.clone()));scope.locals.insert("state".into());
 rewrite_body(&function.body,&scope,&function.type_params)
}
fn rewrite_declaration(declaration:&TypeDecl,resolver:&Resolver<'_>)->Result<TypeDecl>{
 let (name,_)=declaration_name(declaration);let symbol=resolver.type_export(name)?.symbol.clone();
 Ok(match declaration{
  TypeDecl::Struct(declaration)=>{
   let mut emitted=declaration.clone();emitted.name=symbol;
   emitted.fields=declaration.fields.iter().map(|field|Ok(Parameter{
    name:field.name.clone(),ty:resolver.ty(&field.ty,&[])?,
   })).collect::<Result<Vec<_>>>()?;
   TypeDecl::Struct(emitted)
  }
  TypeDecl::Enum(declaration)=>{
   let mut emitted=declaration.clone();emitted.name=symbol;
   for variant in &mut emitted.variants{
    variant.payload=variant.payload.as_ref().map(|ty|resolver.ty(ty,&[])).transpose()?;
   }
   TypeDecl::Enum(emitted)
  }
 })
}
fn check_public_interfaces(types:&[TypeDecl],items:&[Item])->Result<()>{
 let definitions=types.iter().map(|declaration|(declaration_name(declaration).0,declaration))
  .collect::<HashMap<_,_>>();
 fn check_type(ty:&Type,parameters:&[String],definitions:&HashMap<&str,&TypeDecl>,seen:&mut HashSet<String>)->Result<()>{
  // Nominal reference chains can be much deeper than a single parsed
  // type expression. Walk iteratively before the layout pass bounds them.
  let mut pending=vec![ty];
  while let Some(ty)=pending.pop(){
   if parameters.contains(&ty.name){continue;}
   if let Some(declaration)=definitions.get(ty.name.as_str()){
    if !declaration_name(declaration).1{return fail(format!("public interface leaks private type {}",ty.name));}
    if seen.insert(ty.name.clone()){
     match declaration{
      TypeDecl::Struct(declaration)=>pending.extend(declaration.fields.iter().map(|field|&field.ty)),
      TypeDecl::Enum(declaration)=>pending.extend(declaration.variants.iter().filter_map(|variant|variant.payload.as_ref())),
     }
    }
   }
   pending.extend(&ty.arguments);
  }
  Ok(())
 }
 let mut seen=HashSet::new();
 for declaration in types{
  let (name,public)=declaration_name(declaration);
  if public{check_type(&Type{name:name.into(),arguments:Vec::new()},&[],&definitions,&mut seen)?;}
 }
 for item in items{
  if let Item::Actor(actor)=item{
   for ty in actor.params.iter().map(|p|&p.ty).chain(actor.state.iter().map(|s|&s.ty))
    .chain(actor.handlers.iter().flat_map(|h|h.params.iter().map(|p|&p.ty).chain(h.output.iter()))){
    check_type(ty,&[],&definitions,&mut seen)?;
   }
   continue;
  }
  let Item::Function(function)=item else{unreachable!()};
  if !function.public{continue;}
  for parameter in &function.params{check_type(&parameter.ty,&function.type_params,&definitions,&mut seen)?;}
  if let Some(output)=&function.output{check_type(output,&function.type_params,&definitions,&mut seen)?;}
 }
 Ok(())
}
/// Link a closed-world synchronous project into one LLVM image. Type
/// identities remain nominal; scalar generic templates keep their variables
/// for the subsequent monomorphization pass. No dynamic CodeImage ABI is used.
pub fn load(root:&Path,entry:&str)->Result<Program>{load_profile(root,entry,true)}
/// The Typed MIR runner can return any supported concrete value from main.
/// Source path, module DAG, symbol and type identity checks match native load.
pub fn load_dynamic(root:&Path,entry:&str)->Result<Program>{load_profile(root,entry,false)}
fn load_profile(root:&Path,entry:&str,native_entry:bool)->Result<Program>{
 if !valid_module(entry){return fail("invalid root module");}
 let root=root.canonicalize().map_err(|error|Error(format!("cannot canonicalize project root: {error}")))?;
 if !root.is_dir(){return fail("project root must be a directory");}
 let mut loader=Loader{root,visiting:HashSet::new(),loaded:HashSet::new(),modules:Vec::new()};
 loader.visit(entry)?;
 let root_module=loader.modules.last().ok_or_else(||Error("empty module project".into()))?;
 let entry_main=root_module.program.items.iter().find_map(|item|
  match item{Item::Function(function) if function.name=="main"=>Some(function),_=>None}
 ).ok_or_else(||Error(format!("entry module {entry} does not define fn main")))?;
  let correct_return=entry_main.output.as_ref().is_none_or(|ty|matches!(
   (ty.name.as_str(),ty.arguments.as_slice()),
   ("i64"|"u64"|"bool",[])|("Option",[_])|("Result",[_,_])
  ));
 if entry_main.is_async&&native_entry||!entry_main.type_params.is_empty()||!entry_main.params.is_empty(){
  return fail("project main must be parameterless and non-generic; native main must be synchronous");
 }
 if native_entry&&!correct_return{
  return fail("native project main must return unit, scalar or Option/Result");
 }
 let (functions,types)=exports_for(&loader.modules,entry,native_entry)?;
 let (declarations,items)=rewrite_modules(&loader.modules,&functions,&types,!native_entry)?;
 check_public_interfaces(&declarations,&items)?;
 Ok(Program{module:Some(entry.into()),imports:Vec::new(),types:declarations,items})
}
fn exports_for(modules:&[Module],entry:&str,native_entry:bool)->Result<(Exports,TypeExports)>{
 let mut functions=Exports::new();let mut types=TypeExports::new();let mut symbols=HashSet::new();
 for module in modules{
  let mut function_table=HashMap::new();let mut type_table=HashMap::new();let mut local_names=HashSet::new();
  for declaration in &module.program.types{
   let (name,public)=declaration_name(declaration);
   if reserved_linker(name)||builtin(name)||builtin_type(name){return fail("module type uses a reserved compiler name");}
   if !local_names.insert(name.to_owned()){return fail(format!("duplicate type or function {name} in {}",module.name));}
   let symbol=mangle_type(&module.name,name)?;
   if !symbols.insert(symbol.clone()){return fail("two module declarations map to the same linker symbol");}
   let variants=match declaration{
    TypeDecl::Struct(_)=>None,
    TypeDecl::Enum(declaration)=>Some(declaration.variants.iter().map(|variant|variant.name.clone()).collect()),
   };
   type_table.insert(name.to_owned(),TypeExport{symbol,public,variants,actor:false});
  }
  for item in &module.program.items{
   if let Item::Actor(actor)=item{
    if native_entry{return fail("static native project does not support Actor declarations; use run-project for managed Actor services");}
    if reserved_linker(&actor.name)||builtin(&actor.name)||builtin_type(&actor.name)||actor_operation(&actor.name){return fail("Actor uses a reserved compiler name");}
    if !local_names.insert(actor.name.clone()){return fail(format!("duplicate type, Actor or function {} in {}",actor.name,module.name));}
    let symbol=mangle_type(&module.name,&actor.name)?;
    if !symbols.insert(symbol.clone()){return fail("Actor linker symbol collision");}
    type_table.insert(actor.name.clone(),TypeExport{symbol,public:true,
     variants:Some(actor.handlers.iter().map(|handler|handler.name.clone()).collect()),actor:true});
    continue;
   }
   let Item::Function(function)=item else{unreachable!()};
   if function.is_async&&native_entry{return fail("static native project does not support async function ABI");}
   let qualified=format!("{}::{}",module.name.replace('.',"::"),function.name);
   if ucellc_async_mir::builtins::is_builtin(&qualified)||ucellc_parser::value_builtins::signature(&qualified).is_some(){return fail("module declaration shadows a standard-library function");}
   if reserved_linker(&function.name)&&!ucellc_parser::is_anonymous_name(&function.name)||function.type_params.iter().any(|name|reserved_linker(name)){
    return fail("module function or generic parameter uses reserved linker prefix");
   }
   if builtin(&function.name)||!native_entry&&actor_operation(&function.name){return fail("module function uses a reserved compiler builtin name");}
   if !local_names.insert(function.name.clone()){
    return fail(format!("duplicate type or function {} in {}",function.name,module.name));
   }
   let symbol=mangle(&module.name,&function.name,entry)?;
   if !symbols.insert(symbol.clone()){return fail("two module declarations map to the same linker symbol");}
   function_table.insert(function.name.clone(),Export{symbol,public:function.public});
  }
  functions.insert(module.name.clone(),function_table);types.insert(module.name.clone(),type_table);
 }
 Ok((functions,types))
}
fn rewrite_modules(modules:&[Module],functions:&Exports,types:&TypeExports,allow_async:bool)->Result<(Vec<TypeDecl>,Vec<Item>)>{
 let mut items=Vec::new();let mut declarations=Vec::new();
 for module in modules{
  let resolver=Resolver{module,functions,types,allow_async,trusted_types:None,locals:HashSet::new()};
  for declaration in &module.program.types{declarations.push(rewrite_declaration(declaration,&resolver)?);}
  for item in &module.program.items{
   if let Item::Actor(actor)=item{
    let mut emitted=actor.clone();emitted.name=types[&module.name][&actor.name].symbol.clone();
    for parameter in &mut emitted.params{parameter.ty=resolver.ty(&parameter.ty,&[])?;}
    for field in &mut emitted.state{
     field.ty=resolver.ty(&field.ty,&[])?;field.initial=rewrite_expr(&field.initial,&resolver)?;
    }
    for handler in &mut emitted.handlers{
     for parameter in &mut handler.params{parameter.ty=resolver.ty(&parameter.ty,&handler.type_params)?;}
     handler.output=handler.output.as_ref().map(|ty|resolver.ty(ty,&handler.type_params)).transpose()?;
     handler.body=rewrite_function_body(handler,&resolver)?;
    }
    for upgrade in &mut emitted.upgrades{upgrade.body=rewrite_body(&upgrade.body,&resolver,&[])?;}
    items.push(Item::Actor(emitted));continue;
   }
   let Item::Function(function)=item else{unreachable!()};
   let mut emitted:Function=function.clone();
   emitted.name=functions[&module.name][&function.name].symbol.clone();
   for parameter in &mut emitted.params{parameter.ty=resolver.ty(&parameter.ty,&function.type_params)?;}
   emitted.output=function.output.as_ref().map(|ty|resolver.ty(ty,&function.type_params)).transpose()?;
   emitted.body=rewrite_function_body(function,&resolver)?;
   items.push(Item::Function(emitted));
  }
 }
 Ok((declarations,items))
}
#[cfg(test)]
mod tests{
 use super::*;
 use std::time::{SystemTime,UNIX_EPOCH};
 fn folder()->PathBuf{
  let stamp=SystemTime::now().duration_since(UNIX_EPOCH)
   .unwrap().as_nanos();
  let root=std::env::temp_dir().join(format!(
   "ucell-project-{}-{stamp}",std::process::id()
  ));
  fs::create_dir_all(root.join("app")).unwrap();
  root
 }
 fn write(root:&Path,name:&str,source:&str){
  let target=filename(root,name).unwrap();
  fs::create_dir_all(target.parent().unwrap()).unwrap();
  fs::write(target,source).unwrap();
 }
 #[test]
 fn module_type_declarations_are_linked_with_nominal_names(){
  for declaration in ["struct Point{x:i64}","enum Choice{Empty,Value(i64)}"]{
   let root=folder();
   write(&root,"app.api",&format!("module app.api; {declaration} fn value()->i64{{return 7;}}"));
   write(&root,"app.main","module app.main;import app.api;fn main()->i64{return value();}");
   let linked=load(&root,"app.main").unwrap();
   assert_eq!(linked.types.len(),1);
   assert!(declaration_name(&linked.types[0]).0.starts_with("__ucell_type_"));
   fs::remove_dir_all(root).unwrap();
  }
 }
 #[test]
 fn project_links_sequence_and_text_native_abis(){
  for body in [
   "fn helper(value:[u64;1])->[u64;1]{return value;} fn main()->i64{return 0;}",
   "fn helper(value:[u64])->u64{return 0;} fn main()->i64{return 0;}",
   "fn helper(value:String)->String{return value;} fn main()->i64{return 0;}",
   "fn main()->i64{let values=[1];return values[0];}",
   "fn main()->i64{let value=\"text\";return 0;}",
  ]{
   let root=folder();
   write(&root,"app.main",&format!("module app.main;{body}"));
   assert!(load(&root,"app.main").is_ok());
   fs::remove_dir_all(root).unwrap();
  }
 }
 #[test]
 fn two_module_public_call_links_to_native_llvm_symbol(){
  let root=folder();
  write(&root,"app.math",
   "module app.math; pub fn twice(x:i64)->i64{return x*2;}");
  write(&root,"app.main",
   "module app.main; import app.math; fn main()->i64{return twice(21);}");
  let project=load(&root,"app.main").unwrap();
  assert_eq!(project.items.len(),2);
  assert!(project.imports.is_empty());
  let ir=ucellc_llvm::emit_ir(&project).unwrap();
  assert!(ir.contains("define i64 @ucell___ucell_mod_3_app_4_math__twice"));
  assert!(ir.contains("call i64 @ucell___ucell_mod_3_app_4_math__twice"));
  fs::remove_dir_all(root).unwrap();
 }
 #[test]
 fn imported_void_function_is_a_typed_statement_call(){
  let root=folder();
  write(&root,"app.util",
   "module app.util; pub fn ping(x:i64){let copied:i64=x;}");
  write(&root,"app.main",
   "module app.main; import app.util; \
    fn main()->i64{ping(8);return 0;}");
  let linked=load(&root,"app.main").unwrap();
  let ir=ucellc_llvm::emit_ir(&linked).unwrap();
  assert!(ir.contains("define void @ucell___ucell_mod_3_app_4_util__ping"));
  assert!(ir.contains("call void @ucell___ucell_mod_3_app_4_util__ping"));
  fs::remove_dir_all(root).unwrap();
 }
 #[test]
 fn module_mangling_disambiguates_dotted_and_underscored_paths(){
  let root=folder();
  write(&root,"app.math",
   "module app.math; pub fn f(x:i64)->i64{return x+1;}");
  write(&root,"app__math",
   "module app__math; pub fn f(x:i64)->i64{return x+2;}");
  write(&root,"app.main",
   "module app.main; import app.math; import app__math; \
    fn main()->i64{return app.math.f(2)+app__math.f(3);}");
  let linked=load(&root,"app.main").unwrap();
  let llvm=ucellc_llvm::emit_ir(&linked).unwrap();
  assert!(llvm.contains("@ucell___ucell_mod_3_app_4_math__f"));
  assert!(llvm.contains("@ucell___ucell_mod_9_app__math__f"));
  fs::remove_dir_all(root).unwrap();
 }
 #[test]
 fn imported_scalar_generic_specializes_into_a_real_native_symbol(){
  let root=folder();
  write(&root,"app.util",
   "module app.util; pub fn id<T>(x:T)->T{return x;}");
  write(&root,"app.main",
   "module app.main; import app.util; fn main()->i64{return id(21);}");
  let linked=load(&root,"app.main").unwrap();
  let ir=ucellc_llvm::emit_ir(&linked).unwrap();
  assert!(ir.contains(
   "define i64 @ucell___ucell_mono___ucell_mod_3_app_4_util__id__i64"
  ));
  assert!(ir.contains(
   "call i64 @ucell___ucell_mono___ucell_mod_3_app_4_util__id__i64"
  ));
  fs::remove_dir_all(root).unwrap();
 }
 #[test]
 fn circular_import_private_symbol_and_ambiguous_import_fail(){
  let root=folder();
  write(&root,"app.a","module app.a; import app.b; pub fn a()->i64{return 1;}");
  write(&root,"app.b","module app.b; import app.a; pub fn b()->i64{return 2;}");
  assert!(load(&root,"app.a").is_err());
  // Functions are public by default now: a plain definition is
  // importable, so only circular and ambiguous imports stay fatal.
  write(&root,"app.b","module app.b; fn secret()->i64{return 2;}");
  write(&root,"app.a","module app.a; import app.b; fn main()->i64{return secret();}");
  assert!(load(&root,"app.a").is_ok());
  write(&root,"app.b","module app.b; pub fn same()->i64{return 2;}");
  write(&root,"app.c","module app.c; pub fn same()->i64{return 3;}");
  write(&root,"app.a",
   "module app.a; import app.b; import app.c; fn main()->i64{return same();}");
  assert!(load(&root,"app.a").is_err());
  fs::remove_dir_all(root).unwrap();
 }
 #[test]
 fn tagged_constructors_are_not_resolved_as_imported_functions(){
  let root=folder();
  write(&root,"app.main",
   "module app.main; fn main()->Option<i64>{return Some(7);}");
  let linked=load(&root,"app.main").unwrap();
  let ir=ucellc_llvm::emit_ir(&linked).unwrap();
  assert!(ir.contains("insertvalue { i8, i64 }"));
  write(&root,"app.main",
   "module app.main; fn Some(v:i64)->Option<i64>{return None();} \
    fn main()->Option<i64>{return Some(7);}");
  assert!(load(&root,"app.main").is_err(),
   "reserved constructors cannot be shadowed by project exports");
  fs::remove_dir_all(root).unwrap();
 }
 #[test]
 fn static_imported_tagged_function_uses_aggregate_llvm_abi(){
  let root=folder();
  write(&root,"app.api",
   "module app.api; \
    pub fn read()->Result<i64,bool>{return Ok(7);} \
    pub fn relay(value:Result<i64,bool>)->Result<i64,bool>{return value;}");
  write(&root,"app.main",
   "module app.main; import app.api; \
    fn main()->Result<i64,bool>{ \
      let incoming:Result<i64,bool>=read(); \
      let saved:Result<i64,bool>=relay(incoming); \
      let n:i64=saved?;return Ok(n+2);}");
  let project=load(&root,"app.main").unwrap();
  let llvm=ucellc_llvm::emit_ir(&project).unwrap();
  assert!(llvm.contains(
   "define { i8, i64 } @ucell___ucell_mod_3_app_3_api__relay({ i8, i64 } %r0)"
  ));
  assert!(llvm.contains(
   "call { i8, i64 } @ucell___ucell_mod_3_app_3_api__relay({ i8, i64 } %r"
  ));
  assert!(llvm.contains("extractvalue { i8, i64 }"));
  fs::remove_dir_all(root).unwrap();
 }
 #[test]
 fn tagged_project_supports_mixed_scalar_return_signatures(){
  let root=folder();
  write(&root,"app.api",
   "module app.api; pub fn twice(x:i64)->i64{return x+x;}");
  write(&root,"app.main",
   "module app.main; import app.api; \
    fn get()->Result<i64,bool>{return Ok(twice(21));} \
    fn main()->Result<i64,bool>{let n:i64=get()?;return Ok(twice(n));}");
  let linked=load(&root,"app.main").unwrap();
  let ir=ucellc_llvm::emit_ir(&linked).unwrap();
  assert!(ir.contains("define i64 @ucell___ucell_mod_3_app_3_api__twice(i64 %r0)"));
  assert!(ir.contains("call i64 @ucell___ucell_mod_3_app_3_api__twice"));
  assert!(ir.contains("define { i8, i64 } @ucell_main()"));
  fs::remove_dir_all(root).unwrap();
 }
 #[test]
 fn entry_must_be_a_concrete_parameterless_native_main(){
  let root=folder();
  write(&root,"app.main","module app.main; fn helper()->i64{return 5;}");
  assert!(load(&root,"app.main").is_err());
  write(&root,"app.main",
   "module app.main; async fn main()->i64{return 0;}");
  assert!(load(&root,"app.main").is_err());
  write(&root,"app.main",
   "module app.main; fn main<T>(a:T)->T{return a;}");
  assert!(load(&root,"app.main").is_err());
  fs::remove_dir_all(root).unwrap();
 }
 #[test]
 fn path_module_mismatch_and_implicit_dependencies_fail(){
  let root=folder();
  write(&root,"app.main","module app.other; fn main()->i64{return 0;}");
  assert!(load(&root,"app.main").is_err());
  write(&root,"app.main","module app.main; fn main()->i64{return app.other.run();}");
  assert!(load(&root,"app.main").is_err());
  fs::remove_dir_all(root).unwrap();
 }
}
