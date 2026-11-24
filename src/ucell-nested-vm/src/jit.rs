//! In-process whole-function native execution (JIT prototype).
//!
//! The verified MIR plan is lowered to the same private LLVM library IR the
//! AOT backend emits, compiled into a shared image by clang, then loaded and
//! called directly. Images are cached on disk by IR digest, so a given plan is
//! compiled at most once per machine and later processes only load the DLL.
//!
//! Prototype limits (deliberate): the compiled body has no per-operation fuel
//! or memory accounting and no cancellation checkpoints. The host performs
//! control checks on entry and exit only; `Program::run_jit` automatically
//! routes calls with stricter controls (a tight fuel budget, cancellation,
//! deadline, or narrowed limits) to an interpreter instead of ignoring them.
//! Successful native results set `Stats::jit_unaccounted` (and the CLI JSON
//! report adds `"accounted":false`) rather than publishing zeros as if they
//! were measured fuel/step/memory usage.
//! An out-of-line tick at every block entry was measured at +18% to +766% on
//! the micro kernels, so an inlined BEAM-style reduction counter is a
//! separate codegen change, not something to bolt onto a correctness fix.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    process::Command,
    sync::OnceLock,
};
use libloading::Library;
use sha2::{Digest, Sha256};
use ucellc_mir::nested::{Function, Signature};
use ucellc_mir::sum_layout::ValueShape;

pub type Kernel = unsafe extern "C" fn(u64, u64) -> u64;

/// A native kernel is `(u64,u64)->u64`. One-argument kernels are also safe:
/// the extra argument register is ignored by the x86-64 ABI. Anything else
/// must not be published, or the loader would call an aggregate-taking helper
/// (`present([16 x i8])`, `ochain_sum([24 x i8])`, ...) through the wrong ABI.
/// A scalar signature also excludes every `Owned<T>` carrier (always a
/// struct), which keeps VM cell handles and JIT arena addresses from ever
/// meeting inside compiled code. Such entries fall back to the interpreter.
pub fn jit_entry_is_scalar_kernel(signature: &Signature) -> bool {
    (1..=2).contains(&signature.parameters.len())
        && signature.parameters.iter().all(|s| matches!(s, ValueShape::U64))
        && signature.result.as_ref().is_some_and(|s| matches!(s, ValueShape::U64))
}

static IMAGE: OnceLock<Option<Image>> = OnceLock::new();

pub struct Image {
    _library: Library,
    kernels: HashMap<String, Kernel>,
}

impl Image {
    pub fn has(&self, name: &str) -> bool {
        self.kernels.contains_key(name)
    }

    /// # Safety
    /// `name` must resolve to a `(u64, u64) -> u64` entry in this image.
    pub unsafe fn call(&self, name: &str, a: u64, b: u64) -> Option<u64> {
        let kernel = *self.kernels.get(name)?;
        Some(kernel(a, b))
    }
}

/// Return the process-wide image, compiling it on first use. `build` runs only
/// on the first call, so cloning the MIR plan is a one-time cost.
pub fn image(build: impl FnOnce() -> (Vec<Function>, Vec<String>)) -> Option<&'static Image> {
    IMAGE
        .get_or_init(|| {
            let (functions, names) = build();
            match compile(&functions, &names) {
                Ok(image) => Some(image),
                Err(error) => {
                    eprintln!("ucell jit unavailable: {error}");
                    None
                }
            }
        })
        .as_ref()
}

