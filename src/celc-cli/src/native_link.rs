//! Link optional native primitives only when the emitted module needs them.
use std::{fs, path::Path, process::Command};

pub fn clang_command()->Command{
 Command::new(std::env::var_os("CEL_CLANG").unwrap_or_else(||"clang".into()))
}

pub fn build_program(ast:&celc_parser::Program,output:&Path)->Result<(),String>{
 if output.extension().and_then(|extension|extension.to_str())
  .is_some_and(|extension|extension.eq_ignore_ascii_case("cer")||extension.eq_ignore_ascii_case("ll")){
  return Err("native executable output must have an executable filename".into());
 }
 let ir=celc_llvm::emit_ir(ast).map_err(|error|error.0)?;
 build(&ir,&output.with_extension("ll"),output)
}
pub fn build(ir:&str,ll:&Path,output:&Path)->Result<(),String>{
 fs::write(ll,ir).map_err(|e|e.to_string())?;
 let library=if ir.contains("@cel_value_codec_v1(")||ir.contains("@cel_heap_codec_v1(")||ir.contains("@cel_heap_alloc_site_v1(")||ir.contains("@cel_heap_snapshot_enabled_v1("){Some(cel_nested_vm::native_segments::value_runtime_library()?)}else{None};
 let mut command=clang_command();
 command.args(["-x","ir","-Wno-override-module","-O2"]).arg(ll);
 if let Some(library)=library{
  command.args(["-x","none"]).arg(library);
  if cfg!(windows){
   // Rust's default MSVC target uses the DLL CRT. Both sides must resolve
   // malloc/free through the same CRT when transferring owned buffers.
   command.arg("-fms-runtime-lib=dll");
   for library in ["kernel32","userenv","ws2_32","bcrypt","ntdll","advapi32","synchronization"]{command.arg(format!("-l{library}"));}
  }else{command.args(["-ldl","-lpthread"]);}
 }
 if !cfg!(windows){command.arg("-lm");}
 let status=command.arg("-o").arg(output).status().map_err(|e|format!("clang not installed or failed to launch: {e}"))?;
 if status.success(){Ok(())}else{Err(format!("native clang exited with {status}"))}
}
