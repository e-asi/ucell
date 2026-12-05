//! Count allocations on the test thread only, including inside the table lookup.
use cel_table::{
    snapshots::{Condition, SnapshotTable},
    SmallBytes,
};
use std::{
    alloc::{GlobalAlloc, Layout, System},
    borrow::Cow,
    cell::Cell,
    hint::black_box,
};

thread_local! { static ALLOCS: Cell<usize> = const { Cell::new(0) }; }

struct CountingSystem;
#[global_allocator]
static ALLOCATOR: CountingSystem = CountingSystem;

fn count() {
    let _ = ALLOCS.try_with(|n| n.set(n.get().wrapping_add(1)));
}

// SAFETY: all layouts and pointers pass through unchanged to the system allocator.
unsafe impl GlobalAlloc for CountingSystem {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count();
        unsafe { System.alloc(layout) }
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        count();
        unsafe { System.alloc_zeroed(layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        count();
        unsafe { System.realloc(ptr, layout, size) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
}

fn measured<T>(f: impl FnOnce() -> T) -> (T, usize) {
    let before = ALLOCS.with(Cell::get);
    let value = black_box(f());
    (value, ALLOCS.with(Cell::get).wrapping_sub(before))
}

#[test]
fn key_construction_and_borrowed_table_probes_at_inline_boundary() {
    let bytes = [0xa5; 64];
    let table = SnapshotTable::new(8, 5, 4096);
    for (len, expected_allocs) in [(0, 0), (8, 0), (15, 0), (16, 1), (64, 1)] {
        let key = black_box(&bytes[..len]);
        let (owned, allocs) = measured(|| SmallBytes::from_slice(key));
        assert_eq!(allocs, expected_allocs, "construct {len}B");
        assert_eq!(owned.as_slice(), key);

        let (miss, allocs) = measured(|| table.get(key));
        assert!(miss.is_none());
        assert_eq!(allocs, 0, "lookup missing {len}B key");
        assert_eq!(
            table.put_bytes(Cow::Borrowed(key), &bytes, Condition::Any),
            Ok(true)
        );
        let (hit, allocs) = measured(|| table.get(key).unwrap());
        assert_eq!(allocs, 0, "lookup existing {len}B key");
        assert_eq!(hit.bytes.as_slice(), &bytes);
    }
}
