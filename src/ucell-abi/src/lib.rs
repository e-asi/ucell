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


// Optional native stackless continuation extension. It has a DIFFERENT
// exported symbol and does not alter the layout of the synchronous GuestV1.
pub const UCELL_ASYNC_MAGIC:[u8;8]=*b"UCELASYN";
pub const UCELL_ASYNC_MAJOR:u32=1;
pub const UCELL_ASYNC_MINOR:u32=0;
pub const ASYNC_EVENT_START:u32=1;
pub const ASYNC_EVENT_CONTINUE:u32=2;
pub const ASYNC_EVENT_REPLY:u32=3;
pub const ASYNC_EVENT_TIMEOUT:u32=4;
pub const ASYNC_EVENT_CANCEL:u32=5;
pub const ASYNC_STEP_YIELD:u32=1;
pub const ASYNC_STEP_WAITING:u32=2;
pub const ASYNC_STEP_COMPLETE:u32=3;
pub const ASYNC_STEP_FAILED:u32=4;

/// All frame state is an owned canonical byte snapshot. No pointers into
/// guest memory may survive an ABI call. A pending CodeImage guard MUST
/// outlive every native frame/resume/cancellation callback.
#[repr(C)]
#[derive(Clone,Copy,Debug)]
pub struct NativeAsyncEvent{
 pub kind:u32,
 pub reserved:u32,
 pub request_id:u64,
 pub payload:ByteSpan,
}
#[repr(C)]
#[derive(Clone,Copy,Debug,Default)]
pub struct NativeAsyncOutcome{
 pub kind:u32,
 pub reserved:u32,
 pub request_id:u64,
}
/// Resume must be pure in relation to external I/O: effects are only
/// DESCRIBED in effect_out and dispatched by the Host after successful
/// commit. On BufferTooSmall it may be retried with the ORIGINAL frame.
/// It must not dereference null outputs and must not unwind across C ABI.
pub type NativeAsyncResume=unsafe extern "C" fn(
 context:*mut c_void,actor:ActorHandle,frame:ByteSpan,event:NativeAsyncEvent,
 next_frame:*mut MutableByteSpan,effect_out:*mut MutableByteSpan,
 result_out:*mut MutableByteSpan,outcome:*mut NativeAsyncOutcome
)->i32;
#[repr(C)]
#[derive(Clone,Copy)]
pub struct GuestAsyncV1{
 pub magic:[u8;8],
 pub abi_major:u32,
 pub abi_minor:u32,
 pub state_schema:u32,
 pub reserved:u32,
 pub state_type_lo:u64,
 pub state_type_hi:u64,
 pub context:*mut c_void,
 pub resume:Option<NativeAsyncResume>,
}
pub type AsyncEntryPoint=unsafe extern "C" fn()->*const GuestAsyncV1;
