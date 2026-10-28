//! Provisional native module ABI. No Rust struct, String, Vec or panic crosses FFI.
use std::ffi::c_void;
pub const UCELL_ABI_MAJOR: u32 = 1;
pub const UCELL_ABI_MINOR: u32 = 1;
pub const UCELL_ABI_MAGIC: [u8; 8] = *b"UCELLABI";
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ActorHandle { pub slot: u64, pub generation: u64 }
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct ByteSpan { pub ptr: *const u8, pub len: usize }
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct MutableByteSpan { pub ptr: *mut u8, pub capacity: usize, pub written: usize }
#[repr(i32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuestStatus { Ok = 0, Invalid = 1, BufferTooSmall = 2, Failed = 3 }
/// Guest code must never retain host pointers after the function returns.
/// State/wire are length-bounded canonical byte arrays, never native struct pointers.
/// No exception/unwind may cross these functions.
pub type HandleMessage = unsafe extern "C" fn(
    context: *mut c_void, actor: ActorHandle, state: ByteSpan, message: ByteSpan,
    next_state: *mut MutableByteSpan, reply: *mut MutableByteSpan,
) -> i32;
pub type MigrateState = unsafe extern "C" fn(
    context: *mut c_void, old_state: ByteSpan, next_state: *mut MutableByteSpan,
) -> i32;
#[repr(C)]
#[derive(Clone, Copy)]
pub struct GuestV1 {
    pub magic: [u8; 8],
    pub abi_major: u32,
    pub abi_minor: u32,
    pub state_schema: u32,
    pub reserved: u32,
    /// Type identity encoded as two fixed-width C-compatible halves.
    pub state_type_lo: u64,
    pub state_type_hi: u64,
    pub context: *mut c_void,
    pub handle: Option<HandleMessage>,
    pub migrate: Option<MigrateState>,
}
pub type EntryPoint = unsafe extern "C" fn() -> *const GuestV1;
