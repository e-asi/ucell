//! Typed versioned Actor message envelopes with canonical payloads and
//! explicit additive wire adapters. SHA256 detects accidental corruption;
//! it is NOT a signature, MAC, authentication or replay protection.
use sha2::{Digest,Sha256};
use std::collections::{BTreeMap,HashMap};
use std::sync::{Arc,RwLock,RwLockReadGuard,RwLockWriteGuard};
use ucell_schema::{decode as decode_value,encode as encode_value,Schema,Value};

const MAGIC:&[u8;8]=b"UCELWIRE";
const WIRE_MAJOR:u16=1;
const HEADER_WITHOUT_DIGEST:usize=8+2+2+16+4+4+16+4;
const HEADER:usize=HEADER_WITHOUT_DIGEST+32;
pub const MAX_FRAME:usize=1024*1024;
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct WireEnvelope{
 pub actor_type_id:u128,
 pub schema_version:u32,
 pub handler_id:u32,
 pub request_id:u128,
 pub arguments:Value,
}
#[derive(Clone,Debug,PartialEq,Eq)]
pub enum Error{
 TooLarge,Truncated,Version,Flags,Checksum,NonCanonical,
 WrongActor,UnknownSchema,DuplicateSchema,DuplicateHandler,
 UnsupportedChange,InvalidArguments,Schema(ucell_schema::Error),
}
impl From<ucell_schema::Error> for Error{
 fn from(value:ucell_schema::Error)->Self{Self::Schema(value)}
}
fn hash(parts:&[&[u8]])->[u8;32]{
 let mut h=Sha256::new();
 for part in parts{h.update(part);}
 h.finalize().into()
}
pub fn encode(envelope:&WireEnvelope)->Result<Vec<u8>,Error>{
 if envelope.schema_version==0||envelope.handler_id==0{
  return Err(Error::Version);
 }
 let payload=encode_value(&envelope.arguments)?;
 if payload.len()>MAX_FRAME.saturating_sub(HEADER){return Err(Error::TooLarge);}
 let mut out=Vec::with_capacity(HEADER+payload.len());
 out.extend_from_slice(MAGIC);
 out.extend_from_slice(&WIRE_MAJOR.to_le_bytes());
 out.extend_from_slice(&0u16.to_le_bytes());
 out.extend_from_slice(&envelope.actor_type_id.to_le_bytes());
 out.extend_from_slice(&envelope.schema_version.to_le_bytes());
 out.extend_from_slice(&envelope.handler_id.to_le_bytes());
 out.extend_from_slice(&envelope.request_id.to_le_bytes());
 out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
 debug_assert_eq!(out.len(),HEADER_WITHOUT_DIGEST);
 let checksum=hash(&[&out,&payload]);
 out.extend_from_slice(&checksum);
 out.extend_from_slice(&payload);
 Ok(out)
}
pub fn decode(bytes:&[u8])->Result<WireEnvelope,Error>{
 if bytes.len()<HEADER{return Err(Error::Truncated);}
 if bytes.len()>MAX_FRAME{return Err(Error::TooLarge);}
 if &bytes[0..8]!=MAGIC{return Err(Error::Version);}
 if u16::from_le_bytes(bytes[8..10].try_into().map_err(|_|Error::Truncated)?)!=WIRE_MAJOR{
  return Err(Error::Version);
 }
 if u16::from_le_bytes(bytes[10..12].try_into().map_err(|_|Error::Truncated)?)!=0{
  return Err(Error::Flags);
 }
 let actor_type_id=u128::from_le_bytes(bytes[12..28].try_into().map_err(|_|Error::Truncated)?);
 let schema_version=u32::from_le_bytes(bytes[28..32].try_into().map_err(|_|Error::Truncated)?);
 let handler_id=u32::from_le_bytes(bytes[32..36].try_into().map_err(|_|Error::Truncated)?);
 let request_id=u128::from_le_bytes(bytes[36..52].try_into().map_err(|_|Error::Truncated)?);
 let size=u32::from_le_bytes(bytes[52..56].try_into().map_err(|_|Error::Truncated)?) as usize;
 if schema_version==0||handler_id==0{return Err(Error::Version);}
 if size.checked_add(HEADER)!=Some(bytes.len()){return Err(Error::Truncated);}
 if hash(&[&bytes[..HEADER_WITHOUT_DIGEST],&bytes[HEADER..]])!=bytes[HEADER_WITHOUT_DIGEST..HEADER]{
  return Err(Error::Checksum);
 }
 let arguments=decode_value(&bytes[HEADER..])?;
 if !matches!(arguments,Value::Record(_)){return Err(Error::InvalidArguments);}
 Ok(WireEnvelope{actor_type_id,schema_version,handler_id,request_id,arguments})
}
fn read<T>(lock:&RwLock<T>)->RwLockReadGuard<'_,T>{
 lock.read().unwrap_or_else(|p|p.into_inner())
}
fn write<T>(lock:&RwLock<T>)->RwLockWriteGuard<'_,T>{
 lock.write().unwrap_or_else(|p|p.into_inner())
}
/// Each message ID has a separately versioned argument schema. Handler IDs
/// must not be recycled to change meaning within the same Actor type.
/// An additive adapter preserves all old fields and fills only new defaults.
pub struct WireRegistry{
 entries:RwLock<HashMap<(u128,u32,u32),Arc<Schema>>>,
}
impl WireRegistry{
 pub fn new()->Self{Self{entries:RwLock::new(HashMap::new())}}
 pub fn register(&self,actor_type_id:u128,handler_id:u32,schema:Schema)->Result<(),Error>{
  if actor_type_id==0||handler_id==0||schema.version==0||schema.type_id!=actor_type_id{
   return Err(Error::WrongActor);
  }
  // Validate the declared shape, defaults, ID uniqueness and no field 0.
  let mut empty=BTreeMap::new();
  for f in &schema.fields{
   if f.id==0{return Err(Error::InvalidArguments);}
   if let Some(default)=&f.default{empty.insert(f.id,default.clone());}
  }
  schema.validate(&Value::Record(empty))?;
  let mut entries=write(&self.entries);
  let key=(actor_type_id,schema.version,handler_id);
  if entries.contains_key(&key){return Err(Error::DuplicateSchema);}
  // Enforce pairwise additive compatibility for registered versions: there
  // cannot be an old known ID that changes type or disappears in a newer one.
  for ((identity,version,id),registered) in entries.iter(){
   if *identity!=actor_type_id||*id!=handler_id{continue;}
   let (older,newer)=if *version<schema.version{
    (&**registered,&schema)
   }else{(&schema,&**registered)};
   for field in &older.fields{
    let Some(next)=newer.fields.iter().find(|f|f.id==field.id) else{
     return Err(Error::UnsupportedChange);
    };
    if field.name!=next.name||field.kind!=next.kind{
     return Err(Error::UnsupportedChange);
    }
   }
   for next in &newer.fields{
    if !older.fields.iter().any(|field|field.id==next.id)&&next.default.is_none(){
     return Err(Error::UnsupportedChange);
    }
   }
  }
  entries.insert(key,Arc::new(schema));Ok(())
 }
 pub fn adapt_to_guest(
  &self,wire:&WireEnvelope,target_version:u32,target_type_id:u128
 )->Result<Value,Error>{
  if wire.actor_type_id!=target_type_id{return Err(Error::WrongActor);}
  let entries=read(&self.entries);
  let previous=entries.get(&(wire.actor_type_id,wire.schema_version,wire.handler_id))
   .ok_or(Error::UnknownSchema)?;
  let target=entries.get(&(wire.actor_type_id,target_version,wire.handler_id))
   .ok_or(Error::UnknownSchema)?;
  previous.validate(&wire.arguments).map_err(Error::Schema)?;
  // Normalization fills missing fields from defaults, and target migration
  // only occurs in the additive direction.
  if target_version<wire.schema_version{return Err(Error::UnsupportedChange);}
  let normalized=fill_defaults(previous,&wire.arguments)?;
  let adapted=previous.adapt(target,&normalized)?;
  let Value::Record(mut args)=adapted else{return Err(Error::InvalidArguments);};
  args.insert(0,Value::U64(wire.handler_id as u64));
  Ok(Value::Record(args))
 }
 pub fn prepare(
  &self,actor_type_id:u128,version:u32,handler_id:u32,
  request_id:u128,arguments:Value
 )->Result<WireEnvelope,Error>{
  let entries=read(&self.entries);
  let schema=entries.get(&(actor_type_id,version,handler_id))
   .ok_or(Error::UnknownSchema)?;
  schema.validate(&arguments)?;
  Ok(WireEnvelope{actor_type_id,schema_version:version,handler_id,request_id,arguments})
 }
 pub fn registered_count(&self)->usize{read(&self.entries).len()}
}
impl Default for WireRegistry{fn default()->Self{Self::new()}}
fn fill_defaults(schema:&Schema,value:&Value)->Result<Value,Error>{
 let Value::Record(record)=value else{return Err(Error::InvalidArguments);};
 let mut completed=record.clone();
 for field in &schema.fields{
  if !completed.contains_key(&field.id){
   let Some(default)=&field.default else{return Err(Error::InvalidArguments);};
   completed.insert(field.id,default.clone());
  }
 }
 let normalized=Value::Record(completed);
 schema.validate(&normalized)?;
 Ok(normalized)
}
#[cfg(test)]
mod tests{
 use super::*;
 use ucell_schema::{Field,Kind};
 fn schema(version:u32)->Schema{
  let mut fields=vec![Field{id:1,name:"amount".into(),kind:Kind::I64,default:None}];
  if version==2{
   fields.push(Field{id:2,name:"notify".into(),kind:Kind::Bool,
    default:Some(Value::Bool(false))});
  }
  Schema{type_id:42,version,fields}
 }
 #[test]
 fn roundtrip_canonical_wire(){
  let registry=WireRegistry::new();
  registry.register(42,7,schema(1)).unwrap();
  let original=registry.prepare(42,1,7,55,
   Value::Record(BTreeMap::from([(1,Value::I64(123))]))).unwrap();
  let packet=encode(&original).unwrap();
  assert_eq!(decode(&packet).unwrap(),original);
  let mut corrupted=packet;*corrupted.last_mut().unwrap()^=1;
  assert_eq!(decode(&corrupted),Err(Error::Checksum));
 }
 #[test]
 fn converts_old_message_at_new_version_boundary(){
  let registry=WireRegistry::new();
  registry.register(42,7,schema(1)).unwrap();
  registry.register(42,7,schema(2)).unwrap();
  let old=registry.prepare(42,1,7,23,
   Value::Record(BTreeMap::from([(1,Value::I64(50))]))).unwrap();
  let new=registry.adapt_to_guest(&old,2,42).unwrap();
  assert_eq!(new,Value::Record(BTreeMap::from([
   (0,Value::U64(7)),(1,Value::I64(50)),(2,Value::Bool(false))
  ])));
 }
 #[test]
 fn refuses_breaking_message_schema(){
  let registry=WireRegistry::new();
  registry.register(42,7,schema(1)).unwrap();
  let broken=Schema{type_id:42,version:2,
   fields:vec![Field{id:1,name:"other".into(),kind:Kind::U64,default:None}]};
  assert_eq!(registry.register(42,7,broken),Err(Error::UnsupportedChange));
 }
}
