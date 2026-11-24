//! Native Rust extension (NIF) loader and C ABI bridge for `.cer`.
//!
//! A Rust `cdylib` crate exports:
//! - `#[no_mangle] pub extern "C" fn ucell_nif_abi_version() -> u32 { 1 }`
//! - `#[no_mangle] pub extern "C" fn ucell_nif_<func>(args: *const NifValue, argc: usize, out: *mut NifValue) -> i32`
//! - Optional: `#[no_mangle] pub extern "C" fn ucell_nif_free(ptr: *mut u8, len: usize)`
use libloading::{Library, Symbol};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, OnceLock, RwLock};
use ucellc_mir::sum_layout::{FloatValue, Value};

pub const NIF_ABI_VERSION: u32 = 1;
pub const NIF_PREFIX: &str = "__ucell_nif__";

pub const TAG_VOID: u32 = 0;
pub const TAG_I64: u32 = 1;
pub const TAG_U64: u32 = 2;
pub const TAG_F64: u32 = 3;
pub const TAG_BOOL: u32 = 4;
pub const TAG_STRING: u32 = 5;
pub const TAG_BINARY: u32 = 6;
pub const TAG_ERROR: u32 = 255;

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct NifValue {
    pub tag: u32,
    pub _pad: u32,
    pub data: u64,
    pub len: u64,
}

impl Default for NifValue {
    fn default() -> Self {
        Self { tag: TAG_VOID, _pad: 0, data: 0, len: 0 }
    }
}

pub fn parse_nif_callee(name: &str) -> Option<(&str, &str)> {
    let rest = name.strip_prefix(NIF_PREFIX)?;
    let (module, func) = rest.split_once("__")?;
    if module.is_empty() || func.is_empty() {
        return None;
    }
    Some((module, func))
}

struct LoadedNif {
    library: Library,
    free_fn: Option<unsafe extern "C" fn(*mut u8, usize)>,
}

// SAFETY: Loaded C ABI libraries and function pointers are immutable after load.
unsafe impl Send for LoadedNif {}
unsafe impl Sync for LoadedNif {}

fn registry() -> &'static RwLock<HashMap<String, Arc<LoadedNif>>> {
    static REG: OnceLock<RwLock<HashMap<String, Arc<LoadedNif>>>> = OnceLock::new();
    REG.get_or_init(|| RwLock::new(HashMap::new()))
}

/// Load a compiled Rust `cdylib` (`.dll` / `.so` / `.dylib`) and register it under `module`.
pub fn register_library(module: &str, lib_path: &Path) -> Result<(), String> {
    if !lib_path.is_file() {
        return Err(format!("NIF library not found: {}", lib_path.display()));
    }
    // SAFETY: Caller points to a trusted native library built for this host.
    let library = unsafe { Library::new(lib_path) }
        .map_err(|e| format!("failed to load NIF `{module}` ({}): {e}", lib_path.display()))?;
    let abi_version = unsafe {
        let sym: Symbol<unsafe extern "C" fn() -> u32> = library
            .get(b"ucell_nif_abi_version\0")
            .map_err(|_| format!("NIF `{module}` missing `ucell_nif_abi_version` symbol"))?;
        sym()
    };
    if abi_version != NIF_ABI_VERSION {
        return Err(format!(
            "NIF `{module}` ABI version mismatch: expected {NIF_ABI_VERSION}, got {abi_version}"
        ));
    }
    let free_fn = unsafe {
        library
            .get::<unsafe extern "C" fn(*mut u8, usize)>(b"ucell_nif_free\0")
            .ok()
            .map(|sym| *sym)
    };
    let loaded = Arc::new(LoadedNif { library, free_fn });
    let mut guard = registry().write().unwrap_or_else(|p| p.into_inner());
    guard.insert(module.to_owned(), loaded);
    Ok(())
}

