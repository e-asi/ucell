//! Native library loading with pin-scoped exports.
//! NOTE: a trusted, immutable, private staging directory is REQUIRED.
//! The file hash check is not sufficient protection against path-race attacks.
use libloading::{Library, Symbol};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use ucell_abi::{EntryPoint, GuestV1, UCELL_ABI_MAGIC, UCELL_ABI_MAJOR, UCELL_ABI_MINOR,
    AsyncEntryPoint, GuestAsyncV1, UCELL_ASYNC_MAGIC, UCELL_ASYNC_MAJOR, UCELL_ASYNC_MINOR};
use ucell_code_lifetime::CodeImage;

#[derive(Debug)]
pub enum LoadError {
    Io(std::io::Error),
    Library(libloading::Error),
    InvalidPath, HashMismatch, AbiMismatch, MissingEntry,
}
impl From<std::io::Error> for LoadError {
    fn from(value: std::io::Error) -> Self { Self::Io(value) }
}
impl From<libloading::Error> for LoadError {
    fn from(value: libloading::Error) -> Self { Self::Library(value) }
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
        let path = path.canonicalize()?;
        if !path.is_absolute() || !path.is_file() || path.symlink_metadata()?.file_type().is_symlink() {
            return Err(LoadError::InvalidPath);
        }
        let actual: [u8; 32] = Sha256::digest(std::fs::read(&path)?).into();
        if actual != expected_sha256 { return Err(LoadError::HashMismatch); }
        // SAFETY: Caller establishes immutable trusted path/dependencies. This
        // check by itself is NOT a full solution for TOCTOU or DLL search paths.
        let library = unsafe { Library::new(&path)? };
        Ok(Self { _library: library, path })
    }
    pub fn path(&self) -> &Path { &self.path }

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

/// The CodeImage is the lifetime root for native code. All native user work
/// must clone this guard BEFORE acquiring any function pointer, not after.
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
