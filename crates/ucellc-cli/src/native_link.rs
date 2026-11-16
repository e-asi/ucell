//! Link optional native primitives only when the emitted module needs them.
use std::{env, fs, path::{Path,PathBuf}, process::Command};

fn value_runtime()->Result<PathBuf,String>{
 if let Some(path)=env::var_os("UCELL_VALUE_RUNTIME_LIBRARY"){
  let path=PathBuf::from(path);
  return if path.is_file(){Ok(path)}else{Err(format!("native value runtime library not found: {}",path.display()))};
 }
 let root=Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
 let manifest=root.join("crates/ucell-value-runtime/Cargo.toml");
 if !manifest.is_file(){return Err("native codecs require UCELL_VALUE_RUNTIME_LIBRARY pointing to the matching ucell-value-runtime static library".into());}
 let target=env::var_os("CARGO_TARGET_DIR").map(PathBuf::from).unwrap_or_else(||root.join("target"));
 let target=if target.is_absolute(){target}else{env::current_dir().map_err(|e|e.to_string())?.join(target)};
 let status=Command::new(env::var_os("CARGO").unwrap_or_else(||"cargo".into()))
  .args(["build","--locked","--offline","--manifest-path"])
  .arg(&manifest).arg("--target-dir").arg(&target).status().map_err(|e|format!("native value runtime build: {e}"))?;
 if !status.success(){return Err(format!("native value runtime build exited with {status}"));}
 let name=if cfg!(windows){"ucell_value_runtime.lib"}else{"libucell_value_runtime.a"};
 let library=target.join("debug").join(name);
 if !library.is_file(){return Err(format!("native value runtime output missing: {}",library.display()));}
 Ok(library)
}
pub fn build(ir:&str,ll:&Path,output:&Path)->Result<(),String>{
 fs::write(ll,ir).map_err(|e|e.to_string())?;
 let library=if ir.contains("@ucell_value_codec_v1("){Some(value_runtime()?)}else{None};
 let mut command=super::clang_command();
 command.args(["-x","ir","-O2"]).arg(ll);
 if let Some(library)=library{
  command.args(["-x","none"]).arg(library);
  if cfg!(windows){
   // Rust's default MSVC target uses the DLL CRT. Both sides must resolve
   // malloc/free through the same CRT when transferring owned buffers.
   command.arg("-fms-runtime-lib=dll");
   for library in ["kernel32","userenv","ws2_32","bcrypt","ntdll","advapi32"]{command.arg(format!("-l{library}"));}
  }else{command.args(["-ldl","-lpthread","-lm"]);}
 }
 let status=command.arg("-o").arg(output).status().map_err(|e|format!("clang not installed or failed to launch: {e}"))?;
 if status.success(){Ok(())}else{Err(format!("native clang exited with {status}"))}
}
