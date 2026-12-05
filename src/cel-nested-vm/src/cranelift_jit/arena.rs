//! Private, geometrically growing JIT buffers. On Windows repeated growth and
//! release through the process heap can fault the same pages on every call.
//! Only these buffers select their allocator; host values retain theirs.
#[cfg(not(windows))]
pub(super) use allocator_api2::alloc::Global as Arena;
#[cfg(windows)]
pub(super) use windows::Arena;

pub(super) type ArenaVec<T> = allocator_api2::vec::Vec<T, Arena>;

#[cfg(windows)]
mod windows {
    use allocator_api2::alloc::{AllocError, Allocator};
    use mimalloc::MiMalloc;
    use std::alloc::{GlobalAlloc, Layout};
    use std::ptr::NonNull;

    #[derive(Clone, Copy)]
    pub(in crate::cranelift_jit) struct Arena;

    // SAFETY: Every instance uses the same MiMalloc heap interface. Nonzero
    // allocations are released with the caller's matching layout, including
    // when a vector grows or moves between threads.
    unsafe impl Allocator for Arena {
        fn allocate(&self, layout: Layout) -> Result<NonNull<[u8]>, AllocError> {
            let ptr = if layout.size() == 0 {
                layout.align() as *mut u8
            } else {
                unsafe { MiMalloc.alloc(layout) }
            };
            Ok(NonNull::slice_from_raw_parts(
                NonNull::new(ptr).ok_or(AllocError)?,
                layout.size(),
            ))
        }

        unsafe fn deallocate(&self, ptr: NonNull<u8>, layout: Layout) {
            if layout.size() != 0 {
                unsafe { MiMalloc.dealloc(ptr.as_ptr(), layout) };
            }
        }

        unsafe fn grow(
            &self,
            ptr: NonNull<u8>,
            old: Layout,
            new: Layout,
        ) -> Result<NonNull<[u8]>, AllocError> {
            if old.size() == 0 {
                return self.allocate(new);
            }
            if old.align() == new.align() {
                // A normal Vec growth preserves alignment; let mimalloc grow
                // the block in place when it still fits its allocation class.
                let grown = unsafe { MiMalloc.realloc(ptr.as_ptr(), old, new.size()) };
                return Ok(NonNull::slice_from_raw_parts(
                    NonNull::new(grown).ok_or(AllocError)?,
                    new.size(),
                ));
            }
            let grown = self.allocate(new)?;
            unsafe {
                ptr.as_ptr().copy_to_nonoverlapping(grown.cast::<u8>().as_ptr(), old.size());
                self.deallocate(ptr, old);
            }
            Ok(grown)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use allocator_api2::alloc::Allocator;
    use std::alloc::Layout;

    #[test]
    fn empty_and_growing_buffers_keep_their_alignment() {
        let empty = Layout::from_size_align(0, 256).unwrap();
        let ptr = Arena.allocate(empty).unwrap();
        assert_eq!(ptr.len(), 0);
        assert_eq!(ptr.cast::<u8>().as_ptr() as usize % 256, 0);
        unsafe { Arena.deallocate(ptr.cast(), empty) };

        #[repr(align(64))]
        struct Aligned(u64);
        let mut values = ArenaVec::new_in(Arena);
        for i in 0..256 {
            values.push(Aligned(i));
        }
        assert_eq!(values.as_ptr() as usize % 64, 0);
        for (i, value) in values.iter().enumerate() {
            assert_eq!(value.0, i as u64);
        }

        let small = Layout::from_size_align(8, 8).unwrap();
        let wider = Layout::from_size_align(32, 256).unwrap();
        let ptr = Arena.allocate(small).unwrap().cast::<u64>();
        unsafe {
            ptr.as_ptr().write(42);
            let grown = Arena.grow(ptr.cast(), small, wider).unwrap();
            assert_eq!(grown.cast::<u8>().as_ptr() as usize % wider.align(), 0);
            assert_eq!(grown.cast::<u64>().as_ptr().read(), 42);
            Arena.deallocate(grown.cast(), wider);
        }
    }
}
