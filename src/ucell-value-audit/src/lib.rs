//! Diagnostic replacement staticlib for the native DLL only. Never link into a
//! host that has its own allocator. System allocation policy stays unchanged.
#![deny(unsafe_op_in_unsafe_fn)]
use std::alloc::{GlobalAlloc,Layout,System};
pub use ucell_value_runtime::*;
struct AuditedSystem;
#[global_allocator]
static ALLOCATOR:AuditedSystem=AuditedSystem;
// SAFETY: System receives the exact original Layout and owns every allocation.
unsafe impl GlobalAlloc for AuditedSystem {
    unsafe fn alloc(&self,layout:Layout)->*mut u8 {
        let pointer=unsafe{System.alloc(layout)};audit::rust_allocated(pointer,layout.size());pointer
    }
    unsafe fn alloc_zeroed(&self,layout:Layout)->*mut u8 {
        let pointer=unsafe{System.alloc_zeroed(layout)};audit::rust_allocated(pointer,layout.size());pointer
    }
    unsafe fn dealloc(&self,pointer:*mut u8,layout:Layout){
        audit::rust_released(pointer);unsafe{System.dealloc(pointer,layout);}
    }
    unsafe fn realloc(&self,pointer:*mut u8,layout:Layout,size:usize)->*mut u8 {
        // Retire the ownership event before System can release/reuse the old
        // address on another thread. Failed realloc restores its ownership.
        audit::rust_released(pointer);
        let next=unsafe{System.realloc(pointer,layout,size)};
        if next.is_null(){audit::rust_allocated(pointer,layout.size());}
        else{audit::rust_allocated(next,size);}
        next
    }
}
