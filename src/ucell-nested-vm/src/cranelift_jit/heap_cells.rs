//! Invocation-local `Heap<T>` / `Owned<T>` cell arena for Tier 1 Cranelift JIT.
//!
//! Cells and their wide payloads belong to the invocation's JitContext and
//! are dropped when it returns. Entries that exchange cells with the host
//! use the typed VM cells in `host_heap` for their entire compiled call graph.

use super::arena::{Arena, ArenaVec};
use super::{JitContext, FAULT_MEMORY};

// A tag and two fields fit inline. Larger layouts share one invocation-local
// buffer, so handles remain stable when either allocation grows.
const INLINE_WORDS: usize = 3;

enum Payload {
    Inline([u64; INLINE_WORDS]),
    Wide { start: usize, len: usize },
}

pub(super) struct HeapCell {
    payload: Payload,
    owned: bool,
}

// A growing flat array copies all previous nodes even though their handles
// and contents are immutable. Keep full pages in place. Small invocations
// only grow the first page as needed.
const CELLS_PER_PAGE: usize = 256;

pub(super) struct Cells {
    full: Vec<ArenaVec<HeapCell>>,
    tail: ArenaVec<HeapCell>,
}

impl Cells {
    pub(super) fn new() -> Self {
        Self { full: Vec::new(), tail: ArenaVec::new_in(Arena) }
    }

    fn push(&mut self, cell: HeapCell) -> u64 {
        if self.tail.len() == CELLS_PER_PAGE {
            let next = ArenaVec::with_capacity_in(CELLS_PER_PAGE, Arena);
            self.full.push(std::mem::replace(&mut self.tail, next));
        }
        let handle = self.full.len() * CELLS_PER_PAGE + self.tail.len();
        self.tail.push(cell);
        handle as u64
    }

    fn get(&self, index: usize) -> Option<&HeapCell> {
        let page = index / CELLS_PER_PAGE;
        let slot = index % CELLS_PER_PAGE;
        if page == self.full.len() {
            self.tail.get(slot)
        } else {
            self.full.get(page)?.get(slot)
        }
    }
}

#[cfg(test)]
#[test]
fn full_pages_and_partial_tail_preserve_cell_ids() {
    let mut cells = Cells::new();
    let count = 2 * CELLS_PER_PAGE + 1;
    for i in 0..count {
        let owned = i % 2 == 0;
        let payload = if owned {
            Payload::Inline([i as u64, 2, 3])
        } else {
            Payload::Wide { start: i, len: 4 }
        };
        assert_eq!(cells.push(HeapCell { payload, owned }), i as u64);
        assert!(cells.get(i + 1).is_none());
    }
    for i in 0..count {
        let cell = cells.get(i).unwrap();
        match cell.payload {
            Payload::Inline(words) => assert_eq!((cell.owned, words), (true, [i as u64, 2, 3])),
            Payload::Wide { start, len } => assert_eq!((cell.owned, start, len), (false, i, 4)),
        }
    }
    assert!(cells.get(usize::MAX).is_none());
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum HeapIntrinsic {
    HeapPack,
    HeapUnpack,
    OwnedPack,
    OwnedUnpack,
}

pub(super) fn classify_heap_intrinsic(name: &str) -> Option<HeapIntrinsic> {
    if name.starts_with("__ucell_heap_wire_pack_") {
        Some(HeapIntrinsic::HeapPack)
    } else if name.starts_with("__ucell_heap_wire_unpack_") {
        Some(HeapIntrinsic::HeapUnpack)
    } else if name.starts_with("__ucell_owned_pack_") {
        Some(HeapIntrinsic::OwnedPack)
    } else if name.starts_with("__ucell_owned_unpack_") {
        Some(HeapIntrinsic::OwnedUnpack)
    } else {
        None
    }
}

/// Pack `n_slots` from `ctx.vec_tmp[..n_slots]` into a new invocation-local cell.
/// Returns cell handle (u64); sets `ctx.fault = FAULT_MEMORY` on quota exceeded.
pub(super) extern "C" fn jit_heap_pack(
    ctx: *mut JitContext,
    n_slots: u32,
    owned: u8,
) -> u64 {
    let ctx = unsafe { &mut *ctx };
    let len = n_slots as usize;
    let wide = len > INLINE_WORDS;
    let extra = std::mem::size_of::<HeapCell>() + if wide { len * size_of::<u64>() } else { 0 };
    let next = ctx.heap_bytes.saturating_add(extra);
    if next > ctx.max_memory_bytes {
        ctx.fault = FAULT_MEMORY;
        return 0;
    }
    ctx.heap_bytes = next;
    let payload = if wide {
        let start = ctx.heap_cell_words.len();
        ctx.heap_cell_words.extend_from_slice(&ctx.vec_tmp[..len]);
        Payload::Wide { start, len }
    } else {
        Payload::Inline(ctx.vec_tmp[..INLINE_WORDS].try_into().unwrap())
    };
    ctx.heap_cells.push(HeapCell {
        payload,
        owned: owned != 0,
    })
}

/// Unpack cell `handle` into `ctx.vec_tmp[..len]`.
/// Returns `0` (`Ok`) on success, or `1` (`Err`) with an error text handle in
/// `ctx.vec_tmp[0]` if the handle is invalid or has the wrong carrier kind.
/// With `clone_shape_id == u32::MAX` the tag is the only error channel.
pub(super) extern "C" fn jit_heap_unpack(
    ctx: *mut JitContext,
    handle: u64,
    expect_owned: u8,
    clone_shape_id: u32,
) -> u8 {
    let ctx = unsafe { &mut *ctx };
    let Some(cell) = ctx.heap_cells.get(handle as usize) else {
        let err_id = ctx.texts.len() as u64;
        ctx.texts.push("invalid heap handle".into());
        ctx.vec_tmp[0] = err_id;
        return 1;
    };
    if cell.owned != (expect_owned != 0) {
        let err_id = ctx.texts.len() as u64;
        ctx.texts.push("wrong heap handle kind".into());
        ctx.vec_tmp[0] = err_id;
        return 1;
    }
    match &cell.payload {
        Payload::Inline(words) => ctx.vec_tmp[..INLINE_WORDS].copy_from_slice(words),
        Payload::Wide { start, len } => {
            ctx.vec_tmp[..*len].copy_from_slice(&ctx.heap_cell_words[*start..*start + *len]);
        }
    }
    // The type checker enforces a single use per Owned binding. An explicit
    // clone may still refer to this immutable snapshot from another binding.
    if clone_shape_id != u32::MAX {
        super::jit_deep_clone(ctx as *mut JitContext, clone_shape_id);
    }
    0
}
