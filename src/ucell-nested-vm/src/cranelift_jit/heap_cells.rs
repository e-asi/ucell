//! Invocation-local `Heap<T>` / `Owned<T>` cell arena for Tier 1 Cranelift JIT.
//!
//! Cells and their wide payloads belong to the invocation's JitContext and
//! are dropped when it returns. Entry parameters and return values containing any
//! `__ucell_heap_*` or `__ucell_owned_*` carrier are excluded from JIT entry,
//! guaranteeing that JIT cell handles can never escape or alias VM C8 Slab handles.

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
    taken: bool,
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
    n_slots: u8,
    owned: u8,
) -> u64 {
    let ctx = unsafe { &mut *ctx };
    let len = usize::from(n_slots);
    let wide = len > INLINE_WORDS;
    let extra = std::mem::size_of::<HeapCell>() + if wide { len * size_of::<u64>() } else { 0 };
    let next = ctx.heap_bytes.saturating_add(extra);
    if next > ctx.max_memory_bytes {
        ctx.fault = FAULT_MEMORY;
        return 0;
    }
    ctx.heap_bytes = next;
    let id = ctx.heap_cells.len() as u64;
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
        taken: false,
    });
    id
}

/// Unpack cell `handle` into `ctx.vec_tmp[..len]`.
/// Returns `0` (`Ok`) on success, or `1` (`Err`) with an error text handle in
/// `ctx.vec_tmp[0]` if the handle is invalid or an `Owned<T>` cell was already consumed.
pub(super) extern "C" fn jit_heap_unpack(
    ctx: *mut JitContext,
    handle: u64,
    expect_owned: u8,
    clone_shape_id: u32,
) -> u8 {
    let ctx = unsafe { &mut *ctx };
    let Some(cell) = ctx.heap_cells.get_mut(handle as usize) else {
        let err_id = ctx.texts.len() as u64;
        ctx.texts.push("invalid heap handle".into());
        ctx.vec_tmp[0] = err_id;
        return 1;
    };
    if cell.owned != (expect_owned != 0) || cell.taken {
        let err_id = ctx.texts.len() as u64;
        ctx.texts.push("owned value already consumed".into());
        ctx.vec_tmp[0] = err_id;
        return 1;
    }
    let is_owned = cell.owned;
    if is_owned {
        cell.taken = true;
    }
    match &cell.payload {
        Payload::Inline(words) => ctx.vec_tmp[..INLINE_WORDS].copy_from_slice(words),
        Payload::Wide { start, len } => {
            ctx.vec_tmp[..*len].copy_from_slice(&ctx.heap_cell_words[*start..*start + *len]);
        }
    }
    if !is_owned && clone_shape_id != u32::MAX {
        super::jit_deep_clone(ctx as *mut JitContext, clone_shape_id);
    }
    0
}
