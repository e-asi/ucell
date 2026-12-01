//! Native Rust extension (NIF) loader and C ABI bridge for `.cer`.
//!
//! A Rust `cdylib` crate exports:
//! - `#[no_mangle] pub extern "C" fn ucell_nif_abi_version() -> u32 { 1 }`
//! - `#[no_mangle] pub extern "C" fn ucell_nif_<func>(args: *const NifValue, argc: usize, out: *mut NifValue) -> i32`
//! - Optional: `#[no_mangle] pub extern "C" fn ucell_nif_free(ptr: *mut u8, len: usize)`
//!
//! String and Binary arguments are immutable borrows valid for the duration
//! of the call. A tagged String, Binary or error result must point to readable
//! storage until the VM has copied it. When the library exports a free callback,
//! the VM passes it each non-null result pointer exactly once, including on a
//! quota failure. A library without that callback manages its own output storage.
//! Managed callers bound the bytes copied into the VM. The native library
//! controls any allocations it makes inside the call.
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

type NifFn = unsafe extern "C" fn(*const NifValue, usize, *mut NifValue) -> i32;

struct LoadedNif {
    library: Library,
    free_fn: Option<unsafe extern "C" fn(*mut u8, usize)>,
    /// P2-02: Per-library resolved symbol cache avoiding per-call `format!` + `dlsym`.
    symbols: RwLock<HashMap<String, NifFn>>,
}

impl LoadedNif {
    fn resolve_symbol(&self, module: &str, func_name: &str) -> Result<NifFn, crate::Fault> {
        if let Some(&func) = self.symbols.read().unwrap_or_else(|p| p.into_inner()).get(func_name) {
            return Ok(func);
        }
        let symbol_name = format!("ucell_nif_{func_name}\0");
        let func: NifFn = unsafe {
            let sym: Symbol<NifFn> = self.library.get(symbol_name.as_bytes()).map_err(|_| {
                crate::Fault::InvalidPlan(format!(
                    "NIF symbol `ucell_nif_{func_name}` not found in `{module}`"
                ))
            })?;
            *sym
        };
        self.symbols
            .write()
            .unwrap_or_else(|p| p.into_inner())
            .insert(func_name.to_owned(), func);
        Ok(func)
    }
}

// SAFETY: Loaded C ABI libraries and function pointers are immutable after load.
unsafe impl Send for LoadedNif {}
unsafe impl Sync for LoadedNif {}

fn registry() -> &'static RwLock<HashMap<String, Arc<LoadedNif>>> {
    static REG: OnceLock<RwLock<HashMap<String, Arc<LoadedNif>>>> = OnceLock::new();
    REG.get_or_init(|| RwLock::new(HashMap::new()))
}

/// Explicit NIF lookup isolation policy per `CodeImage::release_id` (`AUD-06`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NifBindingPolicy {
    /// Only resolve NIFs explicitly registered for this `release_id`; never fall back to global.
    Strict,
    /// Prefer `release_id`-scoped NIFs, falling back to legacy global registry when absent.
    GlobalShared,
    /// Disallow all NIF calls for this `release_id`.
    Disabled,
}

type ScopedKey = ([u8; 32], String);

fn scoped_registry() -> &'static RwLock<HashMap<ScopedKey, Arc<LoadedNif>>> {
    static SCOPED: OnceLock<RwLock<HashMap<ScopedKey, Arc<LoadedNif>>>> = OnceLock::new();
    SCOPED.get_or_init(|| RwLock::new(HashMap::new()))
}

fn policy_registry() -> &'static RwLock<HashMap<[u8; 32], NifBindingPolicy>> {
    static POLICIES: OnceLock<RwLock<HashMap<[u8; 32], NifBindingPolicy>>> = OnceLock::new();
    POLICIES.get_or_init(|| RwLock::new(HashMap::new()))
}

/// Explicitly configure the NIF binding policy for a `CodeImage::release_id` (`AUD-06`).
pub fn set_image_policy(release_id: [u8; 32], policy: NifBindingPolicy) {
    policy_registry()
        .write()
        .unwrap_or_else(|p| p.into_inner())
        .insert(release_id, policy);
}

/// Query the explicit NIF binding policy configured for a `CodeImage::release_id`.
pub fn image_policy(release_id: [u8; 32]) -> Option<NifBindingPolicy> {
    policy_registry()
        .read()
        .unwrap_or_else(|p| p.into_inner())
        .get(&release_id)
        .copied()
}

