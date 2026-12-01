//! Shared layout resource budgets, not language arity/length rules.
use std::sync::OnceLock;
pub const DEFAULT_MAX_INLINE_BYTES:usize=1024*1024;
pub const DEFAULT_MAX_NATIVE_STACK_BYTES:usize=256*1024;
/// Signed offsets are required by native backends. Larger data should be
/// represented indirectly rather than passed by value in a native ABI.
pub const MAX_REPRESENTABLE_BYTES:usize=i32::MAX as usize;
static INLINE:OnceLock<Result<usize,String>>=OnceLock::new();
static NATIVE_STACK:OnceLock<Result<usize,String>>=OnceLock::new();
fn validate(value:usize)->Result<usize,String>{
 if value==0||value>MAX_REPRESENTABLE_BYTES{
  return Err(format!("layout byte budget must be in 1..={MAX_REPRESENTABLE_BYTES}"));
 }
 Ok(value)
}
fn read(slot:&OnceLock<Result<usize,String>>,name:&str,default:usize)->Result<usize,String>{
 slot.get_or_init(||match std::env::var(name){
  Ok(raw)=>raw.parse::<usize>().map_err(|_|format!("invalid {name}")).and_then(validate),
  Err(std::env::VarError::NotPresent)=>Ok(default),
  Err(_)=>Err(format!("{name} is not UTF-8")),
 }).clone()
}
fn configure(slot:&OnceLock<Result<usize,String>>,value:usize)->Result<(),String>{
 validate(value)?;
 match slot.get_or_init(||Ok(value)){
  Ok(current) if *current==value=>Ok(()),
  _=>Err("layout budget is already configured".into()),
 }
}
pub fn configure_inline_bytes(value:usize)->Result<(),String>{configure(&INLINE,value)}
pub fn configure_native_stack_bytes(value:usize)->Result<(),String>{configure(&NATIVE_STACK,value)}
pub fn max_inline_bytes()->Result<usize,String>{read(&INLINE,"UCELL_MAX_INLINE_BYTES",DEFAULT_MAX_INLINE_BYTES)}
pub fn max_native_stack_bytes()->Result<usize,String>{read(&NATIVE_STACK,"UCELL_MAX_NATIVE_STACK_BYTES",DEFAULT_MAX_NATIVE_STACK_BYTES)}
