//! Native library loading with pin-scoped exports.
//! NOTE: a trusted, immutable, private staging directory is REQUIRED.
//! The file hash check is not sufficient protection against path-race attacks.
use libloading::{Library, Symbol};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::io::Read;
use std::sync::Arc;
use ucell_abi::{EntryPoint, GuestV1, UCELL_ABI_MAGIC, UCELL_ABI_MAJOR, UCELL_ABI_MINOR,
    AsyncEntryPoint, GuestAsyncV1, UCELL_ASYNC_MAGIC, UCELL_ASYNC_MAJOR, UCELL_ASYNC_MINOR};
use ucell_code_lifetime::CodeImage;

#[derive(Debug)]
pub enum LoadError {
    Io(std::io::Error),
    Library(libloading::Error),
    InvalidPath, HashMismatch, AbiMismatch, MissingEntry, InvalidSymbol,
}
impl From<std::io::Error> for LoadError {
    fn from(value: std::io::Error) -> Self { Self::Io(value) }
}
impl From<libloading::Error> for LoadError {
    fn from(value: libloading::Error) -> Self { Self::Library(value) }
}


/// Hash a staged native image with fixed memory use. This verifies content
/// integrity only: the caller must still prevent replacement between hashing
/// and dynamic loading (and must authenticate native dependencies).
fn sha256_file(path: &Path) -> Result<[u8; 32], std::io::Error> {
    let mut file = std::fs::File::open(path)?;
    let mut digest = Sha256::new();
    let mut chunk = [0_u8; 64 * 1024];
    loop {
        let bytes = file.read(&mut chunk)?;
        if bytes == 0 { break; }
        digest.update(&chunk[..bytes]);
    }
    Ok(digest.finalize().into())
}

/// Reject a symlink at the supplied image path *before* canonicalization.
/// canonicalize() alone erases that evidence. An intermediate directory
/// symlink or a concurrent path substitution still requires a private,
/// immutable staging directory controlled by the caller.
fn canonical_trusted_file(path: &Path) -> Result<PathBuf, LoadError> {
    let supplied = std::fs::symlink_metadata(path)?;
    if supplied.file_type().is_symlink() || !supplied.file_type().is_file() {
        return Err(LoadError::InvalidPath);
    }
    let canonical = path.canonicalize()?;
    if !canonical.is_absolute() {
        return Err(LoadError::InvalidPath);
    }
    let target = std::fs::symlink_metadata(&canonical)?;
    if target.file_type().is_symlink() || !target.file_type().is_file() {
        return Err(LoadError::InvalidPath);
    }
    Ok(canonical)
}

fn valid_stackless_symbol_name(name:&str)->bool{
    name.len()<=256 && name.len()>"ucell_stackless_".len() &&
    name.starts_with("ucell_stackless_") &&
    name.bytes().all(|c|c.is_ascii_alphanumeric()||c==b'_')
}

pub struct NativeCode {
    _library: Library,
    path: PathBuf,
}
impl NativeCode {
    /// # Safety
    /// Caller must authenticate the image and its complete native dependency
    /// closure, enforce an inaccessible-to-untrusted-writers cache directory,
    /// ensure guest exports obey C ABI / non-unwind rules, and retain Arc guards
    /// for any callback, continuation, timer or destructor using guest code.
    /// A malicious native image can corrupt the entire host process.
    pub unsafe fn open_trusted(path: &Path, expected_sha256: [u8; 32]) -> Result<Self, LoadError> {
        let path = canonical_trusted_file(path)?;
        let actual = sha256_file(&path)?;
        if actual != expected_sha256 { return Err(LoadError::HashMismatch); }
        // SAFETY: Caller establishes immutable trusted path/dependencies. This
        // check by itself is NOT a full solution for TOCTOU or DLL search paths.
        let library = unsafe { Library::new(&path)? };
        Ok(Self { _library: library, path })
    }
    pub fn path(&self) -> &Path { &self.path }

