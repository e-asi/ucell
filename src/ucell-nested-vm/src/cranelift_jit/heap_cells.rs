//! Invocation-local `Heap<T>` / `Owned<T>` cell arena for Tier 1 Cranelift JIT.
//!
//! All cells live strictly inside `JitContext::heap_cells` and are dropped when
//! the invocation returns. Entry parameters and return values containing any
//! `__ucell_heap_*` or `__ucell_owned_*` carrier are excluded from JIT entry,
//! guaranteeing that JIT cell handles can never escape or alias VM C8 Slab handles.

use super::{JitContext, FAULT_MEMORY, MAX_VALUE_SLOTS};

pub(super) struct HeapCell {
    pub slots: [u64; MAX_VALUE_SLOTS],
    pub owned: bool,
    pub taken: bool,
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
    _n_slots: u8,
    owned: u8,
) -> u64 {
    let ctx = unsafe { &mut *ctx };
    let extra = std::mem::size_of::<HeapCell>();
    let next = ctx.heap_bytes.saturating_add(extra);
    if next > ctx.max_memory_bytes {
        ctx.fault = FAULT_MEMORY;
        return 0;
    }
    ctx.heap_bytes = next;
    let id = ctx.heap_cells.len() as u64;
    ctx.heap_cells.push(HeapCell {
        slots: ctx.vec_tmp,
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
    let slots = cell.slots;
    ctx.vec_tmp = slots;
    if !is_owned && clone_shape_id != u32::MAX {
        super::jit_deep_clone(ctx as *mut JitContext, clone_shape_id);
    }
    0
}