fn load_nif_library(module: &str, lib_path: &Path) -> Result<Arc<LoadedNif>, String> {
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
    Ok(Arc::new(LoadedNif { library, free_fn, symbols: RwLock::new(HashMap::new()) }))
}

/// Load a compiled Rust `cdylib` (`.dll` / `.so` / `.dylib`) and register it under `module`.
pub fn register_library(module: &str, lib_path: &Path) -> Result<(), String> {
    let loaded = load_nif_library(module, lib_path)?;
    let previous = {
        let mut guard = registry().write().unwrap_or_else(|p| p.into_inner());
        guard.insert(module.to_owned(), loaded)
    };
    drop(previous);
    Ok(())
}

/// Register a NIF library isolated to a specific `CodeImage::release_id` (`AUD-14`).
/// Any replaced handle is dropped strictly outside the registry write lock.
pub fn register_library_for_image(
    release_id: [u8; 32],
    module: &str,
    lib_path: &Path,
) -> Result<(), String> {
    let loaded = load_nif_library(module, lib_path)?;
    let previous = {
        let mut guard = scoped_registry().write().unwrap_or_else(|p| p.into_inner());
        guard.insert((release_id, module.to_owned()), loaded)
    };
    drop(previous);
    Ok(())
}

/// Unregister every NIF bound to a retired `CodeImage::release_id`, dropping
/// native library handles strictly outside the write lock (`AUD-14`).
pub fn unregister_image_libraries(release_id: [u8; 32]) -> usize {
    let removed: Vec<Arc<LoadedNif>> = {
        let mut guard = scoped_registry().write().unwrap_or_else(|p| p.into_inner());
        let keys: Vec<ScopedKey> = guard
            .keys()
            .filter(|(rid, _)| *rid == release_id)
            .cloned()
            .collect();
        keys.into_iter().filter_map(|k| guard.remove(&k)).collect()
    };
    policy_registry()
        .write()
        .unwrap_or_else(|p| p.into_inner())
        .remove(&release_id);
    let count = removed.len();
    drop(removed);
    count
}

fn lookup_in_registries<T: Clone>(
    scoped: &HashMap<ScopedKey, T>,
    policies: &HashMap<[u8; 32], NifBindingPolicy>,
    global: &HashMap<String, T>,
    release_id: Option<[u8; 32]>,
    module: &str,
) -> Option<T> {
    if let Some(rid) = release_id {
        match policies.get(&rid).copied() {
            Some(NifBindingPolicy::Disabled) => return None,
            Some(NifBindingPolicy::Strict) => {
                return scoped.get(&(rid, module.to_owned())).cloned();
            }
            Some(NifBindingPolicy::GlobalShared) => {
                if let Some(found) = scoped.get(&(rid, module.to_owned())) {
                    return Some(found.clone());
                }
                return global.get(module).cloned();
            }
            None => {
                if let Some(found) = scoped.get(&(rid, module.to_owned())) {
                    return Some(found.clone());
                }
                // Default fallback guard: if this release_id has ANY scoped NIF registered,
                // do not silently fall back to the legacy global registry.
                if scoped.keys().any(|(k_rid, _)| *k_rid == rid) {
                    return None;
                }
            }
        }
    }
    global.get(module).cloned()
}

fn lookup_loaded(release_id: Option<[u8; 32]>, module: &str) -> Option<Arc<LoadedNif>> {
    let scoped = scoped_registry().read().unwrap_or_else(|p| p.into_inner());
    let policies = policy_registry().read().unwrap_or_else(|p| p.into_inner());
    let global = registry().read().unwrap_or_else(|p| p.into_inner());
    lookup_in_registries(&scoped, &policies, &global, release_id, module)
}