    /// Resolve a compiler-generated private stackless Actor entry symbol.
    ///
    /// # Safety
    /// The caller must validate the release's signed function-to-symbol
    /// manifest AND frame-layout fingerprint, and hold the SAME CodeImage
    /// that owns this library for the lifetime of every NativeTask.
    /// A matching symbol name alone does not attest the ABI. This only
    /// prevents arbitrary symbol-name injection or accidental lookup.
    pub unsafe fn resolve_stackless_entry(
        &self,name:&str
    )->Result<unsafe extern "C" fn(*mut u8,*mut u32)->i32,LoadError>{
        if !valid_stackless_symbol_name(name){
            return Err(LoadError::InvalidSymbol);
        }
        let symbol:Symbol<'_,unsafe extern "C" fn(*mut u8,*mut u32)->i32>=
            unsafe{self._library.get(name.as_bytes())?};
        Ok(*symbol)
    }

    /// Loads the optional *separate* async ABI entry point. The native image
    /// is retained by the caller's CodeImage Arc; no native table/function
    /// pointer may escape this closure.
    ///
    /// # Safety
    /// The guest obeys the stateless serialized-frame ABI and must not retain
    /// host pointers, invoke external I/O before Host commit, or unwind.
    pub unsafe fn with_async_v1<R>(
        &self, f: impl FnOnce(&GuestAsyncV1) -> R,
    ) -> Result<R, LoadError> {
        let entry: Symbol<'_, AsyncEntryPoint> =
            unsafe { self._library.get(b"ucell_guest_async_v1\0")? };
        let table = unsafe { entry() };
        if table.is_null() { return Err(LoadError::MissingEntry); }
        let table = unsafe { &*table };
        if table.magic != UCELL_ASYNC_MAGIC ||
            table.abi_major != UCELL_ASYNC_MAJOR ||
            table.abi_minor != UCELL_ASYNC_MINOR ||
            table.reserved != 0 || table.resume.is_none() {
            return Err(LoadError::AbiMismatch);
        }
        Ok(f(table))
    }

    /// # Safety
    /// The native guest must obey the ABI. No pointer/function reference
    /// returned by the closure may be used after its CodeImage guard expires.
    /// The library's initializer MUST be side-effect-free.
    pub unsafe fn with_v1<R>(&self, f: impl FnOnce(&GuestV1) -> R) -> Result<R, LoadError> {
        let entry: Symbol<'_, EntryPoint> = unsafe { self._library.get(b"ucell_guest_v1\0")? };
        let table = unsafe { entry() };
        if table.is_null() { return Err(LoadError::MissingEntry); }
        let table = unsafe { &*table };
        if table.magic != UCELL_ABI_MAGIC || table.abi_major != UCELL_ABI_MAJOR
            || table.abi_minor != UCELL_ABI_MINOR || table.reserved != 0
            || table.handle.is_none() {
            return Err(LoadError::AbiMismatch);
        }
        Ok(f(table))
    }
}

/// Load a compiler-generated stackless Actor library without requiring
/// the unrelated GuestV1 table. The library stays owned by CodeImage.
///
/// # Safety
/// Only use with an immutable authenticated native artifact and trusted
/// complete dependency closure. The caller must separately check the
/// signed Handler symbol/ABI/fingerprint manifest before executing it.
/// This loader verifies only the staged file's SHA-256 and path boundary.
pub unsafe fn image_from_trusted_stackless_native(
    version:u64,release:[u8;32],schema:u32,
    path:&Path,expected_sha256:[u8;32],
)->Result<Arc<CodeImage>,LoadError>{
    let library=unsafe{NativeCode::open_trusted(path,expected_sha256)?};
    Ok(Arc::new(CodeImage::new(version,release,schema,library)))
}

