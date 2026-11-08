//! Offline, closed-world multi-file .cer scalar-module linker.
//!
//! A module `game.math` maps to ROOT/game/math.cer; imports must be
//! declared and DAG-acyclic. No network, package registry, dynamic
//! loading or implicit filesystem search. Linker rewrites every
//! cross-module function call to an unambiguous LLVM-safe symbol,
//! respecting explicit `pub` visibility, before HIR/MIR/LLVM.
//!
//! Current profile deliberately rejects Actor items and module
//! aggregates. Hot-upgrade ABI/module-version compatibility is
//! a separate later milestone.
use std::collections::{HashMap,HashSet};
use std::fs;
use std::path::{Path,PathBuf};
use ucellc_parser::{Program,Item,Function,Statement,Expr,MatchArm};

#[derive(Clone,Debug,PartialEq,Eq)]
pub struct Error(pub String);
type Result<T>=std::result::Result<T,Error>;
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
  if parsed.items.iter().any(|item|matches!(item,Item::Actor(_))){
   return fail(format!(
    "module {module} contains Actor; Actor cross-module ABI not implemented"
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
fn mangle(module:&str,function:&str,entry:&str)->Result<String>{
 if !valid_segment(function){return fail("module function needs ASCII LLVM-safe name");}
 if module==entry&&function=="main"{return Ok("main".into());}
 // Reversible LENGTH-prefixed segments avoid ambiguous mangling:
 // app.math vs app__math must never map to the same ABI symbol.
 let mut encoded=String::new();
 for segment in module.split('.'){
  encoded.push_str(&segment.len().to_string());
  encoded.push('_');
  encoded.push_str(segment);
  encoded.push('_');
 }
 Ok(format!("__ucell_mod_{encoded}_{function}"))
}
fn resolve(
 module:&Module,entry:&str,exports:&Exports,
 name:&[String]
)->Result<String>{
 if name.is_empty(){return fail("empty function reference");}
 if name.len()==1{
  let function=&name[0];
  // These four are type-directed built-in tagged constructors, NOT
  // user functions or imported module symbols. Keep their exact
  // spelling for HIR and tagged native MIR after module linking.
  if matches!(function.as_str(),"Some"|"None"|"Ok"|"Err"){
   return Ok(function.clone());
  }
  if let Some(found)=exports.get(&module.name)
   .and_then(|table|table.get(function)){
   return Ok(found.symbol.clone());
  }
  let mut matched=None;
  for imported in &module.program.imports{
   if let Some(candidate)=exports.get(imported)
    .and_then(|table|table.get(function)){
    if !candidate.public{
     return fail(format!(
      "private function {imported}.{function} is not importable"
     ));
    }
    if matched.replace(candidate.symbol.clone()).is_some(){
     return fail(format!("ambiguous imported function: {function}"));
    }
   }
  }
  if let Some(name)=matched{return Ok(name);}
  if matches!(function.as_str(),"print"|"assert"){
   return Ok(function.clone());
  }
  return fail(format!(
   "unresolved function {function} in module {}",
   module.name
  ));
 }
 let function=name.last().expect("checked");
 let qualified=name[..name.len()-1].join(".");
 if qualified!=module.name&&!module.program.imports.contains(&qualified){
  return fail(format!(
   "module {} did not import {qualified}",module.name
  ));
 }
 let found=exports.get(&qualified).and_then(|table|table.get(function))
  .ok_or_else(||Error(format!("unknown qualified function {qualified}.{function}")))?;
 if qualified!=module.name&&!found.public{
  return fail(format!("private function {qualified}.{function}"));
 }
 // Only the requested project's root module has an unmangled main.
 let _=entry;
 Ok(found.symbol.clone())
}
fn segments(expr:&Expr)->Option<Vec<String>>{
 match expr{
  Expr::Variable(name)=>Some(vec![name.clone()]),
  Expr::Field{base,name}=>{
   let mut out=segments(base)?;
   out.push(name.clone());
   Some(out)
  }
  _=>None,
 }
}
fn rewrite_expr(expr:&Expr,module:&Module,entry:&str,
 exports:&Exports)->Result<Expr>{
 Ok(match expr{
  Expr::Call{callee,arguments}=>{
   let name=segments(callee).ok_or_else(||
    Error("module profile rejects indirect function call".into())
   )?;
   let symbol=resolve(module,entry,exports,&name)?;
   let arguments=arguments.iter().map(|argument|
    rewrite_expr(argument,module,entry,exports)
   ).collect::<Result<Vec<_>>>()?;
   Expr::Call{
    callee:Box::new(Expr::Variable(symbol)),arguments
   }
  }
  Expr::Binary{operator,left,right}=>Expr::Binary{
   operator:operator.clone(),
   left:Box::new(rewrite_expr(left,module,entry,exports)?),
   right:Box::new(rewrite_expr(right,module,entry,exports)?)
  },
  Expr::Unary{operator,operand}=>Expr::Unary{
   operator:operator.clone(),
   operand:Box::new(rewrite_expr(operand,module,entry,exports)?)
  },
  Expr::Group(inner)=>Expr::Group(Box::new(
   rewrite_expr(inner,module,entry,exports)?
  )),
  Expr::Field{..}=>return fail(
   "standalone field access requires aggregate MIR; only qualified calls supported"
  ),
  other=>other.clone(),
 })
}
fn rewrite_body(body:&[Statement],module:&Module,entry:&str,
 exports:&Exports)->Result<Vec<Statement>>{
 body.iter().map(|stmt|Ok(match stmt{
  Statement::Let{name,ty,value}=>Statement::Let{
   name:name.clone(),ty:ty.clone(),
   value:rewrite_expr(value,module,entry,exports)?
  },
  Statement::Return(value)=>Statement::Return(
   value.as_ref().map(|value|rewrite_expr(value,module,entry,exports))
    .transpose()?
  ),
  Statement::Expr(expr)=>Statement::Expr(
   rewrite_expr(expr,module,entry,exports)?
  ),
  Statement::Block(inner)=>Statement::Block(
   rewrite_body(inner,module,entry,exports)?
  ),
  Statement::If{condition,then_body,else_body}=>Statement::If{
   condition:rewrite_expr(condition,module,entry,exports)?,
   then_body:rewrite_body(then_body,module,entry,exports)?,
   else_body:rewrite_body(else_body,module,entry,exports)?,
  },
  Statement::While{condition,body}=>Statement::While{
   condition:rewrite_expr(condition,module,entry,exports)?,
   body:rewrite_body(body,module,entry,exports)?,
  },
  Statement::Break=>Statement::Break,
  Statement::Continue=>Statement::Continue,
  Statement::Match{scrutinee,arms}=>Statement::Match{
   scrutinee:rewrite_expr(scrutinee,module,entry,exports)?,
   arms:arms.iter().map(|arm|Ok(MatchArm{
    pattern:arm.pattern.clone(),
    body:rewrite_body(&arm.body,module,entry,exports)?
   })).collect::<Result<Vec<_>>>()?,
  },
 })).collect()
}
/// Link a closed-world project rooted at a directory and entry
/// module. The output has one scalar module with globally unique
/// functions; generic templates retain their T parameters for the
/// subsequent monomorphization pass.
fn scalar_signature(ty:&ucellc_parser::Type)->bool{
 ty.arguments.is_empty()&&
 matches!(ty.name.as_str(),"i64"|"u64"|"bool")
}
fn shallow_tagged(ty:&ucellc_parser::Type)->bool{
 match (ty.name.as_str(),ty.arguments.as_slice()){
  ("Option",[inner])=>scalar_signature(inner),
  ("Result",[ok,err])=>scalar_signature(ok)&&scalar_signature(err),
  _=>false,
 }
}
/// One typed internal LLVM backend per linked image. Its function
/// signatures may mix scalar and shallow tagged values, but remain
/// strictly synchronous and use concrete non-generic parameters.
fn check_native_profile(modules:&[Module])->Result<bool>{
 let mut tagged=false;
 for module in modules{
  for item in &module.program.items{
   let Item::Function(function)=item else{unreachable!()};
   if function.is_async{
    return fail("static native project does not support async function ABI");
   }
   tagged|=function.output.as_ref().is_some_and(|ty|
    matches!(ty.name.as_str(),"Option"|"Result")
   )||function.params.iter().any(|p|
    matches!(p.ty.name.as_str(),"Option"|"Result")
   );
  }
 }
 if tagged{
  for module in modules{
   for item in &module.program.items{
    let Item::Function(function)=item else{unreachable!()};
    if !function.type_params.is_empty(){
     return fail("tagged cross-module generic specialization is not implemented");
    }
    if !function.output.as_ref().is_some_and(|ty|
      shallow_tagged(ty)||scalar_signature(ty)){
     return fail("mixed tagged project needs concrete scalar/tagged returns");
    }
    if function.params.iter().any(|p|
     !scalar_signature(&p.ty)&&!shallow_tagged(&p.ty)
    ){
     return fail("tagged project argument is not shallow scalar/sum");
    }
   }
  }
 }
 Ok(tagged)
}
pub fn load(root:&Path,entry:&str)->Result<Program>{
 if !valid_module(entry){return fail("invalid root module");}
 let root=root.canonicalize().map_err(|e|
  Error(format!("cannot canonicalize project root: {e}"))
 )?;
 if !root.is_dir(){return fail("project root must be a directory");}
 let mut loader=Loader{
  root,visiting:HashSet::new(),loaded:HashSet::new(),
  modules:Vec::new()
 };
 loader.visit(entry)?;
 let tagged=check_native_profile(&loader.modules)?;
 // This build profile produces an executable. The designated entry
 // module, not a dependency, MUST own an ordinary native main.
 let root_module=loader.modules.last().ok_or_else(||
  Error("empty module project".into())
 )?;
 let entry_main=root_module.program.items.iter().find_map(|item|
  match item{Item::Function(f) if f.name=="main"=>Some(f),_=>None}
 ).ok_or_else(||Error(format!(
  "entry module {entry} does not define fn main"
 )))?;
 let correct_return=if tagged{
  entry_main.output.as_ref().is_some_and(|ty|
   shallow_tagged(ty)||scalar_signature(ty))
 }else{
  entry_main.output.as_ref().is_none_or(scalar_signature)
 };
 if entry_main.is_async||!entry_main.type_params.is_empty()||
    !entry_main.params.is_empty()||!correct_return{
  return fail("project main must be parameterless, synchronous, non-generic and match its native return ABI");
 }
 let mut exports=Exports::new();
 let mut symbols=HashSet::new();
 for module in &loader.modules{
  let mut table=HashMap::new();
  for item in &module.program.items{
   let Item::Function(function)=item else{unreachable!()};
   if function.name.starts_with("__ucell_mod_"){
    return fail("module function uses reserved linker prefix");
   }
   if matches!(function.name.as_str(),"Some"|"None"|"Ok"|"Err"){
    return fail("tagged variant constructors are reserved compiler names");
   }
   if table.contains_key(&function.name){
    return fail(format!("duplicate function in {}",module.name));
   }
   let symbol=mangle(&module.name,&function.name,entry)?;
   if !symbols.insert(symbol.clone()){
    return fail("two different module functions map to same LLVM symbol");
   }
   table.insert(function.name.clone(),
    Export{symbol,public:function.public}
   );
  }
  exports.insert(module.name.clone(),table);
 }
 let mut items=Vec::new();
 for module in &loader.modules{
  for item in &module.program.items{
   let Item::Function(function)=item else{unreachable!()};
   let mut emitted:Function=function.clone();
   emitted.name=exports.get(&module.name)
    .and_then(|table|table.get(&function.name))
    .expect("recorded module function")
    .symbol.clone();
   emitted.body=rewrite_body(&function.body,module,entry,&exports)?;
   items.push(Item::Function(emitted));
  }
 }
 // Resolver completes and erases imports BEFORE HIR and MIR.
 Ok(Program{module:Some(entry.into()),imports:Vec::new(),items})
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
