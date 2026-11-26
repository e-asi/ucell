//! Transactional recursive Actor native GuestV1 bridge.
//!
//! .cer Actor Handler bodies are lowered to the existing typed recursive
//! SSA/LLVM compiler with state.field rewritten to private SSA locals
//! and branch-specific state versions captured at each return.
//! The exported C ABI uses pointers to validated byte buffers,
//! never LLVM's private [N x i8] aggregate-by-value convention.
//!
//! The Guest stages and validates each new state field and the reply
//! before publishing a new state record. Recoverable arithmetic errors,
//! unbounded loops, async, source upgrades and external side effects
//! remain unsupported in this initial native execution profile.
use std::collections::{HashMap,HashSet};
use std::fmt::Write as _;
use std::path::Path;
use ucell_schema::{Kind,Value};
use ucellc_parser::{Actor,Program,Item,Expr,Statement,Function,Parameter,MatchArm};
use ucellc_mir::sum_layout::ValueShape;
use ucellc_llvm::nested_llvm;
use super::{CodegenError,GeneratedActor,nested_contract::ActorTypeContract};

type Result<T>=std::result::Result<T,CodegenError>;
fn fail<T>(reason:impl Into<String>)->Result<T>{
 Err(CodegenError(reason.into()))
}
fn shape_rust(shape:&ValueShape)->String{
 match shape{
  ValueShape::Text=>"ValueShape::Text".into(),
  ValueShape::HeapText=>"ValueShape::HeapText".into(),
  ValueShape::Atom=>"ValueShape::Atom".into(),
  ValueShape::Float(kind)=>format!("ValueShape::Float(ucellc_mir::sum_layout::FloatKind::{kind:?})"),
  ValueShape::Wide(kind)=>format!("ValueShape::Wide(ucellc_mir::sum_layout::WideInt::{kind:?})"),
  ValueShape::Char=>"ValueShape::Char".into(),
  ValueShape::Vector(child)=>format!("ValueShape::Vector(Box::new({}))",shape_rust(child)),
  ValueShape::Map(child)=>format!("ValueShape::Map(Box::new({}))",shape_rust(child)),
  ValueShape::Binary=>"ValueShape::Binary".into(),
  ValueShape::Array(child,length)=>format!("ValueShape::Array(Box::new({}),{length})",shape_rust(child)),
  ValueShape::Slice(child)=>format!("ValueShape::Slice(Box::new({}))",shape_rust(child)),
  ValueShape::I64=>"ValueShape::I64".into(),
  ValueShape::U64=>"ValueShape::U64".into(),
  ValueShape::Narrow(kind)=>format!("ValueShape::Narrow(ucellc_mir::sum_layout::NarrowInt::{kind:?})"),
  ValueShape::Bool=>"ValueShape::Bool".into(),
  ValueShape::Option(child)=>format!(
   "ValueShape::Option(Box::new({}))",shape_rust(child)
  ),
  ValueShape::Result(ok,err)=>format!(
   "ValueShape::Result(Box::new({}),Box::new({}))",
   shape_rust(ok),shape_rust(err)
  ),
  ValueShape::Struct{name,fields}=>format!(
   "ValueShape::Struct{{name:{name:?}.into(),fields:vec![{}]}}",
   fields.iter().map(|(name,shape)|format!("({name:?}.into(),{})",shape_rust(shape)))
    .collect::<Vec<_>>().join(",")
  ),
  ValueShape::Enum{name,variants}=>format!(
   "ValueShape::Enum{{name:{name:?}.into(),variants:vec![{}]}}",
   variants.iter().map(|(name,shape)|format!("({name:?}.into(),{})",
    shape.as_ref().map(|shape|format!("Some({})",shape_rust(shape)))
     .unwrap_or_else(||"None".into())))
    .collect::<Vec<_>>().join(",")
  ),
 }
}
fn value_rust(value:&Value)->Result<String>{
 Ok(match value{
  Value::I64(n)=>format!("Value::I64({n}i64)"),
  Value::U64(n)=>format!("Value::U64({n}u64)"),
  Value::Bool(b)=>format!("Value::Bool({b})"),
  Value::Bytes(bytes)=>format!("Value::Bytes(vec!{bytes:?})"),
  _=>return fail("unsupported recursive Actor default carrier"),
 })
}
fn kind_rust(kind:Kind)->Result<&'static str>{
 Ok(match kind{
  Kind::I64=>"Kind::I64",Kind::U64=>"Kind::U64",
  Kind::Bool=>"Kind::Bool",Kind::Bytes=>"Kind::Bytes",
  _=>return fail("Actor recursive Guest supports only scalar/sum schema kinds"),
 })
}
fn check_source_name(name:&str)->Result<()>{
 if name.starts_with("__ucell_actor_")||name=="state"{
  return fail("Actor handler reserves state and __ucell_actor_ local names");
 }
 Ok(())
}
/// In-process Actor cores must not trap the entire Host due to
/// arithmetic overflow/division or monopolize workers in native loops.
/// Once recursive LLVM has recoverable error returns and safe points,
/// these operations can be enabled with a stronger execution contract.
fn guard_pure_handler_expr(expr:&Expr)->Result<()>{
 match expr{
  Expr::MapLiteral(..)|Expr::BinaryLiteral(..)|Expr::Comprehension{..}=>
   fail("Map/Binary/comprehensions are not supported by the Actor carrier ABI"),
  Expr::Array(values)=>{
   for value in values{guard_pure_handler_expr(value)?;}
   fail("recursive Actor does not support array/slice values")
  }
  Expr::Index{base,index}=>{
   guard_pure_handler_expr(base)?;guard_pure_handler_expr(index)?;
   fail("recursive Actor does not support array/string indexing")
  }
  Expr::Slice{base,start,end}=>{
   guard_pure_handler_expr(base)?;
   for bound in start.iter().chain(end){guard_pure_handler_expr(bound)?;}
   fail("recursive Actor does not support array/string slicing")
  }
  Expr::Unary{operand,..}=>guard_pure_handler_expr(operand),
  Expr::Binary{left,right,..}=>{
   guard_pure_handler_expr(left)?;
   guard_pure_handler_expr(right)
  }
  Expr::Call{callee,arguments}=>{
   let Expr::Variable(name)=callee.as_ref() else{
    return fail("recursive Actor indirect calls are unsupported");
   };
   if !matches!(name.as_str(),"Some"|"None"|"Ok"|"Err"){
    return fail("recursive Actor native helper calls require bounded safe-point analysis");
   }
   for arg in arguments{guard_pure_handler_expr(arg)?;}
   Ok(())
  }
  Expr::Group(inner)=>guard_pure_handler_expr(inner),
  Expr::Record{fields,..}=>{
   for (_,value) in fields{guard_pure_handler_expr(value)?;}
   fail("recursive Actor does not support struct/enum values")
  }
  _=>Ok(())
 }
}
fn rewrite_expr(expr:&Expr,fields:&HashMap<String,String>)->Result<Expr>{
 match expr{
  Expr::Case{scrutinee,arms}=>Ok(Expr::Case{
   scrutinee:Box::new(rewrite_expr(scrutinee,fields)?),
   arms:arms.iter().map(|arm|{
    if let ucellc_parser::Pattern::Variant{binding:Some(name),..}=&arm.pattern{check_source_name(name)?;}
    Ok(MatchArm{pattern:arm.pattern.clone(),body:rewrite_body(&arm.body,fields,1)?})
   }).collect::<Result<_>>()?,
  }),
  Expr::MapLiteral(..)|Expr::BinaryLiteral(..)|Expr::Comprehension{..}=>
   fail("Map/Binary/comprehensions are not supported by the Actor carrier ABI"),
  Expr::Array(values)=>{
   for value in values{rewrite_expr(value,fields)?;}
   fail("recursive Actor does not support array/slice values")
  }
  Expr::Index{base,index}=>{
   rewrite_expr(base,fields)?;rewrite_expr(index,fields)?;
   fail("recursive Actor does not support array/string indexing")
  }
  Expr::Slice{base,start,end}=>{
   rewrite_expr(base,fields)?;
   for bound in start.iter().chain(end){rewrite_expr(bound,fields)?;}
   fail("recursive Actor does not support array/string slicing")
  }
  Expr::Field{base,name}=>{
   if !matches!(base.as_ref(),Expr::Variable(owner) if owner=="state"){
    return fail("recursive Actor native profile only supports state.field access");
   }
   let name=fields.get(name).ok_or_else(||
    CodegenError(format!("unknown recursive Actor state field: {name}"))
   )?;
   Ok(Expr::Variable(name.clone()))
  }
  Expr::Variable(name) if name=="state"=>
   fail("Actor state must be accessed through a declared field"),
  Expr::Variable(name) if name.starts_with("__ucell_actor_")=>
   fail("Actor native compiler-generated state local is not a user-visible identifier"),
  Expr::Group(inner)=>Ok(Expr::Group(Box::new(rewrite_expr(inner,fields)?))),
  Expr::Unary{operator,operand}=>Ok(Expr::Unary{
   operator:operator.clone(),operand:Box::new(rewrite_expr(operand,fields)?),
  }),
  Expr::Binary{operator,left,right}=>{
   Ok(Expr::Binary{
    operator:operator.clone(),
    left:Box::new(rewrite_expr(left,fields)?),
    right:Box::new(rewrite_expr(right,fields)?),
   })
  }
  Expr::Call{callee,arguments}=>Ok(Expr::Call{
   callee:Box::new(rewrite_expr(callee,fields)?),
   arguments:arguments.iter().map(|e|rewrite_expr(e,fields))
    .collect::<Result<Vec<_>>>()?,
  }),
  Expr::Record{fields:values,..}=>{
   for (_,value) in values{rewrite_expr(value,fields)?;}
   fail("recursive Actor does not support struct/enum values")
  }
  _=>Ok(expr.clone()),
 }
}
fn rewrite_body(body:&[Statement],fields:&HashMap<String,String>,
 depth:usize)->Result<Vec<Statement>>{
 if depth>32{return fail("recursive Actor handler nesting exceeds 32");}
 body.iter().map(|statement|match statement{
  Statement::Let{name,ty,value}=>{
   check_source_name(name)?;
   guard_pure_handler_expr(value)?;
   Ok(Statement::Let{
    name:name.clone(),ty:ty.clone(),
    value:rewrite_expr(value,fields)?,
   })
  }
  Statement::Return(expr)=>{
   if let Some(expr)=expr{guard_pure_handler_expr(expr)?;}
   Ok(Statement::Return(
    expr.as_ref().map(|v|rewrite_expr(v,fields)).transpose()?
   ))
  },
  Statement::Expr(expr)=>{
   guard_pure_handler_expr(expr)?;
   Ok(Statement::Expr(rewrite_expr(expr,fields)?))
  },
  Statement::Block(inner)=>Ok(Statement::Block(
   rewrite_body(inner,fields,depth+1)?
  )),
  Statement::If{condition,then_body,else_body}=>{
   guard_pure_handler_expr(condition)?;
   Ok(Statement::If{
   condition:rewrite_expr(condition,fields)?,
   then_body:rewrite_body(then_body,fields,depth+1)?,
   else_body:rewrite_body(else_body,fields,depth+1)?,
  })},
  Statement::While{condition,body}=>{
   guard_pure_handler_expr(condition)?;
   Ok(Statement::While{
    condition:rewrite_expr(condition,fields)?,
    body:rewrite_body(body,fields,depth+1)?,
   })
  },
  Statement::For{..}=>fail("for traversal is not supported by recursive Actor handlers"),
  Statement::Match{scrutinee,arms}=>{
   guard_pure_handler_expr(scrutinee)?;
   Ok(Statement::Match{
   scrutinee:rewrite_expr(scrutinee,fields)?,
   arms:arms.iter().map(|arm|{
    if let ucellc_parser::Pattern::Variant{binding:Some(name),..}=&arm.pattern{
     check_source_name(name)?;
    }
    Ok(MatchArm{
     pattern:arm.pattern.clone(),
     body:rewrite_body(&arm.body,fields,depth+1)?,
    })
   }).collect::<Result<Vec<_>>>()?,
  })},
  Statement::Break=>Ok(Statement::Break),
  Statement::Continue=>Ok(Statement::Continue),
 }).collect()
}
fn source_functions(actor:&Actor)->Result<Program>{
 let mut fields=HashMap::new();
 let mut ordered=actor.state.iter().collect::<Vec<_>>();
 ordered.sort_by_key(|field|field.id);
 let mut params=Vec::new();
 for field in ordered{
  let name=format!("__ucell_actor_field_{}",field.name);
  if fields.insert(field.name.clone(),name.clone()).is_some(){
   return fail("duplicate recursive Actor state field name");
  }
  params.push(Parameter{name,ty:field.ty.clone()});
 }
 let mut functions=Vec::new();
 for handler in &actor.handlers{
  if handler.is_async||!handler.type_params.is_empty(){
   return fail("recursive native Actor requires concrete synchronous Handlers");
  }
  let mut names=HashSet::new();
  let mut arguments=params.clone();
  for param in &handler.params{
   check_source_name(&param.name)?;
   if fields.contains_key(&param.name)||!names.insert(&param.name){
    return fail("recursive Handler parameter shadows a state field or another parameter");
   }
   arguments.push(param.clone());
  }
  let name=format!("__ucell_actor_{}_{}",actor.name,handler.name);
  functions.push(Item::Function(Function{
   name,type_params:vec![],type_bounds:vec![],where_clause:vec![],
   is_async:false,public:false,message_id:None,
   params:arguments,output:handler.output.clone(),
   body:rewrite_body(&handler.body,&fields,0)?,
  }));
 }
 if functions.is_empty(){
  return fail("recursive native Actor requires at least one Handler");
 }
 Ok(Program{aliases:Vec::new(),traits:Vec::new(),impls:Vec::new(),module:None,imports:Vec::new(),types:Vec::new(),items:functions,spans:Default::default()})
}
fn llvm_type(shape:&ValueShape)->Result<String>{
 match shape{
  ValueShape::Text|ValueShape::HeapText|ValueShape::Atom|ValueShape::Char|ValueShape::Wide(_)|ValueShape::Float(_)|ValueShape::Vector(_)|ValueShape::Array(_,_)|ValueShape::Slice(_)|ValueShape::Map(_)|ValueShape::Binary=>fail("Actor native ABI does not support float/array/slice/text/owned values"),
  ValueShape::Struct{..}|ValueShape::Enum{..}=>fail("Actor native ABI does not support struct/enum values"),
  ValueShape::I64|ValueShape::U64=>Ok("i64".into()),
  ValueShape::Narrow(kind)=>Ok(format!("i{}",kind.bits())),
  ValueShape::Bool=>Ok("i1".into()),
  ValueShape::Option(_)|ValueShape::Result(_,_)=>{
   let size=shape.layout().map_err(|e|CodegenError(e.0))?.size;
   if size>256{return fail("recursive native aggregate exceeds 256 bytes");}
   Ok(format!("[{size} x i8]"))
  }
 }
}
fn byte_width(shape:&ValueShape)->Result<usize>{
 let size=shape.layout().map_err(|e|CodegenError(e.0))?.size;
 if size>256{return fail("recursive native Actor argument exceeds 256 bytes");}
 Ok(size)
}
/// Export stable platform-C function boundaries using only ptr and i32.
/// All signed/unsigned scalars use canonical little-endian byte buffers.
/// Write one native register to an unaligned, bounded byte buffer.
/// Caller allocates exactly byte_width(shape) bytes and validates it
/// after the native invocation before publishing any actor state.
fn llvm_store_bytes(
 out:&mut String,shape:&ValueShape,source:&str,
 destination:&str,prefix:&str
)->Result<()>{
 match shape{
  ValueShape::Text|ValueShape::HeapText|ValueShape::Atom|ValueShape::Char|ValueShape::Wide(_)|ValueShape::Float(_)|ValueShape::Vector(_)|ValueShape::Array(_,_)|ValueShape::Slice(_)|ValueShape::Map(_)|ValueShape::Binary=>return fail("Actor native ABI does not support float/array/slice/text/owned values"),
  ValueShape::Struct{..}|ValueShape::Enum{..}=>return fail("Actor native ABI does not support struct/enum values"),
  ValueShape::Bool=>{
   writeln!(out,"  %{prefix}_bool = zext i1 {source} to i8").unwrap();
   writeln!(out,"  store i8 %{prefix}_bool, ptr {destination}, align 1").unwrap();
  }
  ValueShape::I64|ValueShape::U64|ValueShape::Narrow(_)=>{
   let width=byte_width(shape)?;let integer=llvm_type(shape)?;
   if width==1{
    writeln!(out,"  store i8 {source}, ptr {destination}, align 1").unwrap();
    return Ok(());
   }
   for byte in 0..width{
    let part=if byte==0{source.to_owned()}else{
     writeln!(out,
      "  %{prefix}_shift{byte} = lshr {integer} {source}, {}",byte*8
     ).unwrap();
     format!("%{prefix}_shift{byte}")
    };
    writeln!(out,
     "  %{prefix}_byte{byte} = trunc {integer} {part} to i8"
    ).unwrap();
    writeln!(out,
     "  %{prefix}_ptr{byte} = getelementptr i8, ptr {destination}, i64 {byte}"
    ).unwrap();
    writeln!(out,
     "  store i8 %{prefix}_byte{byte}, ptr %{prefix}_ptr{byte}, align 1"
    ).unwrap();
   }
  }
  ValueShape::Option(_)|ValueShape::Result(_,_)=>{
   writeln!(out,
    "  store {} {source}, ptr {destination}, align 1",
    llvm_type(shape)?
   ).unwrap();
  }
 }
 Ok(())
}
/// C ABI is pointers + i32 status. A private LLVM aggregate contains
/// the user reply followed by all *new* Actor state field values.
/// The C bridge writes into caller-owned scratch buffers only.
fn llvm_bridge(actor:&str,handler:&str,inputs:&[ValueShape],
 output:Option<&ValueShape>,states:&[ValueShape])->Result<String>{
 let symbol=format!("ucell_actor_{actor}_{handler}_invoke");
 let core=format!("ucell___ucell_actor_{actor}_{handler}");
 let mut args=(0..inputs.len()).map(|i|format!("ptr %in{i}"))
  .collect::<Vec<_>>();
 args.extend((0..states.len()).map(|i|format!("ptr %stateout{i}")));
 args.push("ptr %out".into());
 args.push("ptr %fuel".into());
 let mut s=format!("define i32 @{symbol}({}) {{\nentry:\n",args.join(", "));
 let mut values=Vec::new();
 for (i,shape) in inputs.iter().enumerate(){
  let ty=llvm_type(shape)?;
  let value=format!("%value{i}");
  match shape{
   ValueShape::Text|ValueShape::HeapText|ValueShape::Atom|ValueShape::Char|ValueShape::Wide(_)|ValueShape::Float(_)|ValueShape::Vector(_)|ValueShape::Array(_,_)|ValueShape::Slice(_)|ValueShape::Map(_)|ValueShape::Binary=>return fail("Actor native ABI does not support float/array/slice/text/owned values"),
   ValueShape::Struct{..}|ValueShape::Enum{..}=>return fail("Actor native ABI does not support struct/enum values"),
   ValueShape::Bool=>{
    writeln!(s,"  %bool{i} = load i8, ptr %in{i}, align 1").unwrap();
    writeln!(s,"  %valid{i} = icmp ule i8 %bool{i}, 1").unwrap();
    writeln!(s,"  br i1 %valid{i}, label %good{i}, label %invalid").unwrap();
    writeln!(s,"good{i}:").unwrap();
    writeln!(s,"  {value} = icmp eq i8 %bool{i}, 1").unwrap();
   }
   ValueShape::I64|ValueShape::U64|ValueShape::Narrow(_)=>{
    let width=byte_width(shape)?;
    if width==1{
     writeln!(s,"  {value} = load i8, ptr %in{i}, align 1").unwrap();
     values.push(format!("{ty} {value}"));
     continue;
    }
    let mut accumulator="0".to_string();
    for byte in 0..width{
     writeln!(s,"  %p{i}_{byte} = getelementptr i8, ptr %in{i}, i64 {byte}").unwrap();
     writeln!(s,"  %b{i}_{byte} = load i8, ptr %p{i}_{byte}, align 1").unwrap();
     writeln!(s,"  %w{i}_{byte} = zext i8 %b{i}_{byte} to {ty}").unwrap();
     let part=if byte==0{format!("%w{i}_{byte}")}else{
      writeln!(s,"  %sh{i}_{byte} = shl {ty} %w{i}_{byte}, {}",byte*8).unwrap();
      format!("%sh{i}_{byte}")
     };
     let acc=if byte+1==width{value.clone()}else{format!("%acc{i}_{byte}")};
     writeln!(s,"  {acc} = or {ty} {accumulator}, {part}").unwrap();
     accumulator=acc;
    }
   }
   ValueShape::Option(_)|ValueShape::Result(_,_)=>{
    writeln!(s,"  {value} = load {ty}, ptr %in{i}, align 1").unwrap();
   }
  }
  values.push(format!("{ty} {value}"));
 }
 let mut arguments=values;
 arguments.push("ptr %fuel".into());
 let arglist=arguments.join(", ");
 // All recursive Actor native functions have an outer i1 status,
 // including handlers with no state fields and void business replies.
 let mut results=vec!["i1".to_owned()];
 if let Some(shape)=output{results.push(llvm_type(shape)?);}
 results.extend(states.iter().map(llvm_type).collect::<Result<Vec<_>>>()?);
 let output_ty=format!("{{ {} }}",results.join(", "));
 writeln!(s,"  %result = call {output_ty} @{core}({arglist})").unwrap();
 writeln!(s,"  %native_ok = extractvalue {output_ty} %result, 0").unwrap();
 writeln!(s,"  br i1 %native_ok, label %native_success, label %native_error").unwrap();
 writeln!(s,"native_success:").unwrap();
 let mut index=1usize;
 if let Some(shape)=output{
  writeln!(s,"  %reply = extractvalue {output_ty} %result, {index}").unwrap();
  llvm_store_bytes(&mut s,shape,"%reply","%out","reply")?;
  index+=1;
 }
 for (field,shape) in states.iter().enumerate(){
  writeln!(s,
   "  %next{field} = extractvalue {output_ty} %result, {index}"
  ).unwrap();
  llvm_store_bytes(&mut s,shape,&format!("%next{field}"),
   &format!("%stateout{field}"),&format!("state{field}"))?;
  index+=1;
 }
 s.push_str(
  "  ret i32 0\ninvalid:\n  ret i32 1\nnative_error:\n  ret i32 2\n}\n"
 );
 Ok(s)
}
fn guest_source(
 contract:&ActorTypeContract,actor:&Actor,
 native:&Program
)->Result<String>{
 let mut code=super::GUEST_PREFIX.to_string();
 let id=contract.actor_type_id;
 let version=contract.version;
 writeln!(code,"const STATE_VERSION:u32={version};").unwrap();
 writeln!(code,"const TYPE_ID:u128={id}u128;").unwrap();
 code.push_str("use ucellc_mir::sum_layout::ValueShape;\n");
 code.push_str("use ucellc_actor::nested_contract::{encode_typed,decode_typed};\n");
 code.push_str("fn schema()->Schema{Schema{type_id:TYPE_ID,version:STATE_VERSION,fields:vec![\n");
 for field in &contract.state_schema.fields{
  let default=value_rust(field.default.as_ref().ok_or_else(||
   CodegenError("recursive Actor state field has no default".into())
  )?)?;
  writeln!(code,"Field{{id:{},name:{:?}.into(),kind:{},default:Some({default})}},",
   field.id,field.name,kind_rust(field.kind)?).unwrap();
 }
 code.push_str("]}}\n");
 code.push_str("fn checked_state(state:&Value)->Result<Value,i32>{\n");
 code.push_str("let normalized=schema().materialize(state).map_err(|_|GuestStatus::Invalid as i32)?;\n");
 code.push_str("let Value::Record(fields)=&normalized else{return Err(GuestStatus::Invalid as i32);};\n");
 for field in &contract.state{
  writeln!(code,
   "decode_typed(&{},fields.get(&{}).ok_or(GuestStatus::Invalid as i32)?)\
    .map_err(|_|GuestStatus::Invalid as i32)?;",
   shape_rust(&field.shape),field.id
  ).unwrap();
 }
 code.push_str("Ok(normalized)\n}\n");
 // Provide one stable C pointer signature per Handler and independent
 // native return payload. No compiler-private array ABI leaks to Rust.
 for handler in &contract.handlers{
  let expected=format!("__ucell_actor_{}_{}",actor.name,handler.name);
  let f=native.items.iter().find_map(|item|match item{
   Item::Function(f) if f.name==expected=>Some(f),
   _=>None,
  }).ok_or_else(||CodegenError("native Handler signature not found".into()))?;
  let name=format!("ucell_actor_{}_{}_invoke",actor.name,handler.name);
  let mut ptrs=f.params.iter().enumerate()
   .map(|(i,_)|format!("arg{i}:*const u8")).collect::<Vec<_>>();
  ptrs.extend((0..contract.state.len()).map(|i|
   format!("state_out{i}:*mut u8")
  ));
  ptrs.push("out:*mut u8".into());
  ptrs.push("fuel:*mut u64".into());
  writeln!(code,"extern \"C\" {{ fn {name}({})->i32; }}",ptrs.join(",")).unwrap();
 }
 code.push_str("fn dispatch(state:Value,message:Value)->Result<(Value,Value),i32>{\n");
 code.push_str("let state=checked_state(&state)?;\n");
 code.push_str("let Value::Record(fields)=&state else{return Err(GuestStatus::Invalid as i32);};\n");
 code.push_str("let Value::Record(message)=message else{return Err(GuestStatus::Invalid as i32);};\n");
 code.push_str("let Some(Value::U64(method))=message.get(&0) else{return Err(GuestStatus::Invalid as i32);};\n");
 code.push_str("match *method{\n");
 for handler in &contract.handlers{
  writeln!(code,"{}=>{{",handler.id).unwrap();
  writeln!(code,"if message.len()!={}{{return Err(GuestStatus::Invalid as i32);}}",
   handler.arguments.len()+1).unwrap();
  let mut index=0usize;
  for state_field in &contract.state{
   let shape=shape_rust(&state_field.shape);
   writeln!(code,"let data{index}={shape}.encode(&decode_typed(&{shape},\
    fields.get(&{}).ok_or(GuestStatus::Invalid as i32)?)\
    .map_err(|_|GuestStatus::Invalid as i32)?)\
    .map_err(|_|GuestStatus::Invalid as i32)?;",state_field.id).unwrap();
   index+=1;
  }
  for arg in &handler.arguments{
   let shape=shape_rust(&arg.shape);
   writeln!(code,"let data{index}={shape}.encode(&decode_typed(&{shape},\
    message.get(&{}).ok_or(GuestStatus::Invalid as i32)?)\
    .map_err(|_|GuestStatus::Invalid as i32)?)\
    .map_err(|_|GuestStatus::Invalid as i32)?;",arg.id).unwrap();
   index+=1;
  }
  let output_len=handler.output.as_ref().map(byte_width).transpose()?.unwrap_or(0);
  writeln!(code,"let mut native_out=vec![0u8;{output_len}];").unwrap();
  for (field_index,field) in contract.state.iter().enumerate(){
   writeln!(code,
    "let mut scratch{field_index}=vec![0u8;{}];",
    byte_width(&field.shape)?
   ).unwrap();
  }
  let symbol=format!("ucell_actor_{}_{}_invoke",actor.name,handler.name);
  let mut args=(0..index).map(|i|format!("data{i}.as_ptr()"))
   .collect::<Vec<_>>();
  args.extend((0..contract.state.len()).map(|i|
   format!("scratch{i}.as_mut_ptr()")
  ));
  args.push("native_out.as_mut_ptr()".into());
  // Each Handler gets a fresh bounded execution budget, decremented
  // once on every MIR basic block entry, including loop backedges.
  code.push_str("let mut fuel:u64=16_384;\n");
  args.push("&mut fuel as *mut u64".into());
  writeln!(code,
   "let status=unsafe{{{symbol}({})}};",
   args.join(",")).unwrap();
  code.push_str(
   "if status==1{return Err(GuestStatus::Invalid as i32);}\n    if status!=0{return Err(GuestStatus::Failed as i32);}\n"
  );
  // All native outputs remain scratch values. First check every state
  // field and the reply, THEN produce a new state record for GuestV1
  // to encode together with its reply.
  code.push_str("let mut candidate=fields.clone();\n");
  for (field_index,field) in contract.state.iter().enumerate(){
   let shape=shape_rust(&field.shape);
   writeln!(code,
    "let new{field_index}={shape}.decode(&scratch{field_index})     .map_err(|_|GuestStatus::Invalid as i32)?;"
   ).unwrap();
   writeln!(code,
    "let encoded{field_index}=encode_typed(&{shape},&new{field_index})     .map_err(|_|GuestStatus::Invalid as i32)?;"
   ).unwrap();
   writeln!(code,
    "candidate.insert({},encoded{field_index});",field.id
   ).unwrap();
  }
  match &handler.output{
   Some(shape)=>{
    let shape=shape_rust(shape);
    writeln!(code,
     "let native_value={shape}.decode(&native_out)\
      .map_err(|_|GuestStatus::Invalid as i32)?;"
    ).unwrap();
    writeln!(code,
     "let reply=encode_typed(&{shape},&native_value)\
      .map_err(|_|GuestStatus::Invalid as i32)?;"
    ).unwrap();
   }
   None=>code.push_str("let reply=Value::Null;\n"),
  }
  code.push_str("let next_state=checked_state(&Value::Record(candidate))?;\n");
  code.push_str("Ok((next_state,reply))\n}\n");
 }
 code.push_str("_=>Err(GuestStatus::Invalid as i32),\n}\n}\n");
 // Reuse the battle-tested GuestV1 buffer/overlap handling but replace
 // generic additive migration with strict typed state validation.
 let original=super::GUEST_SUFFIX;
 let marker="if target.validate(&migrated).is_err(){return GuestStatus::Invalid as i32;}";
 if !original.contains(marker){
  return fail("existing GuestV1 migration template changed unexpectedly");
 }
 let replacement="if target.validate(&migrated).is_err()||\
  checked_state(&migrated).is_err(){return GuestStatus::Invalid as i32;}";
 code.push_str(&original.replace(marker,replacement));
 Ok(code)
}
/// Reuse the exact same Handler rewrite/type contract as native LLVM
/// generation for the stackless MIR continuation executor. This does
/// not emit a native image. Each returned function is recoverable and
/// carries state captures in sorted stable state-field ID order.
pub fn lower_actor_plan(
 program:&Program,actor_name:&str,version:u32
)->Result<(ActorTypeContract,Vec<ucellc_mir::nested::Function>)>{
 // Migration callbacks are executed by the release host, outside the
 // native Handler ABI. Build the dispatch plan from the Handler-only AST.
 let mut executable=program.clone();
 for item in &mut executable.items{if let Item::Actor(actor)=item{
  if actor.name==actor_name&&actor.upgrades.iter().any(|hook|hook.to!=version){
   return fail("code_change target must match the native Actor schema version");
  }
  actor.upgrades.clear();
 }}
 let contract=ActorTypeContract::compile(&executable,actor_name,version)?;
 let actor=program.items.iter().find_map(|item|match item{
  Item::Actor(actor) if actor.name==actor_name=>Some(actor),_=>None,
 }).ok_or_else(||CodegenError("Actor declaration missing".into()))?;
 if contract.state.len()>64||contract.handlers.len()>128||
   contract.handlers.iter().any(|handler|
    contract.state.len()+handler.arguments.len()>128
   ){
  return fail("resumable Actor exceeds supported native schema budgets");
 }
 let native=source_functions(actor)?;
 let names=contract.state.iter().map(|field|
  format!("__ucell_actor_field_{}",field.name)
 ).collect::<Vec<_>>();
 let captures=contract.handlers.iter().map(|handler|(
  format!("__ucell_actor_{}_{}",actor_name,handler.name),
  names.clone()
 )).collect::<HashMap<_,_>>();
 let functions=ucellc_mir::nested::lower_with_captures(&native,&captures)
  .map_err(|e|CodegenError(e.0))?;
 Ok((contract,functions))
}
pub struct NestedActorLibrary{
 pub generated:GeneratedActor,
 pub llvm_ir:String,
 pub build_script:String,
 pub directory:Vec<u8>,
 pub directory_hash:[u8;32],
}
/// Generate a GuestV1 library with one native execution per synchronous
/// Handler, returning its typed reply and all state SSA versions.
/// Guest staging rejects malformed output before local state publication.
 /// Nonrecoverable arithmetic/async/loop paths remain unavailable.