/// The DLL embeds a static copy of the native value runtime, so a runtime
/// change must invalidate the cache even when the emitted IR is byte-identical.
fn image_digest(ir: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(ir.as_bytes());
    let candidate = std::env::var_os("UCELL_VALUE_RUNTIME_LIBRARY")
        .map(PathBuf::from)
        .or_else(|| {
            let exe = std::env::current_exe().ok()?;
            let target = exe.parent()?.parent()?;
            let name = if cfg!(windows) {
                "ucell_value_runtime.lib"
            } else {
                "libucell_value_runtime.a"
            };
            let profile = if cfg!(debug_assertions) { "debug" } else { "release" };
            Some(target.join(profile).join(name))
        });
    if let Some(path) = candidate {
        hasher.update(path.as_os_str().as_encoded_bytes());
        if let Ok(meta) = std::fs::metadata(&path) {
            hasher.update(meta.len().to_le_bytes());
            if let Ok(modified) = meta.modified() {
                if let Ok(since) = modified.duration_since(std::time::UNIX_EPOCH) {
                    hasher.update(since.as_nanos().to_le_bytes());
                }
            }
        }
    }
    format!("{:x}", hasher.finalize())
}

fn cache_dir() -> PathBuf {
    if let Some(path) = std::env::var_os("UCELL_JIT_DIR") {
        return PathBuf::from(path);
    }
    // Benchmark workers live under <root>/target/<run>/; keep the cache on the
    // same volume and share it across runs instead of recompiling per process.
    if let Ok(exe) = std::env::current_exe() {
        if let Some(target) = exe.parent().and_then(Path::parent) {
            if target.file_name().is_some_and(|name| name == "target") {
                return target.join("ucell-jit-cache");
            }
        }
    }
    std::env::temp_dir().join("ucell-jit-cache")
}

/// A Windows DLL exports only what a .def file names. Deriving the list from
/// the emitted IR keeps it exactly in sync with the symbols clang produced.
fn export_names(ir: &str) -> String {
    let mut out = String::from("EXPORTS\n");
    for line in ir.lines() {
        let Some(body) = line.strip_prefix("define ") else {
            continue;
        };
        let Some(at) = body.find("@ucell_") else { continue };
        let tail = &body[at + 1..];
        let name = tail
            .split(|c: char| c == '(' || c.is_whitespace())
            .next()
            .unwrap_or("");
        if !name.is_empty() {
            out.push_str(name);
            out.push('\n');
        }
    }
    out
}