/// Read-only argument views stay valid until the native function returns.
pub(crate) enum Argument<'a> {
    I64(i64),
    U64(u64),
    F64(u64),
    Bool(bool),
    String(&'a str),
    Binary(&'a [u8]),
}
impl<'a> Argument<'a> {
    pub(crate) fn from_value(value: &'a Value) -> Result<Self, crate::Fault> {
        match value {
            Value::I64(v) => Ok(Self::I64(*v)),
            Value::U64(v) => Ok(Self::U64(*v)),
            Value::Float(FloatValue::F64(bits)) => Ok(Self::F64(*bits)),
            Value::Bool(v) => Ok(Self::Bool(*v)),
            Value::Text(s) => Ok(Self::String(s)),
            Value::Bytes(b) => Ok(Self::Binary(b)),
            _ => Err(crate::Fault::InvalidPlan("unsupported NIF argument type".into())),
        }
    }
    fn abi(&self) -> NifValue {
        let (tag, data, len) = match self {
            Self::I64(v) => (TAG_I64, *v as u64, 0),
            Self::U64(v) => (TAG_U64, *v, 0),
            Self::F64(bits) => (TAG_F64, *bits, 0),
            Self::Bool(v) => (TAG_BOOL, u64::from(*v), 0),
            Self::String(s) => (TAG_STRING, s.as_ptr() as u64, s.len()),
            Self::Binary(b) => (TAG_BINARY, b.as_ptr() as u64, b.len()),
        };
        NifValue { tag, _pad: 0, data, len: len as u64 }
    }
}

/// Invoke a registered NIF function using the unmetered embedding API.
pub fn invoke(module: &str, func_name: &str, args: &[Value]) -> Result<Option<Value>, String> {
    invoke_bounded(module, func_name, args.iter().map(Argument::from_value), usize::MAX)
        .map_err(|fault| match fault {
            crate::Fault::InvalidPlan(message) | crate::Fault::InvalidValue(message) => message,
            other => format!("{other:?}"),
        })
}

pub(crate) fn invoke_bounded<'a>(
    module: &str, func_name: &str,
    args: impl ExactSizeIterator<Item=Result<Argument<'a>, crate::Fault>>,
    max_return_bytes: usize,
) -> Result<Option<Value>, crate::Fault> {
    invoke_bounded_for_image(None, module, func_name, args, max_return_bytes)
}

pub(crate) fn invoke_bounded_for_image<'a>(
    release_id: Option<[u8; 32]>,
    module: &str, func_name: &str,
    args: impl ExactSizeIterator<Item=Result<Argument<'a>, crate::Fault>>,
    max_return_bytes: usize,
) -> Result<Option<Value>, crate::Fault> {
    use crate::Fault;
    let loaded = lookup_loaded(release_id, module)
        .ok_or_else(|| Fault::InvalidPlan(format!("NIF module `{module}` is not loaded")))?;

    let sym = loaded.resolve_symbol(module, func_name)?;
    invoke_resolved(&loaded, sym, module, func_name, args, max_return_bytes)
}

const SMALL_NIF_ARGS: usize = 8;

/// Invoke a pre-resolved NIF function pointer using a stack buffer for <=8 args (`AUD-16`).
fn invoke_resolved<'a>(
    loaded: &LoadedNif,
    sym: NifFn,
    module: &str,
    func_name: &str,
    args: impl ExactSizeIterator<Item = Result<Argument<'a>, crate::Fault>>,
    max_return_bytes: usize,
) -> Result<Option<Value>, crate::Fault> {
    use crate::Fault;
    let argc = args.len();
    let mut out = NifValue::default();
    let status = if argc <= SMALL_NIF_ARGS {
        let mut stack_args = [NifValue::default(); SMALL_NIF_ARGS];
        let mut count = 0usize;
        for arg in args {
            stack_args[count] = arg?.abi();
            count += 1;
        }
        unsafe { sym(stack_args.as_ptr(), count, &mut out) }
    } else {
        let mut c_args = Vec::new();
        c_args.try_reserve_exact(argc).map_err(|_| Fault::MemoryExceeded)?;
        for arg in args {
            c_args.push(arg?.abi());
        }
        let s = unsafe { sym(c_args.as_ptr(), c_args.len(), &mut out) };
        drop(c_args);
        s
    };
    decode_result(module, func_name, status, out, loaded.free_fn, max_return_bytes)
}

/// Pre-resolved direct-dispatch NIF table pinning each library's `Arc<LoadedNif>` (`AUD-16`).
/// Eliminates registry & symbol-cache locks on steady-state NIF invocations.
#[derive(Default)]
pub struct NifFunctionTable {
    entries: Vec<(Arc<LoadedNif>, NifFn, String, String)>,
}

