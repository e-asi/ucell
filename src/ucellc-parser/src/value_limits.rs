//! Shared layout and container resource budgets, not language arity/length rules.
use std::sync::OnceLock;
pub const DEFAULT_MAX_INLINE_BYTES:usize=1024*1024;
pub const DEFAULT_MAX_NATIVE_STACK_BYTES:usize=256*1024;
/// Signed offsets are required by native backends. Larger data should be
/// represented indirectly rather than passed by value in a native ABI.
pub const MAX_REPRESENTABLE_BYTES:usize=i32::MAX as usize;
/// Heap containers default to the maximum representable allocation size
/// (leaving room for the 24-byte header) so language rules impose no artificial
/// 16 MiB or 1M-item cap. Callers may configure stricter resource quotas.
pub const MAX_REPRESENTABLE_HEAP_BYTES:usize=(isize::MAX as usize)-24;
pub const DEFAULT_MAX_HEAP_BYTES:usize=MAX_REPRESENTABLE_HEAP_BYTES;
pub const DEFAULT_MAX_CONTAINER_ITEMS:usize=isize::MAX as usize;
pub const DEFAULT_MAX_TYPE_DEPTH:usize=256;
pub const MAX_REPRESENTABLE_TYPE_DEPTH:usize=4096;
/// Wire format headers encode byte lengths as u32.
pub const MAX_REPRESENTABLE_WIRE_BYTES:usize=u32::MAX as usize;
pub const DEFAULT_MAX_WIRE_BYTES:usize=64*1024*1024;
pub const DEFAULT_MAX_WIRE_DESCRIPTOR_BYTES:usize=4*1024*1024;
pub const DEFAULT_MAX_WIRE_NODES:usize=crate::ast_budget::MAX_AST_NODES;
pub const DEFAULT_MAX_SPECIALIZATIONS:usize=16_384;
pub const DEFAULT_MAX_CODEC_BYTES:usize=64*1024*1024;
static INLINE:OnceLock<Result<usize,String>>=OnceLock::new();
static NATIVE_STACK:OnceLock<Result<usize,String>>=OnceLock::new();
static HEAP_BYTES:OnceLock<Result<usize,String>>=OnceLock::new();
static CONTAINER_ITEMS:OnceLock<Result<usize,String>>=OnceLock::new();
static TYPE_DEPTH:OnceLock<Result<usize,String>>=OnceLock::new();
static WIRE_BYTES:OnceLock<Result<usize,String>>=OnceLock::new();
static WIRE_DESCRIPTOR_BYTES:OnceLock<Result<usize,String>>=OnceLock::new();
static WIRE_NODES:OnceLock<Result<usize,String>>=OnceLock::new();
static SPECIALIZATIONS:OnceLock<Result<usize,String>>=OnceLock::new();
static CODEC_BYTES:OnceLock<Result<usize,String>>=OnceLock::new();
fn validate_range(value:usize,max:usize,label:&str)->Result<usize,String>{
 if value==0||value>max{
  return Err(format!("{label} must be in 1..={max}"));
 }
 Ok(value)
}
fn read(slot:&OnceLock<Result<usize,String>>,name:&str,default:usize,max:usize,label:&str)->Result<usize,String>{
 slot.get_or_init(||match std::env::var(name){
  Ok(raw)=>raw.parse::<usize>().map_err(|_|format!("invalid {name}")).and_then(|v|validate_range(v,max,label)),
  Err(std::env::VarError::NotPresent)=>Ok(default),
  Err(_)=>Err(format!("{name} is not UTF-8")),
 }).clone()
}
fn configure(slot:&OnceLock<Result<usize,String>>,value:usize,max:usize,label:&str)->Result<(),String>{
 validate_range(value,max,label)?;
 match slot.get_or_init(||Ok(value)){
  Ok(current) if *current==value=>Ok(()),
  _=>Err(format!("{label} is already configured")),
 }
}
pub fn configure_inline_bytes(value:usize)->Result<(),String>{configure(&INLINE,value,MAX_REPRESENTABLE_BYTES,"layout byte budget")}
pub fn configure_native_stack_bytes(value:usize)->Result<(),String>{configure(&NATIVE_STACK,value,MAX_REPRESENTABLE_BYTES,"native stack byte budget")}
pub fn configure_heap_bytes(value:usize)->Result<(),String>{configure(&HEAP_BYTES,value,MAX_REPRESENTABLE_HEAP_BYTES,"heap byte budget")}
pub fn configure_container_items(value:usize)->Result<(),String>{configure(&CONTAINER_ITEMS,value,DEFAULT_MAX_CONTAINER_ITEMS,"container item budget")}
pub fn configure_type_depth(value:usize)->Result<(),String>{configure(&TYPE_DEPTH,value,MAX_REPRESENTABLE_TYPE_DEPTH,"type depth budget")}
pub fn configure_wire_bytes(value:usize)->Result<(),String>{configure(&WIRE_BYTES,value,MAX_REPRESENTABLE_WIRE_BYTES,"wire byte budget")}
pub fn configure_wire_descriptor_bytes(value:usize)->Result<(),String>{configure(&WIRE_DESCRIPTOR_BYTES,value,MAX_REPRESENTABLE_WIRE_BYTES,"wire descriptor byte budget")}
pub fn configure_wire_nodes(value:usize)->Result<(),String>{configure(&WIRE_NODES,value,DEFAULT_MAX_CONTAINER_ITEMS,"wire node budget")}
pub fn configure_specializations(value:usize)->Result<(),String>{configure(&SPECIALIZATIONS,value,crate::ast_budget::MAX_AST_NODES,"generic specialization budget")}
pub fn configure_codec_bytes(value:usize)->Result<(),String>{configure(&CODEC_BYTES,value,MAX_REPRESENTABLE_HEAP_BYTES,"codec byte budget")}
pub fn max_inline_bytes()->Result<usize,String>{read(&INLINE,"UCELL_MAX_INLINE_BYTES",DEFAULT_MAX_INLINE_BYTES,MAX_REPRESENTABLE_BYTES,"layout byte budget")}
pub fn max_native_stack_bytes()->Result<usize,String>{read(&NATIVE_STACK,"UCELL_MAX_NATIVE_STACK_BYTES",DEFAULT_MAX_NATIVE_STACK_BYTES,MAX_REPRESENTABLE_BYTES,"native stack byte budget")}
pub fn max_heap_bytes()->Result<usize,String>{read(&HEAP_BYTES,"UCELL_MAX_HEAP_BYTES",DEFAULT_MAX_HEAP_BYTES,MAX_REPRESENTABLE_HEAP_BYTES,"heap byte budget")}
pub fn max_container_items()->Result<usize,String>{read(&CONTAINER_ITEMS,"UCELL_MAX_CONTAINER_ITEMS",DEFAULT_MAX_CONTAINER_ITEMS,DEFAULT_MAX_CONTAINER_ITEMS,"container item budget")}
pub fn max_type_depth()->Result<usize,String>{read(&TYPE_DEPTH,"UCELL_MAX_TYPE_DEPTH",DEFAULT_MAX_TYPE_DEPTH,MAX_REPRESENTABLE_TYPE_DEPTH,"type depth budget")}
pub fn max_wire_bytes()->Result<usize,String>{read(&WIRE_BYTES,"UCELL_MAX_WIRE_BYTES",DEFAULT_MAX_WIRE_BYTES,MAX_REPRESENTABLE_WIRE_BYTES,"wire byte budget")}
pub fn max_wire_descriptor_bytes()->Result<usize,String>{read(&WIRE_DESCRIPTOR_BYTES,"UCELL_MAX_WIRE_DESCRIPTOR_BYTES",DEFAULT_MAX_WIRE_DESCRIPTOR_BYTES,MAX_REPRESENTABLE_WIRE_BYTES,"wire descriptor byte budget")}
pub fn max_wire_nodes()->Result<usize,String>{read(&WIRE_NODES,"UCELL_MAX_WIRE_NODES",DEFAULT_MAX_WIRE_NODES,DEFAULT_MAX_CONTAINER_ITEMS,"wire node budget")}
pub fn max_specializations()->Result<usize,String>{read(&SPECIALIZATIONS,"UCELL_MAX_SPECIALIZATIONS",DEFAULT_MAX_SPECIALIZATIONS,crate::ast_budget::MAX_AST_NODES,"generic specialization budget")}
pub fn max_codec_bytes()->Result<usize,String>{read(&CODEC_BYTES,"UCELL_MAX_CODEC_BYTES",DEFAULT_MAX_CODEC_BYTES,MAX_REPRESENTABLE_HEAP_BYTES,"codec byte budget")}
/// Eagerly validate all configured resource limits so invalid environment
/// variables fail closed at startup rather than silently falling back.
pub fn validate_all()->Result<(),String>{
 // Each individual limit is initialized exactly once. A successful validation
 // or its first error therefore remains valid for the rest of the process.
 static CHECKED:OnceLock<Result<(),String>>=OnceLock::new();
 CHECKED.get_or_init(||{
  max_inline_bytes()?;
  max_native_stack_bytes()?;
  max_heap_bytes()?;
  max_container_items()?;
  max_type_depth()?;
  max_wire_bytes()?;
  max_wire_descriptor_bytes()?;
  max_wire_nodes()?;
  max_specializations()?;
  max_codec_bytes()?;
  Ok(())
 }).clone()
}