pub fn generate(
 program:&Program,actor_name:&str,version:u32,root:&Path
)->Result<NestedActorLibrary>{
 let contract=ActorTypeContract::compile(program,actor_name,version)?;
 // An Actor can declare thousands of schema fields, but a native
 // pointer-call convention cannot safely materialize thousands of
 // LLVM arguments for each message. Keep this first profile bounded.
 if contract.state.len()>64||contract.handlers.len()>128||
    contract.handlers.iter().any(|handler|
     handler.arguments.len()+contract.state.len()>128
    ){
  return fail("native recursive Actor exceeds 64 state fields, 128 handlers or 128 inputs");
 }
 let actor=program.items.iter().find_map(|item|match item{
  Item::Actor(actor) if actor.name==actor_name=>Some(actor),
  _=>None
 }).ok_or_else(||CodegenError("Actor declaration missing".into()))?;
 if actor.name.starts_with("__ucell_actor_"){
  return fail("reserved recursive Actor compiler symbol prefix");
 }
 let native=source_functions(actor)?;
 let mut captures=HashMap::new();
 let ordered=contract.state.iter().map(|field|
  format!("__ucell_actor_field_{}",field.name)
 ).collect::<Vec<_>>();
 for handler in &contract.handlers{
  captures.insert(format!("__ucell_actor_{}_{}",actor.name,handler.name),
   ordered.clone());
 }
 let llvm_ir=nested_llvm::emit_library_ir_captured(&native,&captures)
  .map_err(|e|CodegenError(format!("native recursive Handler LLVM: {}",e.0)))?;
 let mut bridges=String::new();
 for handler in &contract.handlers{
  let args=contract.state.iter().map(|f|f.shape.clone())
   .chain(handler.arguments.iter().map(|f|f.shape.clone()))
   .collect::<Vec<_>>();
  bridges.push_str(&llvm_bridge(&actor.name,&handler.name,
   &args,handler.output.as_ref(),
   &contract.state.iter().map(|field|field.shape.clone()).collect::<Vec<_>>())?);
 }
 // Backend emits a private LLVM module with intrinsic declarations.
 // The pointer-only bridge uses the generated internal functions.
 let llvm_ir=llvm_ir+&bridges;
 let source=guest_source(&contract,actor,&native)?;
 let abi=root.join("src/ucell-abi").to_string_lossy().to_string();
 let schema=root.join("src/ucell-schema").to_string_lossy().to_string();
 let mir=root.join("src/ucellc-mir").to_string_lossy().to_string();
 let actor_crate=root.join("src/ucellc-actor").to_string_lossy().to_string();
 let cargo_toml=format!(
  "[package]\nname = {:?}\nversion = \"0.0.1\"\nedition = \"2021\"\n\
   build = \"build.rs\"\n\n[lib]\ncrate-type = [\"cdylib\"]\n\n[workspace]\n\n\
   [dependencies]\nucell-abi = {{ path = {abi:?} }}\n\
   ucell-schema = {{ path = {schema:?} }}\n\
   ucellc-mir = {{ path = {mir:?} }}\n\
   ucellc-actor = {{ path = {actor_crate:?} }}\n",
  format!("ucell_actor_nested_{}",actor.name.to_ascii_lowercase())
 );
 let build_script=r###"
use std::{env,path::PathBuf,process::Command};
fn main(){
 println!("cargo:rerun-if-changed=actor.ll");
 println!("cargo:rerun-if-env-changed=UCELL_CLANG");
 let root=PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("manifest"));
 let out=PathBuf::from(env::var_os("OUT_DIR").expect("output"));
 let target=env::var("TARGET").expect("target");
 let object=out.join(if target.contains("-windows-"){"actor.obj"}else{"actor.o"});
 let clang=env::var("UCELL_CLANG").unwrap_or_else(|_|"clang".into());
 let mut command=Command::new(&clang);
 command.arg(format!("--target={target}")).arg("-O2");
 if !target.contains("-windows-"){command.arg("-fPIC");}
 let status=command.arg("-c").arg("-x").arg("ir")
  .arg(root.join("actor.ll")).arg("-o").arg(&object)
  .status().unwrap_or_else(|e|panic!("cannot launch clang {clang}: {e}"));
 if !status.success(){panic!("recursive Actor LLVM compilation failed: {status}");}
 println!("cargo:rustc-link-arg-cdylib={}",object.display());
}
"###.to_string();
 let message_catalog=contract.catalog_bytes()?;
 let initial_state=contract.initial_state_bytes()?;
 let schema_description=format!(
  "actor={actor_name}\ntype_id={}\nversion={version}\n\
   profile=nested-readonly-native\n\
   type_directory_sha256={}\n",
  contract.actor_type_id,
  contract.directory_hash.iter().map(|b|format!("{b:02x}")).collect::<String>()
 );
 let generated=GeneratedActor{
  source,cargo_toml,initial_state,message_catalog,
  schema:contract.state_schema,
  schema_description,
 };
 Ok(NestedActorLibrary{
  generated,llvm_ir,build_script,
  directory:contract.directory,
  directory_hash:contract.directory_hash,
 })
}