pub fn compile(functions: &[Function], entries: &[String]) -> Result<Image, String> {
    let ir = ucellc_llvm::nested_llvm::emit_library_ir_from_functions(functions)
        .map_err(|error| error.0)?;
    let digest = image_digest(&ir);
    let dir = cache_dir();
    std::fs::create_dir_all(&dir).map_err(|e| format!("jit cache: {e}"))?;
    let extension = if cfg!(windows) { ".dll" } else { ".so" };
    let stem = format!("ucell-jit-{}", &digest[..16]);
    let dll = dir.join(format!("{stem}{extension}"));

    if !dll.is_file() {
        let ll = dir.join(format!("{stem}.ll"));
        std::fs::write(&ll, &ir).map_err(|e| format!("jit ir: {e}"))?;
        let runtime = crate::native_segments::value_runtime_library()?;
        let mut clang = Command::new(
            std::env::var_os("UCELL_CLANG").unwrap_or_else(|| "clang".into()),
        );
        clang
            .args(["-shared", "-O3", "-march=native", "-x", "ir"])
            .arg(&ll)
            .args(["-x", "none"])
            .arg(&runtime);
        if cfg!(windows) {
            let def = dir.join(format!("{stem}.def"));
            std::fs::write(&def, export_names(&ir)).map_err(|e| format!("jit def: {e}"))?;
            let def_arg = def.to_string_lossy().replace('\\', "/");
            clang
                .arg("-fms-runtime-lib=dll")
                .arg(format!("-Wl,/DEF:{def_arg}"));
            for name in ["kernel32", "userenv", "ws2_32", "bcrypt", "ntdll", "advapi32"] {
                clang.arg(format!("-l{name}"));
            }
        } else {
            clang.args(["-ldl", "-lpthread", "-lm"]);
        }
        // Compile to a private name, then publish. Concurrent worker processes
        // must never observe a half-written image.
        let tmp = dir.join(format!("{stem}-{}{extension}", std::process::id()));
        let status = clang
            .arg("-o")
            .arg(&tmp)
            .status()
            .map_err(|e| format!("jit clang: {e}"))?;
        if !status.success() {
            let _ = std::fs::remove_file(&tmp);
            return Err(format!("jit clang exited with {status}"));
        }
        if dll.is_file() {
            let _ = std::fs::remove_file(&tmp);
        } else if let Err(error) = std::fs::rename(&tmp, &dll) {
            let _ = std::fs::remove_file(&tmp);
            if !dll.is_file() {
                return Err(format!("jit publish: {error}"));
            }
        }
        // clang -shared also emits an import library beside the DLL. The
        // loaded image is self-contained, so that file is just cache litter.
        let _ = std::fs::remove_file(dir.join(format!("{stem}-{}.lib", std::process::id())));
    }

    let library = unsafe { Library::new(&dll).map_err(|e| format!("jit load: {e}"))? };
    let mut kernels = HashMap::new();
    for name in entries {
        // Only scalar entries may be published. Otherwise a caller could
        // reach an aggregate-taking helper through the scalar kernel ABI
        // (see the contract above).
        let Some(function) = functions.iter().find(|f| &f.name == name) else { continue };
        if !jit_entry_is_scalar_kernel(&function.signature) { continue; }
        let symbol = format!("ucell_{name}\0");
        if let Ok(kernel) = unsafe { library.get::<Kernel>(symbol.as_bytes()) } {
            kernels.insert(name.clone(), *kernel);
        }
    }
    if kernels.is_empty() {
        return Err("jit image exports no kernels".into());
    }
    Ok(Image {
        _library: library,
        kernels,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use ucellc_mir::sum_layout::ValueShape as S;

    fn owned_carrier() -> S {
        S::Struct {
            name: "__ucell_owned_test".into(),
            fields: vec![("__ucell_heap_bytes".into(), S::U64)],
        }
    }
    fn heap_carrier() -> S {
        S::Struct {
            name: "__ucell_heap_test".into(),
            fields: vec![("__ucell_heap_bytes".into(), S::Binary)],
        }
    }

    #[test]
    fn scalar_kernel_entries_are_admitted() {
        let scalar = Signature { parameters: vec![S::U64, S::U64], result: Some(S::U64) };
        assert!(jit_entry_is_scalar_kernel(&scalar));
        // One-argument kernels keep working: the extra argument register is
        // ignored by the x86-64 ABI (`fib_pure` / `depth_walk` style).
        let single = Signature { parameters: vec![S::U64], result: Some(S::U64) };
        assert!(jit_entry_is_scalar_kernel(&single), "single-argument entry was excluded");
    }

    #[test]
    fn aggregate_entries_are_excluded_from_the_kernel_abi() {
        // A Heap carrier is portable, but it is still an aggregate parameter
        // and must not be called through the scalar kernel ABI.
        let heap = Signature { parameters: vec![heap_carrier(), S::U64], result: Some(S::U64) };
        assert!(!jit_entry_is_scalar_kernel(&heap));
        let direct = Signature { parameters: vec![owned_carrier(), S::U64], result: Some(S::U64) };
        assert!(!jit_entry_is_scalar_kernel(&direct));
        let chain = S::Enum {
            name: "OChain".into(),
            variants: vec![
                ("End".into(), None),
                ("Link".into(), Some(S::Struct {
                    name: "ONode".into(),
                    fields: vec![("value".into(), S::U64), ("next".into(), owned_carrier())],
                })),
            ],
        };
        let nested = Signature {
            parameters: vec![S::U64, S::U64],
            result: Some(S::Result(Box::new(chain), Box::new(S::HeapText))),
        };
        assert!(
            !jit_entry_is_scalar_kernel(&nested),
            "a carrier nested inside a Result must veto the entry"
        );
        // An aggregate result alone vetoes the entry (`chain_build` style).
        let aggregate_result = Signature {
            parameters: vec![S::U64, S::U64],
            result: Some(S::Result(Box::new(S::U64), Box::new(S::HeapText))),
        };
        assert!(!jit_entry_is_scalar_kernel(&aggregate_result));
    }
}