impl NifFunctionTable {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn bind(
        &mut self,
        release_id: Option<[u8; 32]>,
        module: &str,
        func_name: &str,
    ) -> Result<usize, crate::Fault> {
        let loaded = lookup_loaded(release_id, module)
            .ok_or_else(|| crate::Fault::InvalidPlan(format!("NIF module `{module}` is not loaded")))?;
        let sym = loaded.resolve_symbol(module, func_name)?;
        let id = self.entries.len();
        self.entries
            .push((loaded, sym, module.to_owned(), func_name.to_owned()));
        Ok(id)
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn invoke_id(
        &self,
        id: usize,
        args: &[Value],
        max_return_bytes: usize,
    ) -> Result<Option<Value>, crate::Fault> {
        let (loaded, sym, module, func_name) = self
            .entries
            .get(id)
            .ok_or_else(|| crate::Fault::InvalidPlan(format!("invalid NIF function id {id}")))?;
        invoke_resolved(
            loaded,
            *sym,
            module,
            func_name,
            args.iter().map(Argument::from_value),
            max_return_bytes,
        )
    }
}

struct ReturnedBuffer {
    pointer: *mut u8,
    length: usize,
    free: Option<unsafe extern "C" fn(*mut u8, usize)>,
}
impl Drop for ReturnedBuffer {
    fn drop(&mut self) {
        if let Some(free) = self.free {
            if !self.pointer.is_null() { unsafe { free(self.pointer, self.length) }; }
        }
    }
}

// Called with buffers from a trusted NIF while its library is pinned. The
// guard releases tagged buffers on every failure, including quota errors.
fn decode_result(module: &str, name: &str, status: i32, out: NifValue,
    free: Option<unsafe extern "C" fn(*mut u8, usize)>, limit: usize,
) -> Result<Option<Value>, crate::Fault> {
    use crate::Fault;
    if matches!(out.tag, TAG_STRING | TAG_BINARY | TAG_ERROR) {
        let length = usize::try_from(out.len).map_err(|_| Fault::MemoryExceeded)?;
        let buffer = ReturnedBuffer { pointer: out.data as *mut u8, length, free };
        if length > limit || length > isize::MAX as usize { return Err(Fault::MemoryExceeded); }
        let bytes = if length == 0 { &[][..] }
            else if buffer.pointer.is_null() { return Err(Fault::InvalidPlan("NIF returned a null nonempty buffer".into())); }
            else { unsafe { std::slice::from_raw_parts(buffer.pointer, length) } };
        if out.tag == TAG_ERROR || (status != 0 && out.tag == TAG_STRING) {
            // Invalid UTF-8 can expand to a three-byte replacement character.
            let size = bytes.utf8_chunks().try_fold(0usize, |size, chunk|
                size.checked_add(chunk.valid().len())?.checked_add(if chunk.invalid().is_empty(){0}else{3}));
            let size = size.filter(|&size|size <= limit).ok_or(Fault::MemoryExceeded)?;
            let mut message = String::new();
            message.try_reserve_exact(size).map_err(|_| Fault::MemoryExceeded)?;
            for chunk in bytes.utf8_chunks() {
                message.push_str(chunk.valid());
                if !chunk.invalid().is_empty() { message.push(char::REPLACEMENT_CHARACTER); }
            }
            return Err(Fault::InvalidPlan(message));
        }
        if status == 0 {
            if out.tag == TAG_STRING {
                let text = std::str::from_utf8(bytes).map_err(|_|
                    Fault::InvalidPlan(format!("NIF `{module}:{name}` returned invalid UTF-8")))?;
                let mut result = String::new();
                result.try_reserve_exact(length).map_err(|_| Fault::MemoryExceeded)?;
                result.push_str(text);
                return Ok(Some(Value::Text(result)));
            }
            let mut result = Vec::new();
            result.try_reserve_exact(length).map_err(|_| Fault::MemoryExceeded)?;
            result.extend_from_slice(bytes);
            return Ok(Some(Value::Bytes(result.into())));
        }
    }
    if status != 0 {
        return Err(Fault::InvalidPlan(format!("NIF `{module}:{name}` failed with status {status}")));
    }
    match out.tag {
        TAG_VOID => Ok(None),
        TAG_I64 => Ok(Some(Value::I64(out.data as i64))),
        TAG_U64 => Ok(Some(Value::U64(out.data))),
        TAG_F64 => Ok(Some(Value::Float(FloatValue::F64(out.data)))),
        TAG_BOOL => Ok(Some(Value::Bool(out.data != 0))),
        other => Err(Fault::InvalidPlan(format!("NIF `{module}:{name}` returned unknown tag {other}"))),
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn native_results_are_bounded_and_freed_on_every_return() {
        static RELEASED: AtomicUsize = AtomicUsize::new(0);
        unsafe extern "C" fn release(pointer: *mut u8, length: usize) {
            unsafe { drop(Box::from_raw(std::ptr::slice_from_raw_parts_mut(pointer, length))); }
            RELEASED.fetch_add(1, Ordering::Relaxed);
        }
        let result = |tag, status, payload: &[u8], limit| {
            let data = Box::into_raw(payload.to_vec().into_boxed_slice()) as *mut u8;
            let out = NifValue {tag, _pad:0, data:data as u64, len:payload.len() as u64};
            decode_result("test","buffer",status,out,Some(release),limit)
        };
        for tag in [TAG_STRING,TAG_BINARY,TAG_ERROR] {
            assert_eq!(result(tag,0,b"abcd",3),Err(crate::Fault::MemoryExceeded));
        }
        assert_eq!(result(TAG_ERROR,1,&[0xff],2),Err(crate::Fault::MemoryExceeded));
        assert_eq!(result(TAG_ERROR,1,&[0xff],3),Err(crate::Fault::InvalidPlan("�".into())));
        assert_eq!(result(TAG_STRING,0,b"abc",3),Ok(Some(Value::Text("abc".into()))));
        assert!(matches!(result(TAG_BINARY,2,b"x",1),Err(crate::Fault::InvalidPlan(_))));
        assert_eq!(result(TAG_BINARY,0,b"",0),Ok(Some(Value::Bytes(Vec::new().into()))));
        assert_eq!(RELEASED.load(Ordering::Relaxed),8);
    }
}

#[cfg(test)]
mod isolation_tests {
    use super::*;

    #[test]
    fn scoped_nif_registry_isolates_images_and_unregisters_cleanly() {
        let img_a = [0xAAu8; 32];
        let img_b = [0xBBu8; 32];
        // Non-existent library fails cleanly without polluting registry.
        assert!(register_library_for_image(img_a, "missing_mod", Path::new("/nonexistent/lib.so")).is_err());
        assert!(lookup_loaded(Some(img_a), "missing_mod").is_none());
        assert!(lookup_loaded(Some(img_b), "missing_mod").is_none());
        assert_eq!(unregister_image_libraries(img_a), 0);
        assert_eq!(unregister_image_libraries(img_b), 0);
    }

    #[test]
    fn strict_release_isolation_blocks_global_fallback_when_image_is_scoped() {
        let img_v1 = [0x11u8; 32];
        let img_v2 = [0x22u8; 32];
        let img_unscoped = [0x33u8; 32];

        let mut scoped: HashMap<ScopedKey, &str> = HashMap::new();
        let mut global: HashMap<String, &str> = HashMap::new();
        global.insert("crypto".to_owned(), "global_crypto");
        global.insert("math".to_owned(), "global_math");
        scoped.insert((img_v1, "crypto".to_owned()), "v1_crypto");
        scoped.insert((img_v2, "crypto".to_owned()), "v2_crypto");

        let mut policies: HashMap<[u8; 32], NifBindingPolicy> = HashMap::new();
        // Default implicit behavior: scoped images resolve own version and block global fallback.
        assert_eq!(lookup_in_registries(&scoped, &policies, &global, Some(img_v1), "crypto"), Some("v1_crypto"));
        assert_eq!(lookup_in_registries(&scoped, &policies, &global, Some(img_v2), "crypto"), Some("v2_crypto"));
        assert_eq!(lookup_in_registries(&scoped, &policies, &global, Some(img_v1), "math"), None);
        assert_eq!(lookup_in_registries(&scoped, &policies, &global, Some(img_unscoped), "math"), Some("global_math"));
        assert_eq!(lookup_in_registries(&scoped, &policies, &global, None, "crypto"), Some("global_crypto"));

        // Explicit AUD-06 policies:
        // 1) Strict blocks global fallback even when zero scoped NIFs are registered.
        policies.insert(img_unscoped, NifBindingPolicy::Strict);
        assert_eq!(lookup_in_registries(&scoped, &policies, &global, Some(img_unscoped), "math"), None);
        // 2) GlobalShared allows fallback to global even when other scoped NIFs exist.
        policies.insert(img_v1, NifBindingPolicy::GlobalShared);
        assert_eq!(lookup_in_registries(&scoped, &policies, &global, Some(img_v1), "crypto"), Some("v1_crypto"));
        assert_eq!(lookup_in_registries(&scoped, &policies, &global, Some(img_v1), "math"), Some("global_math"));
        // 3) Disabled blocks both scoped and global NIFs.
        policies.insert(img_v2, NifBindingPolicy::Disabled);
        assert_eq!(lookup_in_registries(&scoped, &policies, &global, Some(img_v2), "crypto"), None);
        assert_eq!(lookup_in_registries(&scoped, &policies, &global, Some(img_v2), "math"), None);
    }
}