#[cfg(test)]
mod tests{
 use super::*;
 use ucellc_parser::parse;
 fn fixture()->Program{
  parse(r#"
   module game.actor;
   actor Inbox {
    state {
     last:Option<Result<u64,bool>>=Some(Ok(18446744073709551615))
     active:bool=true
    }
    on Read()->Option<Result<u64,bool>> {
     return state.last;
    }
    on Echo(input:Option<Result<u64,bool>>)
      ->Option<Result<u64,bool>> {
     return input;
    }
    on Enabled(flag:bool)->bool {
     return flag andalso state.active;
    }
   }
  "#).unwrap()
 }
 #[test]
 fn native_actor_compiles_readonly_recursive_handler_as_one_guest_code_image(){
  let program=fixture();
  let built=generate(&program,"Inbox",4,Path::new("/tmp/ucell")).unwrap();
  let contract=ActorTypeContract::compile(&program,"Inbox",4).unwrap();
  assert_eq!(built.generated.initial_state,contract.initial_state_bytes().unwrap());
  assert_eq!(built.generated.message_catalog,contract.catalog_bytes().unwrap());
  assert_eq!(built.directory,contract.directory);
  assert_eq!(built.directory_hash,contract.directory_hash);
  assert_eq!(built.generated.schema,contract.state_schema);
  assert!(built.generated.source.contains("ucell_guest_v1"));
  assert!(built.generated.source.contains("checked_state(&state)"));
  assert!(built.generated.source.contains("decode_typed("));
  assert!(!built.generated.source.contains("return Ok(Value::Null)"));
  assert!(built.generated.source.contains(
   "extern \"C\" { fn ucell_actor_Inbox_Echo_invoke("
  ));
  assert!(built.generated.source.contains("if status!=0"));
  assert!(built.generated.source.contains("let mut fuel:u64=16_384"));
  assert!(built.generated.source.contains("&mut fuel as *mut u64"));
  assert!(built.generated.source.contains("checked_state(&migrated)"));
  assert!(built.llvm_ir.contains(
   "define { i1, [24 x i8], [24 x i8], i1 } @ucell___ucell_actor_Inbox_Read("
  ),"{}",built.llvm_ir);
  assert!(built.llvm_ir.contains(
   "define i32 @ucell_actor_Inbox_Read_invoke("
  ));
  assert!(built.llvm_ir.contains(
   "define i32 @ucell_actor_Inbox_Echo_invoke(ptr %in0, ptr %in1, ptr %in2, ptr %stateout0, ptr %stateout1, ptr %out, ptr %fuel)"
  ));
  assert!(built.llvm_ir.contains(
   "define i32 @ucell_actor_Inbox_Enabled_invoke("
  ));
  assert!(built.llvm_ir.contains(
   "load [24 x i8], ptr %in0, align 1"
  ));
  assert!(built.llvm_ir.contains(
   "store [24 x i8] %reply, ptr %out, align 1"
  ));
  assert!(built.llvm_ir.contains(
   "store [24 x i8] %next0, ptr %stateout0, align 1"
  ));
  assert!(built.generated.source.contains("let mut candidate=fields.clone()"));
  assert!(built.generated.source.contains("let next_state=checked_state("));
  assert!(built.llvm_ir.contains("icmp ule i8 %bool"));
  assert!(built.llvm_ir.contains("ret i32 1"));
  assert!(!built.llvm_ir.contains("define i32 @main()"));
  assert!(built.generated.cargo_toml.contains("ucellc-actor"));
  assert!(built.generated.cargo_toml.contains("build = \"build.rs\""));
  assert!(built.build_script.contains("cargo:rustc-link-arg-cdylib"));
 }
 #[test]
 fn recursive_native_handlers_retain_tagged_match_and_reply_type(){
  let program=parse(r#"
   actor Echo {
    state { fallback:Option<Result<u64,bool>>=None() }
    on Filter(input:Option<Result<u64,bool>>)
      ->Option<Result<u64,bool>>{
     case input of
      Some(inner) -> begin
       case inner of
        Ok(number) -> begin return Some(Ok(number)); end;
        Err(reason) -> begin return Some(Err(reason)); end
       end
      end;
      None -> begin return state.fallback; end
     end
    }
   }
  "#).unwrap();
  let result=generate(&program,"Echo",1,Path::new("/tmp/ucell")).unwrap();
  assert!(result.llvm_ir.contains("extractvalue [24 x i8]"));
  assert!(result.llvm_ir.contains("extractvalue [16 x i8]"));
  assert!(!result.llvm_ir.contains("call void @llvm.trap()"));
  assert!(result.llvm_ir.contains("actor_failure:"));
  assert!(result.llvm_ir.contains("ret { i1, [24 x i8], [24 x i8] } zeroinitializer"));
  assert!(result.generated.source.contains("ValueShape::Option("));
  assert!(result.generated.source.contains("let reply=encode_typed("));
 }
 #[test]
 fn actor_ffi_bridge_keeps_full_unsigned_bits_and_exact_bool_byte(){
  let bytes=llvm_bridge("X","Read",&[
   ValueShape::U64,ValueShape::Bool
  ],Some(&ValueShape::U64),&[]).unwrap();
  assert!(bytes.contains("load i8, ptr %p0_7, align 1"));
  assert!(bytes.contains("shl i64 %w0_7, 56"));
  assert!(bytes.contains("lshr i64 %reply, 56"));
  assert!(bytes.contains("%valid1 = icmp ule i8 %bool1, 1"));
  assert!(bytes.contains("br i1 %valid1, label %good1, label %invalid"));
  assert!(!bytes.contains("load i64, ptr %in0"));
  assert!(!bytes.contains("store i64 %reply"));
  let output=llvm_bridge("X","Ok",&[ValueShape::U64],
   Some(&ValueShape::Bool),&[]).unwrap();
  assert!(output.contains("zext i1 %reply to i8"));
 }
 #[test]
 fn noncooperative_native_work_is_rejected_without_partial_commit(){
  for source in [
   r#"actor Bad{state{x:Option<u64>=None()}
      on Unsafe(input:u64)->u64{
       return __ucell_actor_field_x;
      }}"#,

   r#"actor Bad{state{x:Option<u64>=None()}
      on Call()->Option<u64>{
       return helper();
      }}"#,
   r#"actor Bad{state{x:Option<u64>=None()}
      async on Work()->Option<u64>{return state.x;}}"#,
  ]{
   let ast=parse(source).unwrap();
   assert!(generate(&ast,"Bad",1,Path::new("/tmp/ucell")).is_err(),
    "{source}");
  }
 }
 #[test]
 fn checked_arithmetic_and_budgeted_loop_compile_without_process_traps(){
  let ast=parse(r#"
   actor Counter{
    state{
     count:u64=0
     last:Option<Result<u64,bool>>=None()
    }
    on Advance(limit:u64)->Option<Result<u64,bool>>{
     while state.count<limit{
      state.count+=1;
      if state.count==3 -> begin continue; end end
      state.last=Some(Ok(state.count*2));
      if state.count==9 -> begin break; end end
     }
     return state.last;
    }
    on Divide(divisor:u64)->Option<Result<u64,bool>>{
     state.count=state.count/divisor;
     return Some(Ok(state.count));
    }
   }
  "#).unwrap();
  let built=generate(&ast,"Counter",1,Path::new("/tmp")).unwrap();
  assert!(built.llvm_ir.contains("@llvm.uadd.with.overflow.i64"),"{}",built.llvm_ir);
  assert!(built.llvm_ir.contains("@llvm.umul.with.overflow.i64"),"{}",built.llvm_ir);
  assert!(built.llvm_ir.contains("udiv i64"),"{}",built.llvm_ir);
  assert!(built.llvm_ir.contains("icmp ne i64"),"{}",built.llvm_ir);
  assert!(built.llvm_ir.contains("label %actor_failure"),"{}",built.llvm_ir);
  assert!(built.llvm_ir.contains("load i64, ptr %fuel, align 8"),"{}",built.llvm_ir);
  assert!(!built.llvm_ir.contains("call void @llvm.trap()"),"{}",built.llvm_ir);
  assert!(built.llvm_ir.contains("native_error:"));
  assert!(built.llvm_ir.contains("ret i32 2"));
  assert!(built.generated.source.contains("let mut fuel:u64=16_384"));
  assert!(built.generated.source.contains("&mut fuel as *mut u64"));
  assert!(built.generated.source.contains("if status==1"));
  assert!(built.generated.source.contains("if status!=0"));
  assert!(built.generated.source.contains("let mut candidate=fields.clone()"));
 }
 #[test]
 fn actor_without_state_still_uses_recoverable_native_status(){
  let ast=parse(
   "actor Ping{state{} on Check(flag:bool)->bool{return flag;}}"
  ).unwrap();
  let built=generate(&ast,"Ping",1,Path::new("/tmp")).unwrap();
  assert!(built.llvm_ir.contains(
   "define { i1, i1 } @ucell___ucell_actor_Ping_Check(i1 %r0, ptr %fuel)"
  ),"{}",built.llvm_ir);
  assert!(built.llvm_ir.contains(
   "define i32 @ucell_actor_Ping_Check_invoke(ptr %in0, ptr %out, ptr %fuel)"
  ),"{}",built.llvm_ir);
  assert!(built.generated.source.contains("let next_state=checked_state("));
 }
 #[test]
 fn state_updates_and_reply_are_captured_from_one_execution(){
  let ast=parse(r#"
   actor Inbox{
    state{
     current:Option<Result<u64,bool>>=None()
     flag:bool=false
    }
    on Save(next:Option<Result<u64,bool>>,enabled:bool)
     ->Option<Result<u64,bool>>{
     state.current=next;
     if enabled -> begin
      state.flag=true;
      return state.current;
      end; _ -> begin
      state.flag=false;
      return Some(Err(false));
      end end
    }
   }
  "#).unwrap();
  let built=generate(&ast,"Inbox",3,Path::new("/tmp")).unwrap();
  assert!(built.llvm_ir.contains(
   "define { i1, [24 x i8], [24 x i8], i1 } @ucell___ucell_actor_Inbox_Save("
  ));
  assert!(built.llvm_ir.contains("insertvalue { i1, [24 x i8], [24 x i8], i1 }"));
  assert!(built.llvm_ir.contains("extractvalue { i1, [24 x i8], [24 x i8], i1 } %result, 1"));
  assert!(built.llvm_ir.contains("extractvalue { i1, [24 x i8], [24 x i8], i1 } %result, 2"));
  assert!(built.llvm_ir.contains("extractvalue { i1, [24 x i8], [24 x i8], i1 } %result, 3"));
  assert!(built.generated.source.contains("scratch0.as_mut_ptr()"));
  assert!(built.generated.source.contains("scratch1.as_mut_ptr()"));
  assert!(built.generated.source.contains("candidate.insert(1,encoded0)"));
  assert!(built.generated.source.contains("candidate.insert(2,encoded1)"));
  assert!(built.generated.source.contains("let next_state=checked_state("));
  assert!(built.generated.source.contains("Ok((next_state,reply))"));
 }
 #[test]
 fn unit_handler_can_write_state_without_fabricating_reply_payload(){
  let ast=parse(r#"
   actor Flag {
    state{enabled:bool=false}
    on Set(value:bool){
     state.enabled=value;
     return;
    }
   }
  "#).unwrap();
  let output=generate(&ast,"Flag",1,Path::new("/tmp")).unwrap();
  assert!(output.llvm_ir.contains(
   "define { i1, i1 } @ucell___ucell_actor_Flag_Set(i1 %r0, i1 %r1, ptr %fuel)"
  ),"{}",output.llvm_ir);
  assert!(output.llvm_ir.contains(
   "extractvalue { i1, i1 } %result, 1"
  ));
  assert!(output.generated.source.contains("let reply=Value::Null"));
  assert!(output.generated.source.contains("scratch0.as_mut_ptr()"));
  assert!(output.generated.source.contains("candidate.insert(1,encoded0)"));
 }
 #[test]
 fn native_actor_detects_mismatched_return_and_invalid_state_field(){
  for source in [
   r#"actor X{state{last:Option<u64>=None()}
     on Reply(v:Option<u64>)->Option<Result<u64,bool>>{
      return v;
     }}"#,
   r#"actor X{state{last:Option<u64>=None()}
     on Reply()->Option<u64>{return state.missing;}}"#,
  ]{
   assert!(generate(&parse(source).unwrap(),"X",1,Path::new("/tmp"))
    .is_err(),"{source}");
  }
 }
}