/// Invoke a registered NIF function `ucell_nif_<func_name>`.
pub fn invoke(module: &str, func_name: &str, args: &[Value]) -> Result<Option<Value>, String> {
    let loaded = {
        let guard = registry().read().unwrap_or_else(|p| p.into_inner());
        guard.get(module).cloned()
    }
    .ok_or_else(|| format!("NIF module `{module}` is not loaded"))?;

    let mut owned_bufs: Vec<Vec<u8>> = Vec::new();
    let mut c_args: Vec<NifValue> = Vec::with_capacity(args.len());
    for arg in args {
        match arg {
            Value::I64(v) => c_args.push(NifValue { tag: TAG_I64, _pad: 0, data: *v as u64, len: 0 }),
            Value::U64(v) => c_args.push(NifValue { tag: TAG_U64, _pad: 0, data: *v, len: 0 }),
            Value::Float(FloatValue::F64(bits)) => {
                c_args.push(NifValue { tag: TAG_F64, _pad: 0, data: *bits, len: 0 });
            }
            Value::Bool(b) => c_args.push(NifValue { tag: TAG_BOOL, _pad: 0, data: u64::from(*b), len: 0 }),
            Value::Text(s) => {
                owned_bufs.push(s.as_bytes().to_vec());
                let buf = owned_bufs.last().unwrap();
                c_args.push(NifValue {
                    tag: TAG_STRING,
                    _pad: 0,
                    data: buf.as_ptr() as u64,
                    len: buf.len() as u64,
                });
            }
            Value::Bytes(b) => {
                owned_bufs.push(b.clone());
                let buf = owned_bufs.last().unwrap();
                c_args.push(NifValue {
                    tag: TAG_BINARY,
                    _pad: 0,
                    data: buf.as_ptr() as u64,
                    len: buf.len() as u64,
                });
            }
            _ => return Err(format!("unsupported NIF argument type in `{module}:{func_name}`")),
        }
    }

    let symbol_name = format!("ucell_nif_{func_name}\0");
    let mut out = NifValue::default();
    let status = unsafe {
        let sym: Symbol<unsafe extern "C" fn(*const NifValue, usize, *mut NifValue) -> i32> =
            loaded
                .library
                .get(symbol_name.as_bytes())
                .map_err(|_| format!("NIF symbol `ucell_nif_{func_name}` not found in `{module}`"))?;
        sym(c_args.as_ptr(), c_args.len(), &mut out)
    };
    drop(owned_bufs);

    let read_buf = |ptr_val: u64, len: u64| -> Vec<u8> {
        if ptr_val == 0 || len == 0 {
            return Vec::new();
        }
        let slice = unsafe { std::slice::from_raw_parts(ptr_val as *const u8, len as usize) };
        let copied = slice.to_vec();
        if let Some(free_fn) = loaded.free_fn {
            unsafe { free_fn(ptr_val as *mut u8, len as usize); }
        }
        copied
    };

    if status != 0 || out.tag == TAG_ERROR {
        let msg = if out.tag == TAG_ERROR || out.tag == TAG_STRING {
            String::from_utf8_lossy(&read_buf(out.data, out.len)).into_owned()
        } else {
            format!("NIF `{module}:{func_name}` failed with status {status}")
        };
        return Err(msg);
    }

    match out.tag {
        TAG_VOID => Ok(None),
        TAG_I64 => Ok(Some(Value::I64(out.data as i64))),
        TAG_U64 => Ok(Some(Value::U64(out.data))),
        TAG_F64 => Ok(Some(Value::Float(FloatValue::F64(out.data)))),
        TAG_BOOL => Ok(Some(Value::Bool(out.data != 0))),
        TAG_STRING => {
            let bytes = read_buf(out.data, out.len);
            let s = String::from_utf8(bytes)
                .map_err(|_| format!("NIF `{module}:{func_name}` returned invalid UTF-8"))?;
            Ok(Some(Value::Text(s)))
        }
        TAG_BINARY => Ok(Some(Value::Bytes(read_buf(out.data, out.len)))),
        other => Err(format!("NIF `{module}:{func_name}` returned unknown tag {other}")),
    }
}

/// Build (via `cargo build --release` when `Cargo.toml` is present) and load all
/// NIFs declared in `ucell.config`'s `{nifs, [{name, "dir"}]}`.
pub fn build_and_load_nifs(root: &Path, nifs: &[(String, PathBuf)], build: bool) -> Result<usize, String> {
    let mut loaded = 0usize;
    for (name, rel_path) in nifs {
        let dir = root.join(rel_path);
        let lib_path = if dir.is_file() {
            dir
        } else {
            if build && dir.join("Cargo.toml").is_file() {
                let out = Command::new("cargo")
                    .arg("build")
                    .arg("--release")
                    .current_dir(&dir)
                    .output()
                    .map_err(|e| format!("failed to run cargo build for NIF `{name}`: {e}"))?;
                if !out.status.success() {
                    let stderr = String::from_utf8_lossy(&out.stderr);
                    return Err(format!("cargo build for NIF `{name}` failed:\n{}", stderr.trim()));
                }
            }
            find_cdylib(&dir, name)?
        };
        register_library(name, &lib_path)?;
        loaded += 1;
    }
    Ok(loaded)
}

fn find_cdylib(dir: &Path, name: &str) -> Result<PathBuf, String> {
    let release_dir = dir.join("target").join("release");
    let lib_name = name.replace('-', "_");
    let candidates = if cfg!(windows) {
        vec![format!("{lib_name}.dll")]
    } else if cfg!(target_os = "macos") {
        vec![format!("lib{lib_name}.dylib")]
    } else {
        vec![format!("lib{lib_name}.so")]
    };
    for file in &candidates {
        let p = release_dir.join(file);
        if p.is_file() {
            return Ok(p);
        }
    }
    Err(format!(
        "built NIF cdylib for `{name}` not found in {}",
        release_dir.display()
    ))
}