/// The CodeImage is the lifetime root for native code. All native user work
/// must clone this guard BEFORE acquiring any function pointer, not after.
///
/// # Safety
///
/// The caller must ensure `path` names a native library built against the
/// same GuestV1 ABI and that `expected_sha256` was obtained from a trusted
/// source. Loading executes the library's initializers, so an unverified
/// path lets arbitrary code run in this process. The returned `Arc` must
/// stay alive for every function pointer taken from it; dropping the last
/// clone may unload the library.
pub unsafe fn image_from_trusted_native(
    version: u64, release: [u8; 32], schema: u32, type_id: u128,
    path: &Path, expected_sha256: [u8; 32],
) -> Result<Arc<CodeImage>, LoadError> {
    let library = unsafe { NativeCode::open_trusted(path, expected_sha256)? };
    unsafe { library.with_v1(|table| {
        if table.state_schema != schema ||
           table.state_type_lo != type_id as u64 ||
           table.state_type_hi != (type_id >> 64) as u64 {
            Err(LoadError::AbiMismatch)
        } else { Ok(()) }
    })? }?;
    Ok(Arc::new(CodeImage::new(version, release, schema, library)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn compiler_stackless_symbol_names_reject_injection_and_empty_suffix(){
        assert!(valid_stackless_symbol_name("ucell_stackless_actor_counter"));
        for name in ["", "ucell_stackless_", "ucell_guest_v1",
            "ucell_stackless_/tmp", "ucell_stackless_foo\\0bar",
            "ucell_stackless_actor-name"]{
            assert!(!valid_stackless_symbol_name(name));
        }
        assert!(!valid_stackless_symbol_name(
            &format!("ucell_stackless_{}", "a".repeat(300))
        ));
    }

    #[test]
    fn streaming_hash_matches_contiguous_hash_at_chunk_boundaries() {
        for size in [0, 1, 65535, 65536, 65537, 131073] {
            let payload: Vec<u8> = (0..size).map(|i| (i % 251) as u8).collect();
            let mut file = tempfile_path(size);
            file.write_all(&payload).unwrap();
            file.flush().unwrap();
            assert_eq!(
                sha256_file(&file.path).unwrap(),
                <[u8; 32]>::from(Sha256::digest(&payload)),
                "size {size}"
            );
        }
    }

    struct TempHashFile {
        path: PathBuf,
        file: Option<std::fs::File>,
    }

    impl TempHashFile {
        fn write_all(&mut self, bytes: &[u8]) -> std::io::Result<()> {
            self.file.as_mut().unwrap().write_all(bytes)
        }
        fn flush(&mut self) -> std::io::Result<()> {
            self.file.as_mut().unwrap().flush()
        }
    }

    impl Drop for TempHashFile {
        fn drop(&mut self) {
            // Windows cannot unlink an open file: close the handle first.
            drop(self.file.take());
            let _ = std::fs::remove_file(&self.path);
        }
    }

    fn tempfile_path(size: usize) -> TempHashFile {
        use std::fs::OpenOptions;
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let serial = NEXT.fetch_add(1, Ordering::Relaxed);
        let nonce = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let path = std::env::temp_dir().join(format!(
            "ucell-loader-hash-{}-{nonce}-{serial}-{size}.bin", std::process::id()
        ));
        let file = OpenOptions::new().write(true).create_new(true).open(&path).unwrap();
        TempHashFile { path, file: Some(file) }
    }

    #[test]
    fn trusted_image_path_rejects_directory_and_accepts_regular_file() {
        let mut file = tempfile_path(0);
        file.write_all(b"valid image bytes").unwrap();
        file.flush().unwrap();
        assert_eq!(canonical_trusted_file(&file.path).unwrap(),
            file.path.canonicalize().unwrap());
        assert!(matches!(canonical_trusted_file(&std::env::temp_dir()),
            Err(LoadError::InvalidPath)));
    }

    #[cfg(unix)]
    #[test]
    fn trusted_image_path_refuses_symlink_before_resolution() {
        use std::os::unix::fs::symlink;
        let source = tempfile_path(0);
        let link = source.path.with_extension("link");
        symlink(&source.path, &link).unwrap();
        assert!(matches!(canonical_trusted_file(&link),
            Err(LoadError::InvalidPath)));
        std::fs::remove_file(&link).unwrap();
    }

    #[test]
    fn streaming_hash_detects_same_length_payload_replacement() {
        let mut file = tempfile_path(0);
        file.write_all(b"before").unwrap();
        file.flush().unwrap();
        let original = sha256_file(&file.path).unwrap();
        std::fs::write(&file.path, b"after!").unwrap();
        assert_ne!(original, sha256_file(&file.path).unwrap());
    }

    #[test]
    fn streaming_hash_rejects_missing_files() {
        let missing = std::env::temp_dir().join(format!(
            "ucell-loader-missing-{}-{}.bin",
            std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()
        ));
        assert!(sha256_file(&missing).is_err());
    }
}
