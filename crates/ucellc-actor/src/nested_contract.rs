//! Actor recursive type contract: .cer declarations -> exact canonical
//! state and wire argument payloads. This module deliberately does NOT
//! compile nested Actor Handler bodies or change the scalar GuestV1 ABI.
//! WireRegistry still owns the envelope and versioned message routing;
//! tagged Bytes carry their own structural identity and canonical bytes.
//! No raw pointers or cross-CodeImage native aggregate bytes are exposed.
use std::collections::{BTreeMap,HashSet};
use sha2::{Sha256,Digest};
use ucell_schema::{Field,Kind,Schema,Value as WireValue};
use ucell_wire::{MessageCatalog,MessageDescriptor,WireEnvelope,WireRegistry};
use ucellc_parser::{Actor,Program,Item,Type,Expr};
use ucellc_mir::sum_layout::{self,ValueShape,Value as InlineValue};
use super::{CodegenError,Result};

const MAGIC:&[u8;8]=b"UCELSUM1";
const MAX_TYPED_BYTES:usize=8192;
fn error(message:impl Into<String>)->CodegenError{CodegenError(message.into())}
fn type_shape(ty:&Type)->Result<ValueShape>{
 ValueShape::parse(ty).map_err(|e|error(format!("Actor recursive field type: {}",e.0)))
}
fn kind(shape:&ValueShape)->Kind{
 match shape{
  ValueShape::I64=>Kind::I64,ValueShape::U64=>Kind::U64,
  ValueShape::Bool=>Kind::Bool,
  ValueShape::Option(_)|ValueShape::Result(_,_)=>Kind::Bytes,
 }
}
fn scoped_name(name:&str)->Result<()>{
 if name.is_empty()||
    !name.as_bytes()[0].is_ascii_alphabetic()&&name.as_bytes()[0]!=b'_'||
    !name.bytes().all(|c|c.is_ascii_alphanumeric()||c==b'_'){
  return Err(error(format!("invalid Actor contract symbol: {name}")));
 }
 Ok(())
}
fn shape_descriptor(shape:&ValueShape)->Result<String>{
 shape.descriptor().map_err(|e|error(e.0))
}
/// A carrier that cannot be interpreted as a different shape merely
/// because its native inline bytes have the same length.
pub fn encode_typed(shape:&ValueShape,value:&InlineValue)->Result<WireValue>{
 if matches!(shape,ValueShape::I64|ValueShape::U64|ValueShape::Bool){
  return match (shape,value){
   (ValueShape::I64,InlineValue::I64(n))=>Ok(WireValue::I64(*n)),
   (ValueShape::U64,InlineValue::U64(n))=>Ok(WireValue::U64(*n)),
   (ValueShape::Bool,InlineValue::Bool(b))=>Ok(WireValue::Bool(*b)),
   _=>Err(error("Actor scalar value has incompatible type")),
  };
 }
 let (descriptor,data)=shape.encode_with_descriptor(value)
  .map_err(|e|error(format!("Actor tagged encoding: {}",e.0)))?;
 let d=descriptor.as_bytes();
 let dlen=u16::try_from(d.len()).map_err(|_|error("Actor type descriptor too long"))?;
 let len=u16::try_from(data.len()).map_err(|_|error("Actor inline value too large"))?;
 let total=MAGIC.len()+2+2+d.len()+data.len();
 if total>MAX_TYPED_BYTES{return Err(error("Actor typed argument too large"));}
 let mut out=Vec::with_capacity(total);
 out.extend_from_slice(MAGIC);
 out.extend_from_slice(&dlen.to_le_bytes());
 out.extend_from_slice(&len.to_le_bytes());
 out.extend_from_slice(d);
 out.extend_from_slice(&data);
 Ok(WireValue::Bytes(out))
}
/// Validate the shape independently at each message/state boundary,
/// including all inner discriminants and zeroed inactive payloads.
/// This is structural type checking, not authentication or a MAC.
pub fn decode_typed(shape:&ValueShape,carrier:&WireValue)->Result<InlineValue>{
 match (shape,carrier){
  (ValueShape::I64,WireValue::I64(n))=>return Ok(InlineValue::I64(*n)),
  (ValueShape::U64,WireValue::U64(n))=>return Ok(InlineValue::U64(*n)),
  (ValueShape::Bool,WireValue::Bool(b))=>return Ok(InlineValue::Bool(*b)),
  (ValueShape::I64|ValueShape::U64|ValueShape::Bool,_)=>{
   return Err(error("Actor scalar carrier kind mismatch"));
  }
  (_,WireValue::Bytes(bytes))=>{
   if bytes.len()<12||bytes.len()>MAX_TYPED_BYTES||&bytes[..8]!=MAGIC{
    return Err(error("invalid Actor tagged carrier header"));
   }
   let dlen=u16::from_le_bytes([bytes[8],bytes[9]]) as usize;
   let len=u16::from_le_bytes([bytes[10],bytes[11]]) as usize;
   let end=12usize.checked_add(dlen).and_then(|n|n.checked_add(len))
    .ok_or_else(||error("Actor tagged carrier length overflow"))?;
   if end!=bytes.len(){return Err(error("Actor tagged carrier length mismatch"));}
   let descriptor=std::str::from_utf8(&bytes[12..12+dlen])
    .map_err(|_|error("Actor tagged descriptor is not UTF-8"))?;
   shape.decode_with_descriptor(descriptor,&bytes[12+dlen..])
    .map_err(|e|error(format!("Actor typed payload rejected: {}",e.0)))
  }
  _=>Err(error("Actor nested carrier must use canonical bytes")),
 }
}
fn from_expr(shape:&ValueShape,expr:&Expr)->Result<InlineValue>{
 // Reuse MIR's strict compile-time constructor evaluator; never
 // execute arbitrary Actor initialization code as a compile-time call.
 let ty=to_type(shape);
 let (_,bytes)=sum_layout::constant_expr(&ty,expr)
  .map_err(|e|error(format!("Actor state initializer: {}",e.0)))?;
 shape.decode(&bytes).map_err(|e|error(e.0))
}
fn to_type(shape:&ValueShape)->Type{
 match shape{
  ValueShape::I64=>Type{name:"i64".into(),arguments:vec![]},
  ValueShape::U64=>Type{name:"u64".into(),arguments:vec![]},
  ValueShape::Bool=>Type{name:"bool".into(),arguments:vec![]},
  ValueShape::Option(child)=>Type{name:"Option".into(),arguments:vec![to_type(child)]},
  ValueShape::Result(ok,err)=>Type{
   name:"Result".into(),arguments:vec![to_type(ok),to_type(err)]
  },
 }
}
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct TypedField{
 pub id:u32,pub name:String,pub shape:ValueShape,
}
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct HandlerContract{
 pub id:u32,pub name:String,
 pub arguments:Vec<TypedField>,
 pub output:Option<ValueShape>,
}
/// Exact per-Actor type table. Keep this artifact with the signed
/// CodeImage and message catalog; Kind::Bytes alone is insufficient
/// for version compatibility or safe dispatch.
#[derive(Clone,Debug)]
pub struct ActorTypeContract{
 pub actor_type_id:u128,
 pub version:u32,
 pub state_schema:Schema,
 pub state_initial:WireValue,
 pub catalog:MessageCatalog,
 pub state:Vec<TypedField>,
 pub handlers:Vec<HandlerContract>,
 pub directory:Vec<u8>,
 pub directory_hash:[u8;32],
}
fn field_dir(field:&TypedField)->Result<WireValue>{
 Ok(WireValue::Record(BTreeMap::from([
  (1,WireValue::U64(field.id as u64)),
  (2,WireValue::Text(field.name.clone())),
  (3,WireValue::Text(shape_descriptor(&field.shape)?)),
 ])))
}
impl ActorTypeContract{
 /// Compile typed state/message *schemas* from the Actor syntax.
 /// Handler execution for recursive payloads is intentionally not
 /// claimed here: the current scalar/LLVM guest compiler rejects it.
 pub fn compile(program:&Program,name:&str,version:u32)->Result<Self>{
  if version==0{return Err(error("Actor contract version must be nonzero"));}
  let actor=program.items.iter().find_map(|item|match item{
   Item::Actor(a) if a.name==name=>Some(a),_=>None,
  }).ok_or_else(||error(format!("Actor {name} does not exist")))?;
  Self::from_actor(program,actor,version)
 }
 fn from_actor(program:&Program,actor:&Actor,version:u32)->Result<Self>{
  scoped_name(&actor.name)?;
  if !actor.params.is_empty()||!actor.upgrades.is_empty(){
   return Err(error("recursive Actor contract requires no constructor or upgrade block yet"));
  }
  if actor.state.len()>4096||actor.handlers.len()>4096{
   return Err(error("too many Actor contract fields or handlers"));
  }
  let mut hasher=Sha256::new();
  hasher.update(b"ucell.Actor.type_id.v1\0");
  hasher.update(program.module.as_deref().unwrap_or("").as_bytes());
  hasher.update(b"\0");hasher.update(actor.name.as_bytes());
  let digest:[u8;32]=hasher.finalize().into();
  let actor_type_id=u128::from_le_bytes(digest[..16].try_into()
   .expect("sha256 has sufficient bytes"));
  let mut state=Vec::new();
  let mut fields=Vec::new();
  let mut defaults=BTreeMap::new();
  let mut state_ids=HashSet::new();
  let mut state_names=HashSet::new();
  for field in &actor.state{
   scoped_name(&field.name)?;
   if !state_names.insert(field.name.clone()){
    return Err(error("duplicate Actor state field name"));
   }
   let id=field.id.ok_or_else(||error("Actor state requires stable @id"))?;
   if id==0||!state_ids.insert(id){
    return Err(error("Actor state IDs must be unique and nonzero"));
   }
   let shape=type_shape(&field.ty)?;
   let value=from_expr(&shape,&field.initial)?;
   let default=encode_typed(&shape,&value)?;
   defaults.insert(id,default.clone());
   fields.push(Field{
    id,name:field.name.clone(),kind:kind(&shape),
    default:Some(default),
   });
   state.push(TypedField{id,name:field.name.clone(),shape});
  }
  state.sort_by_key(|field|field.id);
  fields.sort_by_key(|field|field.id);
  let state_schema=Schema{type_id:actor_type_id,version,fields};
  state_schema.validate_definition()
   .map_err(|e|error(format!("Actor state schema: {e:?}")))?;
  let state_initial=WireValue::Record(defaults);
  let mut handlers=Vec::new();
  let mut messages=Vec::new();
  let mut names=HashSet::new();
  let mut ids=HashSet::new();
  for handler in &actor.handlers{
   scoped_name(&handler.name)?;
   if handler.is_async||!handler.type_params.is_empty(){
    return Err(error("recursive Actor contract currently requires concrete sync Handlers"));
   }
   let id=handler.message_id.ok_or_else(||
    error("Actor Handler requires stable on @id")
   )?;
   if id==0||!ids.insert(id)||!names.insert(handler.name.clone()){
    return Err(error("duplicate or invalid Actor Handler ID/name"));
   }
   if handler.params.len()>64{
    return Err(error("Actor Handler exceeds 64 arguments"));
   }
   let mut params=Vec::new();
   let mut wire_args=Vec::new();
   let mut param_names=HashSet::new();
   for (i,param) in handler.params.iter().enumerate(){
    scoped_name(&param.name)?;
    if param.name=="state"||!param_names.insert(param.name.clone()){
     return Err(error("invalid or duplicate Handler parameter"));
    }
    let shape=type_shape(&param.ty)?;
    let id=u32::try_from(i+1).map_err(|_|error("too many Handler arguments"))?;
    wire_args.push(Field{
     id,name:param.name.clone(),kind:kind(&shape),default:None
    });
    params.push(TypedField{id,name:param.name.clone(),shape});
   }
   let output=handler.output.as_ref().map(type_shape).transpose()?;
   messages.push(MessageDescriptor{
    id,name:handler.name.clone(),arguments:wire_args,
    output:output.as_ref().map(kind),
   });
   handlers.push(HandlerContract{
    id,name:handler.name.clone(),arguments:params,output
   });
  }
  handlers.sort_by_key(|h|h.id);
  messages.sort_by_key(|m|m.id);
  let catalog=MessageCatalog{actor_type_id,version,messages};
  catalog.validate()
   .map_err(|e|error(format!("Actor message catalog: {e:?}")))?;
  let state_directory=state.iter().map(field_dir).collect::<Result<Vec<_>>>()?;
  let mut handler_directory=Vec::new();
  for handler in &handlers{
   let arguments=handler.arguments.iter().map(field_dir)
    .collect::<Result<Vec<_>>>()?;
   handler_directory.push(WireValue::Record(BTreeMap::from([
    (1,WireValue::U64(handler.id as u64)),
    (2,WireValue::Text(handler.name.clone())),
    (3,WireValue::Array(arguments)),
    (4,handler.output.as_ref().map(shape_descriptor).transpose()?
     .map(WireValue::Text).unwrap_or(WireValue::Null)),
   ])));
  }
  let directory=ucell_schema::encode(&WireValue::Record(BTreeMap::from([
   (1,WireValue::Bytes(actor_type_id.to_le_bytes().to_vec())),
   (2,WireValue::U64(version as u64)),
   (3,WireValue::Array(state_directory)),
   (4,WireValue::Array(handler_directory)),
  ]))).map_err(|e|error(format!("Actor type directory: {e:?}")))?;
  let directory_hash:[u8;32]=Sha256::digest(&directory).into();
  let result=Self{
   actor_type_id,version,state_schema,state_initial,catalog,
   state,handlers,directory,directory_hash,
  };
  result.validate_state(&result.state_initial)?;
  Ok(result)
 }
 fn handler(&self,id:u32)->Result<&HandlerContract>{
  self.handlers.binary_search_by_key(&id,|h|h.id)
   .ok().map(|index|&self.handlers[index])
   .ok_or_else(||error("unknown typed Actor Handler ID"))
 }
 /// Validate full nested type identity after schema materialization,
 /// not merely Kind::Bytes.
 pub fn validate_state(&self,input:&WireValue)->Result<WireValue>{
  let completed=self.state_schema.materialize(input)
   .map_err(|e|error(format!("Actor state schema invalid: {e:?}")))?;
  let WireValue::Record(values)=&completed else{unreachable!()};
  for field in &self.state{
   decode_typed(&field.shape,values.get(&field.id)
    .ok_or_else(||error("Actor state field missing")))?;
  }
  Ok(completed)
 }
 /// Refuse shape changes even when both native layouts have identical
 /// sizes; changing the meaning of a state/argument field requires an
 /// explicit new ID or migration, not silent reinterpretation as Bytes.
 pub fn require_additive(&self,newer:&Self)->Result<()>{
  if self.actor_type_id!=newer.actor_type_id||newer.version<=self.version{
   return Err(error("Actor contract version or identity mismatch"));
  }
  for field in &self.state{
   if !newer.state.iter().any(|v|v.id==field.id&&
    v.name==field.name&&v.shape==field.shape){
    return Err(error(format!("Actor state field {} changed shape",field.id)));
   }
  }
  for previous in &self.handlers{
   let next=newer.handler(previous.id)?;
   if next.name!=previous.name||next.output!=previous.output||
      next.arguments!=previous.arguments{
    return Err(error(format!("Actor message {} changed type",previous.id)));
   }
  }
  Ok(())
 }
 /// State migration remains additive. The target schema fills new
 /// fields from its own canonical defaults, then every nested payload
 /// is revalidated against the target exact types.
 pub fn migrate_state(&self,newer:&Self,old:&WireValue)->Result<WireValue>{
  self.require_additive(newer)?;
  let current=self.validate_state(old)?;
  let migrated=self.state_schema.adapt(&newer.state_schema,&current)
   .map_err(|e|error(format!("Actor state additive migration: {e:?}")))?;
  newer.validate_state(&migrated)
 }
 /// Register all Handler schemas once and share the returned registry
 /// with the Actor dispatcher. Type validation remains mandatory
 /// after ordinary WireRegistry::adapt_to_guest() normalization.
 pub fn wire_registry(&self)->Result<WireRegistry>{
  WireRegistry::from_catalogs(&[self.catalog.clone()])
   .map_err(|e|error(format!("Actor wire registry: {e:?}")))
 }
 /// Return a verified canonical UCELWIRE envelope. The regular wire
 /// codec remains unchanged; exact nested descriptor travels INSIDE
 /// each Bytes argument, with the full type directory in CodeImage.
 pub fn encode_message(
  &self,handler_id:u32,request_id:u128,args:&[InlineValue]
 )->Result<Vec<u8>>{
  let handler=self.handler(handler_id)?;
  if args.len()!=handler.arguments.len(){
   return Err(error("typed Actor argument count mismatch"));
  }
  let mut fields=BTreeMap::new();
  for (arg,field) in args.iter().zip(&handler.arguments){
   fields.insert(field.id,encode_typed(&field.shape,arg)?);
  }
  // Validate directly against the already compiled immutable
  // Schema. Rebuilding a WireRegistry for every message would
  // allocate and hash the entire handler catalog on the hot path.
  let schema=self.catalog.messages.iter()
   .find(|m|m.id==handler_id)
   .ok_or_else(||error("missing registered Handler schema"))?;
  Schema{
   type_id:self.actor_type_id,version:self.version,
   fields:schema.arguments.clone()
  }.validate(&WireValue::Record(fields.clone()))
   .map_err(|e|error(format!("typed Actor message schema: {e:?}")))?;
  let envelope=WireEnvelope{
   actor_type_id:self.actor_type_id,
   schema_version:self.version,
   handler_id,request_id,arguments:WireValue::Record(fields),
  };
  ucell_wire::encode(&envelope)
   .map_err(|e|error(format!("Actor wire encode: {e:?}")))
 }
 /// Decode the complete registered envelope BEFORE interpreting any
 /// recursive inline bytes. Unknown or stale schema versions fail
 /// closed unless the caller explicitly runs additive adaptation.
 pub fn decode_message(&self,bytes:&[u8])
  ->Result<(u32,u128,Vec<InlineValue>)>{
  let envelope=ucell_wire::decode(bytes)
   .map_err(|e|error(format!("Actor wire decode: {e:?}")))?;
  self.decode_envelope(&envelope)
 }
 fn decode_envelope(&self,envelope:&WireEnvelope)
  ->Result<(u32,u128,Vec<InlineValue>)>{
  if envelope.actor_type_id!=self.actor_type_id||
     envelope.schema_version!=self.version{
   return Err(error("Actor wire identity/version mismatch"));
  }
  let handler=self.handler(envelope.handler_id)?;
  let definitions=self.catalog.messages.iter()
   .find(|m|m.id==envelope.handler_id)
   .ok_or_else(||error("missing registered Handler schema"))?;
  Schema{
   type_id:self.actor_type_id,version:self.version,
   fields:definitions.arguments.clone()
  }.validate(&envelope.arguments)
   .map_err(|e|error(format!("typed Actor message validation: {e:?}")))?;
  let WireValue::Record(values)=&envelope.arguments else{
   return Err(error("typed Actor envelope is not a record"));
  };

  if values.len()!=handler.arguments.len()+1{
   return Err(error("Actor wire contained unexpected fields"));
  }
  let mut args=Vec::new();
  for field in &handler.arguments{
   let carrier=values.get(&field.id)
    .ok_or_else(||error("missing Actor message argument"))?;
   args.push(decode_typed(&field.shape,carrier)?);
  }
  Ok((envelope.handler_id,envelope.request_id,args))
 }
 /// Strict additive version adaptation, checked against BOTH
 /// type directories before allowing wire-schema normalization.
 pub fn decode_previous(
  &self,previous:&Self,bytes:&[u8]
 )->Result<(u32,u128,Vec<InlineValue>)>{
  previous.require_additive(self)?;
  let wire=ucell_wire::decode(bytes)
   .map_err(|e|error(format!("Actor previous wire decode: {e:?}")))?;
  if wire.actor_type_id!=self.actor_type_id||
     wire.schema_version!=previous.version{
   return Err(error("Actor old wire identity/version mismatch"));
  }
  let registry=WireRegistry::from_catalogs(&[
   previous.catalog.clone(),self.catalog.clone()
  ]).map_err(|e|error(format!("Actor wire migration catalog: {e:?}")))?;
  let materialized=registry.adapt_to_guest(&wire,self.version,self.actor_type_id)
   .map_err(|e|error(format!("Actor old wire adaptation: {e:?}")))?;
  let WireValue::Record(values)=materialized else{unreachable!()};
  let handler=self.handler(wire.handler_id)?;
  let mut args=Vec::new();
  for field in &handler.arguments{
   args.push(decode_typed(&field.shape,
    values.get(&field.id).ok_or_else(||error("missing migrated Actor argument"))?
   )?);
  }
  Ok((wire.handler_id,wire.request_id,args))
 }
}
