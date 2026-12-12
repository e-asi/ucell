//! Host allocation policy. Small metadata uses MiMalloc; larger buffers use
//! System, retaining the measured multi-peer buffer throughput of that backend.
//! Embedding libraries do not register a global allocator.
#![deny(unsafe_op_in_unsafe_fn)]
use std::alloc::{GlobalAlloc, Layout, System};

pub const SMALL_LIMIT: usize = 512 * 1024;

// On Linux with transparent_hugepage/enabled=[madvise], mimalloc v2 defaults
// allow_thp=1 and issues MADV_HUGEPAGE on 32 MiB segments, causing 5-14 ms
// synchronous THP split/compaction stalls during 64 KiB page purges. Disable
// THP by default and widen purge_delay from 10 ms to 100 ms using *_default
// setters so explicit MIMALLOC_* environment overrides still win.
#[cfg(target_os = "linux")]
#[used]
#[unsafe(link_section = ".init_array")]
static INIT_MIMALLOC_OPTIONS: extern "C" fn() = {
    extern "C" fn init() {
        // Enum indices in mimalloc v2.3.2 (libmimalloc-sys 0.1.49):
        // mi_option_purge_delay = 15, mi_option_allow_thp = 37.
        const MI_OPTION_PURGE_DELAY: i32 = 15;
        const MI_OPTION_ALLOW_THP: i32 = 37;
        unsafe extern "C" {
            fn mi_option_set_default(option: i32, value: std::ffi::c_long);
            fn mi_option_set_enabled_default(option: i32, enable: bool);
        }
        unsafe {
            mi_option_set_enabled_default(MI_OPTION_ALLOW_THP, false);
            mi_option_set_default(MI_OPTION_PURGE_DELAY, 100);
        }
    }
    init
};
pub struct RuntimeAllocator;

/// Collect mimalloc's native report on the calling Observer thread.
pub fn observer_report()->String {
    use std::ffi::{c_char,c_void,CStr};
    unsafe extern "C" { fn mi_stats_print_out(out:extern "C" fn(*const c_char,*mut c_void),user:*mut c_void); }
    extern "C" fn append(msg:*const c_char,user:*mut c_void) {
        if msg.is_null(){return;}
        // mimalloc invokes this callback synchronously with a NUL-terminated message.
        let (buf,text)=unsafe{(&mut *user.cast::<Vec<u8>>(),CStr::from_ptr(msg).to_bytes())};
        let n=text.len().min(8192-buf.len());buf.extend_from_slice(&text[..n]);
    }
    let mut buf=Vec::with_capacity(8192);
    unsafe{mi_stats_print_out(append,(&mut buf as *mut Vec<u8>).cast())}
    String::from_utf8_lossy(&buf).into_owned()
}

// SAFETY: Both backends implement GlobalAlloc. Rust supplies the original
// allocation Layout to dealloc/realloc, so size selects the same backend even
// when ownership moves to another thread. No pointer headers are required.
unsafe impl GlobalAlloc for RuntimeAllocator {
    #[inline]
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if layout.size() <= SMALL_LIMIT {
            unsafe { mimalloc::MiMalloc.alloc(layout) }
        } else {
            unsafe { System.alloc(layout) }
        }
    }
    #[inline]
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        if layout.size() <= SMALL_LIMIT {
            unsafe { mimalloc::MiMalloc.alloc_zeroed(layout) }
        } else {
            unsafe { System.alloc_zeroed(layout) }
        }
    }
    #[inline]
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        if layout.size() <= SMALL_LIMIT {
            unsafe { mimalloc::MiMalloc.dealloc(ptr, layout) }
        } else {
            unsafe { System.dealloc(ptr, layout) }
        }
    }
    #[inline]
    unsafe fn realloc(&self, ptr: *mut u8, old: Layout, size: usize) -> *mut u8 {
        let before = old.size() <= SMALL_LIMIT;
        let after = size <= SMALL_LIMIT;
        if before == after {
            return if before {
                unsafe { mimalloc::MiMalloc.realloc(ptr, old, size) }
            } else {
                unsafe { System.realloc(ptr, old, size) }
            };
        }
        let Ok(new) = Layout::from_size_align(size, old.align()) else {
            return std::ptr::null_mut();
        };
        let next = unsafe { self.alloc(new) };
        if !next.is_null() {
            // Both allocations are distinct, live and sized for this prefix.
            unsafe {
                std::ptr::copy_nonoverlapping(ptr, next, old.size().min(size));
                self.dealloc(ptr, old);
            }
        }
        next
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn zeroed_allocations_keep_alignment_on_both_sides_of_boundary() {
        for size in [1, 7, 127, 511, 512, 513, 1024, 1025, 4096] {
            for align in [1, 8, 64, 4096] {
                let layout = Layout::from_size_align(size, align).unwrap();
                // SAFETY: all accesses stay in the allocation; exact layout frees it.
                unsafe {
                    let ptr = RuntimeAllocator.alloc_zeroed(layout);
                    assert!(!ptr.is_null());
                    assert_eq!(ptr as usize % align, 0);
                    assert!(std::slice::from_raw_parts(ptr, size)
                        .iter()
                        .all(|b| *b == 0));
                    RuntimeAllocator.dealloc(ptr, layout);
                }
            }
        }
    }
    #[test]
    fn realloc_preserves_prefix_across_backends_and_alignments() {
        for align in [1, 8, 64, 4096] {
            let mut size = 128;
            let mut layout = Layout::from_size_align(size, align).unwrap();
            unsafe {
                let mut ptr = RuntimeAllocator.alloc(layout);
                assert!(!ptr.is_null());
                ptr.write_bytes(0x5a, size);
                for next_size in [512, 1024, 1025, 8192, 64, 1024, 256] {
                    let next = RuntimeAllocator.realloc(ptr, layout, next_size);
                    assert!(!next.is_null());
                    assert_eq!(next as usize % align, 0);
                    assert!(std::slice::from_raw_parts(next, size.min(next_size))
                        .iter()
                        .all(|b| *b == 0x5a));
                    ptr = next;
                    size = next_size;
                    layout = Layout::from_size_align(size, align).unwrap();
                    ptr.write_bytes(0x5a, size);
                }
                RuntimeAllocator.dealloc(ptr, layout);
            }
        }
    }
    #[test]
    fn ownership_can_outlive_allocating_thread_and_change_backend() {
        for size in [128, 2048] {
            let address = std::thread::spawn(move || {
                let layout = Layout::from_size_align(size, 64).unwrap();
                unsafe {
                    let ptr = RuntimeAllocator.alloc(layout);
                    assert!(!ptr.is_null());
                    ptr.write_bytes(0xa7, size);
                    ptr as usize
                }
            })
            .join()
            .unwrap();
            unsafe {
                let ptr = address as *mut u8;
                let layout = Layout::from_size_align(size, 64).unwrap();
                let new_size = if size < 512 { 4096 } else { 256 };
                let next = RuntimeAllocator.realloc(ptr, layout, new_size);
                assert!(!next.is_null());
                assert!(std::slice::from_raw_parts(next, size.min(new_size))
                    .iter()
                    .all(|b| *b == 0xa7));
                RuntimeAllocator.dealloc(next, Layout::from_size_align(new_size, 64).unwrap());
            }
        }
    }
}
