//! Managed `Vec<T>` arena runtime helpers for Tier 1 Cranelift JIT.
//!
//! Each `Vec<T>` is a `u64` index into `JitContext::vecs`, storing flattened
//! `u64` element slots in a contiguous `Vec<u64>`. All buffers are dropped
//! automatically when `JitContext` drops, enforcing `sequence_capacity` and
//! `max_memory_bytes`.

use allocator_api2::SliceExt;
use super::arena::{Arena, ArenaVec};
use super::{JitContext, FAULT_INVALID_VALUE, FAULT_MEMORY};
use std::ops::Range;

#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct VecHeader<T = u64> {
    pub ptr: *const T,
    pub len: u64,
}

pub(super) struct JitVec {
    pub elem_slots: usize,
    pub max_len: usize,
    pub capacity: usize,
    pub data: ArenaVec<u64>,
}

pub(super) fn push_vec(ctx: &mut JitContext, v: JitVec) -> u64 {
    let hdr = VecHeader {
        ptr: v.data.as_ptr(),
        len: v.len() as u64,
    };
    let id = ctx.vecs.len() as u64;
    ctx.vecs.push(v);
    ctx.vec_headers.push(hdr);
    ctx.vec_headers_ptr = ctx.vec_headers.as_ptr();
    id
}

pub(super) fn sync_vec_header(ctx: &mut JitContext, idx: usize) {
    let v = &ctx.vecs[idx];
    ctx.vec_headers[idx] = VecHeader {
        ptr: v.data.as_ptr(),
        len: v.len() as u64,
    };
}

impl JitVec {
    pub(super) fn len(&self) -> usize {
        self.data.len() / self.elem_slots
    }
    pub(super) fn cap_elems(&self) -> usize {
        self.capacity
    }
}

/// Copy a range of flattened slots, detaching each owned element from the source.
fn copy_elements(ctx: &mut JitContext, src: usize, range: Range<usize>, shape_id: u32) -> Option<ArenaVec<u64>> {
    let elem_slots = ctx.vecs[src].elem_slots;
    let mut data = SliceExt::to_vec_in(&ctx.vecs[src].data[range], Arena);
    clone_children(ctx, &mut data, elem_slots, shape_id)?;
    Some(data)
}

fn clone_children(ctx: &mut JitContext, data: &mut [u64], elem_slots: usize, shape_id: u32) -> Option<()> {
    if shape_id != u32::MAX {
        // The shape table belongs to the compiled program and outlives this invocation.
        let Some(shape) = (unsafe { &*ctx.clone_plans }).get(shape_id as usize) else {
            ctx.fault = FAULT_INVALID_VALUE;
            return None;
        };
        for element in data.chunks_exact_mut(elem_slots) {
            if !super::deep_clone_slots(ctx, shape, element) {
                return None;
            }
        }
    }
    Some(())
}

fn grown_capacity(capacity: usize, needed: usize, max_len: usize) -> Option<usize> {
    if needed > max_len {
        return None;
    }
    Some(if needed <= capacity {
        capacity
    } else {
        capacity.saturating_mul(2).max(4).max(needed).min(max_len)
    })
}

fn check_mem(ctx: &mut JitContext, extra_bytes: usize) -> bool {
    let next = ctx.heap_bytes.saturating_add(extra_bytes);
    if next > ctx.max_memory_bytes {
        ctx.fault = FAULT_MEMORY;
        return false;
    }
    ctx.heap_bytes = next;
    true
}

fn parse_index(ctx: &mut JitContext, raw: u64, is_signed: u8) -> Option<usize> {
    if is_signed != 0 {
        let s = raw as i64;
        if s < 0 {
            ctx.fault = FAULT_INVALID_VALUE;
            return None;
        }
        Some(s as usize)
    } else {
        usize::try_from(raw).ok().or_else(|| {
            ctx.fault = FAULT_INVALID_VALUE;
            None
        })
    }
}

fn try_alloc_words(ctx: &mut JitContext, words: usize) -> Option<ArenaVec<u64>> {
    let Some(bytes) = words.checked_mul(8) else {
        ctx.fault = FAULT_MEMORY;
        return None;
    };
    if !check_mem(ctx, bytes) {
        return None;
    }
    let mut data = ArenaVec::new_in(Arena);
    if data.try_reserve_exact(words).is_err() {
        ctx.heap_bytes = ctx.heap_bytes.saturating_sub(bytes);
        ctx.fault = FAULT_MEMORY;
        return None;
    }
    Some(data)
}

fn try_reserve_extra(ctx: &mut JitContext, idx: usize, extra_words: usize) -> bool {
    let cur_len = ctx.vecs[idx].data.len();
    let old_cap = ctx.vecs[idx].data.capacity();
    let Some(target_len) = cur_len.checked_add(extra_words) else {
        ctx.fault = FAULT_MEMORY;
        return false;
    };
    if target_len <= old_cap {
        return true;
    }
    let delta_words = target_len - old_cap;
    let Some(min_bytes) = delta_words.checked_mul(8) else {
        ctx.fault = FAULT_MEMORY;
        return false;
    };
    if ctx.heap_bytes.checked_add(min_bytes).is_none_or(|n| n > ctx.max_memory_bytes) {
        ctx.fault = FAULT_MEMORY;
        return false;
    }
    if ctx.vecs[idx].data.try_reserve(extra_words).is_err() {
        ctx.fault = FAULT_MEMORY;
        return false;
    }
    let new_cap = ctx.vecs[idx].data.capacity();
    if new_cap > old_cap {
        let actual = (new_cap - old_cap).saturating_mul(8);
        if !check_mem(ctx, actual) {
            return false;
        }
    }
    true
}

pub(super) extern "C" fn jit_vec_new(
    ctx: *mut JitContext,
    elem_slots: u32,
    max_len: u64,
    cap_raw: u64,
    is_signed: u8,
) -> u64 {
    let ctx = unsafe { &mut *ctx };
    let Some(cap) = parse_index(ctx, cap_raw, is_signed) else {
        return 0;
    };
    let max_len = max_len as usize;
    if cap > max_len {
        ctx.fault = FAULT_INVALID_VALUE;
        return 0;
    }
    let slots = elem_slots as usize;
    let Some(words) = cap.checked_mul(slots) else {
        ctx.fault = FAULT_MEMORY;
        return 0;
    };
    let Some(data) = try_alloc_words(ctx, words) else {
        return 0;
    };
    push_vec(ctx, JitVec { elem_slots: slots, max_len, capacity: cap, data })
}

pub(super) extern "C" fn jit_vec_clone(ctx: *mut JitContext, handle: u64) -> u64 {
    let ctx = unsafe { &mut *ctx };
    let Some((words, elem_slots, max_len, capacity)) =
        ctx.vecs.get(handle as usize).map(|v| (v.data.len(), v.elem_slots, v.max_len, v.capacity))
    else {
        ctx.fault = FAULT_INVALID_VALUE;
        return 0;
    };
    let Some(mut data) = try_alloc_words(ctx, words) else {
        return 0;
    };
    data.extend_from_slice(&ctx.vecs[handle as usize].data);
    push_vec(ctx, JitVec { elem_slots, max_len, capacity, data })
}

pub(super) extern "C" fn jit_vec_len(ctx: *mut JitContext, handle: u64) -> u64 {
    let ctx = unsafe { &*ctx };
    ctx.vecs.get(handle as usize).map_or(0, |v| v.len() as u64)
}

pub(super) extern "C" fn jit_vec_cap(ctx: *mut JitContext, handle: u64) -> u64 {
    let ctx = unsafe { &*ctx };
    ctx.vecs.get(handle as usize).map_or(0, |v| v.cap_elems() as u64)
}

/// Fast path for 1-slot element `Vec<u64>` / `Vec<i64>` / `Vec<f64>` push.
pub(super) extern "C" fn jit_vec_push1(
    ctx: *mut JitContext,
    handle: u64,
    val: u64,
    moved: u8,
) -> u64 {
    let ctx = unsafe { &mut *ctx };
    let idx = handle as usize;
    let Some(vector) = ctx.vecs.get_mut(idx) else {
        ctx.fault = FAULT_INVALID_VALUE;
        return 0;
    };
    let len = vector.data.len();
    let max_len = vector.max_len;
    // Both capacities already cover this append. A clone can have less
    // physical storage than its language-visible capacity, so check both.
    if moved != 0 && len < vector.capacity && len < vector.data.capacity() {
        vector.data.push(val);
        ctx.vec_headers[idx].len = (len + 1) as u64;
        return handle;
    }
    let Some(new_logical_cap) = grown_capacity(vector.capacity, len + 1, max_len) else {
        ctx.fault = FAULT_INVALID_VALUE;
        return 0;
    };
    if moved != 0 {
        if !try_reserve_extra(ctx, idx, 1) {
            return 0;
        }
        let vector = &mut ctx.vecs[idx];
        vector.data.push(val);
        vector.capacity = new_logical_cap;
        ctx.vec_headers[idx] = VecHeader { ptr: vector.data.as_ptr(), len: (len + 1) as u64 };
        handle
    } else {
        let Some(mut data) = try_alloc_words(ctx, len + 1) else {
            return 0;
        };
        data.extend_from_slice(&ctx.vecs[idx].data);
        data.push(val);
        push_vec(ctx, JitVec { elem_slots: 1, max_len, capacity: new_logical_cap, data })
    }
}

#[inline]
fn append_slots(data: &mut ArenaVec<u64>, scratch: &[u64], slots: usize) {
    let words = &scratch[..slots];
    let len = data.len();
    data.reserve(slots);
    // SAFETY: the separate ABI scratch contains 'slots' initialized words.
    // reserve made room for all of them, and no reference into data is live.
    // Fixed lengths let LLVM emit loads/stores for common record widths.
    unsafe {
        let dest = data.as_mut_ptr().add(len);
        match slots {
            2 => dest.copy_from_nonoverlapping(words.as_ptr(), 2),
            3 => dest.copy_from_nonoverlapping(words.as_ptr(), 3),
            4 => dest.copy_from_nonoverlapping(words.as_ptr(), 4),
            _ => dest.copy_from_nonoverlapping(words.as_ptr(), slots),
        }
        data.set_len(len + slots);
    }
}

#[cfg(test)]
#[test]
fn packed_appends_preserve_the_prefix_across_reallocation() {
    let mut data = ArenaVec::new_in(Arena);
    let mut expected = Vec::new();
    for width in [2, 3, 4, 7].into_iter().cycle().take(64) {
        let scratch = std::array::from_fn::<_, 8, _>(|i| (data.len() + i) as u64);
        append_slots(&mut data, &scratch, width);
        expected.extend_from_slice(&scratch[..width]);
        assert_eq!(data.as_slice(), expected);
    }
}

/// Exclusive packed append. Its new length is also the result of an immediately
/// following Len. Zero is reserved for failure (a successful append is nonempty).
pub(super) extern "C" fn jit_vec_push_tmp_len(ctx: *mut JitContext, handle: u64) -> u64 {
    let ctx = unsafe { &mut *ctx };
    let idx = handle as usize;
    let Some(vector) = ctx.vecs.get_mut(idx) else {
        ctx.fault = FAULT_INVALID_VALUE;
        return 0;
    };
    let len = ctx.vec_headers[idx].len as usize;
    let slots = vector.elem_slots;
    let next_len = len + 1;
    if len >= vector.capacity {
        let Some(new_logical_cap) = grown_capacity(vector.capacity, next_len, vector.max_len) else {
            ctx.fault = FAULT_INVALID_VALUE;
            return 0;
        };
        vector.capacity = new_logical_cap;
    }
    let old_cap = vector.data.capacity();
    append_slots(&mut vector.data, &ctx.vec_tmp, slots);
    let new_cap = vector.data.capacity();
    ctx.vec_headers[idx] = VecHeader { ptr: vector.data.as_ptr(), len: next_len as u64 };
    if new_cap > old_cap && !check_mem(ctx, (new_cap - old_cap).saturating_mul(8)) {
        return 0;
    }
    next_len as u64
}

/// Generic multi-slot push reading element slots from `ctx.vec_tmp[..elem_slots]`.
pub(super) extern "C" fn jit_vec_push_tmp(ctx: *mut JitContext, handle: u64, moved: u8) -> u64 {
    if moved != 0 {
        return if jit_vec_push_tmp_len(ctx, handle) != 0 { handle } else { 0 };
    }
    let ctx = unsafe { &mut *ctx };
    let idx = handle as usize;
    let Some(vector) = ctx.vecs.get(idx) else {
        ctx.fault = FAULT_INVALID_VALUE;
        return 0;
    };
    let len = ctx.vec_headers[idx].len as usize;
    let slots = vector.elem_slots;
    let max_len = vector.max_len;
    let Some(capacity) = grown_capacity(vector.capacity, len + 1, max_len) else {
        ctx.fault = FAULT_INVALID_VALUE;
        return 0;
    };
    let Some(words) = (len + 1).checked_mul(slots) else {
        ctx.fault = FAULT_MEMORY;
        return 0;
    };
    let Some(mut data) = try_alloc_words(ctx, words) else {
        return 0;
    };
    data.extend_from_slice(&ctx.vecs[idx].data);
    data.extend_from_slice(&ctx.vec_tmp[..slots]);
    push_vec(ctx, JitVec { elem_slots: slots, max_len, capacity, data })
}

/// Fast path for 1-slot element `WithIndex`.
pub(super) extern "C" fn jit_vec_set1(
    ctx: *mut JitContext,
    handle: u64,
    index_raw: u64,
    is_signed: u8,
    val: u64,
    moved: u8,
) -> u64 {
    let ctx = unsafe { &mut *ctx };
    let Some(pos) = parse_index(ctx, index_raw, is_signed) else {
        return 0;
    };
    let idx = handle as usize;
    let Some((len, max_len, cap)) = ctx.vecs.get(idx).map(|v| (v.data.len(), v.max_len, v.capacity)) else {
        ctx.fault = FAULT_INVALID_VALUE;
        return 0;
    };
    if pos >= len {
        ctx.fault = FAULT_INVALID_VALUE;
        return 0;
    }
    if moved != 0 {
        ctx.vecs[idx].data[pos] = val;
        handle
    } else {
        let mut data = ctx.vecs[idx].data.clone();
        data[pos] = val;
        if !check_mem(ctx, data.capacity().saturating_mul(8)) {
            return 0;
        }
        push_vec(ctx, JitVec { elem_slots: 1, max_len, capacity: cap, data })
    }
}

/// Generic multi-slot `WithIndex` reading element slots from `ctx.vec_tmp[..elem_slots]`.
pub(super) extern "C" fn jit_vec_set_tmp(
    ctx: *mut JitContext,
    handle: u64,
    index_raw: u64,
    is_signed: u8,
    moved: u8,
) -> u64 {
    let ctx = unsafe { &mut *ctx };
    let Some(pos) = parse_index(ctx, index_raw, is_signed) else {
        return 0;
    };
    let idx = handle as usize;
    let Some((len, max_len, slots, cap)) =
        ctx.vecs.get(idx).map(|v| (v.len(), v.max_len, v.elem_slots, v.capacity))
    else {
        ctx.fault = FAULT_INVALID_VALUE;
        return 0;
    };
    if pos >= len {
        ctx.fault = FAULT_INVALID_VALUE;
        return 0;
    }
    let start = pos * slots;
    if moved != 0 {
        let tmp = &ctx.vec_tmp;
        ctx.vecs[idx].data[start..start + slots].copy_from_slice(&tmp[..slots]);
        handle
    } else {
        let mut data = ctx.vecs[idx].data.clone();
        data[start..start + slots].copy_from_slice(&ctx.vec_tmp[..slots]);
        if !check_mem(ctx, data.capacity().saturating_mul(8)) {
            return 0;
        }
        push_vec(ctx, JitVec { elem_slots: slots, max_len, capacity: cap, data })
    }
}

/// Fast path for 1-slot element `VecInsert`.
pub(super) extern "C" fn jit_vec_insert1(
    ctx: *mut JitContext,
    handle: u64,
    index_raw: u64,
    is_signed: u8,
    val: u64,
    moved: u8,
) -> u64 {
    let ctx = unsafe { &mut *ctx };
    let Some(pos) = parse_index(ctx, index_raw, is_signed) else {
        return 0;
    };
    let idx = handle as usize;
    let Some((len, max_len, cap)) = ctx.vecs.get(idx).map(|v| (v.data.len(), v.max_len, v.capacity)) else {
        ctx.fault = FAULT_INVALID_VALUE;
        return 0;
    };
    if pos > len {
        ctx.fault = FAULT_INVALID_VALUE;
        return 0;
    }
    let Some(new_logical_cap) = grown_capacity(cap, len + 1, max_len) else {
        ctx.fault = FAULT_INVALID_VALUE;
        return 0;
    };
    if moved != 0 {
        let old_cap = ctx.vecs[idx].data.capacity();
        ctx.vecs[idx].data.insert(pos, val);
        ctx.vecs[idx].capacity = new_logical_cap;
        let new_cap = ctx.vecs[idx].data.capacity();
        if new_cap > old_cap && !check_mem(ctx, (new_cap - old_cap).saturating_mul(8)) {
            return 0;
        }
        sync_vec_header(ctx, idx);
        handle
    } else {
        let mut data = ArenaVec::with_capacity_in(len + 1, Arena);
        data.extend_from_slice(&ctx.vecs[idx].data[..pos]);
        data.push(val);
        data.extend_from_slice(&ctx.vecs[idx].data[pos..]);
        if !check_mem(ctx, data.capacity().saturating_mul(8)) {
            return 0;
        }
        push_vec(ctx, JitVec { elem_slots: 1, max_len, capacity: new_logical_cap, data })
    }
}

/// Generic multi-slot `VecInsert` reading element slots from `ctx.vec_tmp[..elem_slots]`.
pub(super) extern "C" fn jit_vec_insert_tmp(
    ctx: *mut JitContext,
    handle: u64,
    index_raw: u64,
    is_signed: u8,
    moved: u8,
) -> u64 {
    let ctx = unsafe { &mut *ctx };
    let Some(pos) = parse_index(ctx, index_raw, is_signed) else {
        return 0;
    };
    let idx = handle as usize;
    let Some((len, max_len, slots, cap)) =
        ctx.vecs.get(idx).map(|v| (v.len(), v.max_len, v.elem_slots, v.capacity))
    else {
        ctx.fault = FAULT_INVALID_VALUE;
        return 0;
    };
    if pos > len {
        ctx.fault = FAULT_INVALID_VALUE;
        return 0;
    }
    let Some(new_logical_cap) = grown_capacity(cap, len + 1, max_len) else {
        ctx.fault = FAULT_INVALID_VALUE;
        return 0;
    };
    let byte_pos = pos * slots;
    if moved != 0 {
        let old_cap = ctx.vecs[idx].data.capacity();
        let tmp = &ctx.vec_tmp;
        ctx.vecs[idx].data.splice(byte_pos..byte_pos, tmp[..slots].iter().copied());
        ctx.vecs[idx].capacity = new_logical_cap;
        let new_cap = ctx.vecs[idx].data.capacity();
        if new_cap > old_cap && !check_mem(ctx, (new_cap - old_cap).saturating_mul(8)) {
            return 0;
        }
        sync_vec_header(ctx, idx);
        handle
    } else {
        let mut data = ArenaVec::with_capacity_in((len + 1) * slots, Arena);
        data.extend_from_slice(&ctx.vecs[idx].data[..byte_pos]);
        data.extend_from_slice(&ctx.vec_tmp[..slots]);
        data.extend_from_slice(&ctx.vecs[idx].data[byte_pos..]);
        if !check_mem(ctx, data.capacity().saturating_mul(8)) {
            return 0;
        }
        push_vec(ctx, JitVec { elem_slots: slots, max_len, capacity: new_logical_cap, data })
    }
}

pub(super) extern "C" fn jit_vec_eq(ctx: *mut JitContext, left: u64, right: u64) -> u8 {
    let ctx = unsafe { &*ctx };
    match (ctx.vecs.get(left as usize), ctx.vecs.get(right as usize)) {
        (Some(a), Some(b)) => u8::from(a.elem_slots == b.elem_slots && a.data == b.data),
        _ => 0,
    }
}

pub(super) extern "C" fn jit_vec_slice(
    ctx: *mut JitContext,
    handle: u64,
    start_raw: u64,
    start_signed: u8,
    end_raw: u64,
    end_signed: u8,
    shape_id: u32,
) -> u64 {
    let ctx = unsafe { &mut *ctx };
    let (Some(start), Some(end)) = (
        parse_index(ctx, start_raw, start_signed),
        parse_index(ctx, end_raw, end_signed),
    ) else {
        return 0;
    };
    let Some((elem_slots, max_len, len)) =
        ctx.vecs.get(handle as usize).map(|v| (v.elem_slots, v.max_len, v.len()))
    else {
        ctx.fault = FAULT_INVALID_VALUE;
        return 0;
    };
    if start > end || end > len {
        ctx.fault = FAULT_INVALID_VALUE;
        return 0;
    }
    let Some(data) = copy_elements(ctx, handle as usize, start * elem_slots..end * elem_slots, shape_id) else {
        return 0;
    };
    if !check_mem(ctx, data.capacity().saturating_mul(8)) {
        return 0;
    }
    push_vec(ctx, JitVec { elem_slots, max_len, capacity: end - start, data })
}

pub(super) extern "C" fn jit_vec_from(
    ctx: *mut JitContext,
    handle: u64,
    max_len: u64,
    shape_id: u32,
) -> u64 {
    let ctx = unsafe { &mut *ctx };
    let Some(src) = ctx.vecs.get(handle as usize) else {
        ctx.fault = FAULT_INVALID_VALUE;
        return 0;
    };
    let elem_slots = src.elem_slots;
    let count = src.len();
    if count > max_len as usize {
        ctx.fault = FAULT_INVALID_VALUE;
        return 0;
    }
    let Some(data) = copy_elements(ctx, handle as usize, 0..count * elem_slots, shape_id) else {
        return 0;
    };
    if !check_mem(ctx, data.capacity().saturating_mul(8)) {
        return 0;
    }
    push_vec(ctx, JitVec { elem_slots, max_len: max_len as usize, capacity: count, data })
}

pub(super) extern "C" fn jit_vec_clear(ctx: *mut JitContext, handle: u64, moved: u8, reset_capacity: u8) -> u64 {
    let ctx = unsafe { &mut *ctx };
    let idx = handle as usize;
    let Some((elem_slots, max_len, cap)) =
        ctx.vecs.get(idx).map(|v| (v.elem_slots, v.max_len, v.capacity))
    else {
        ctx.fault = FAULT_INVALID_VALUE;
        return 0;
    };
    if moved != 0 {
        ctx.vecs[idx].data.clear();
        if reset_capacity != 0 { ctx.vecs[idx].capacity = 0; }
        sync_vec_header(ctx, idx);
        handle
    } else {
        push_vec(ctx, JitVec { elem_slots, max_len, capacity: cap, data: ArenaVec::new_in(Arena) })
    }
}

pub(super) extern "C" fn jit_vec_reserve(
    ctx: *mut JitContext,
    handle: u64,
    add_raw: u64,
    is_signed: u8,
    moved: u8,
) -> u64 {
    let ctx = unsafe { &mut *ctx };
    let Some(additional) = parse_index(ctx, add_raw, is_signed) else {
        return 0;
    };
    let idx = handle as usize;
    let Some((len, max_len, slots, cap)) =
        ctx.vecs.get(idx).map(|v| (v.len(), v.max_len, v.elem_slots, v.capacity))
    else {
        ctx.fault = FAULT_INVALID_VALUE;
        return 0;
    };
    let Some(needed) = len.checked_add(additional) else {
        ctx.fault = FAULT_INVALID_VALUE;
        return 0;
    };
    let Some(new_logical_cap) = grown_capacity(cap, needed, max_len) else {
        ctx.fault = FAULT_INVALID_VALUE;
        return 0;
    };
    if moved != 0 {
        let Some(extra_words) = additional.checked_mul(slots) else {
            ctx.fault = FAULT_MEMORY;
            return 0;
        };
        if !try_reserve_extra(ctx, idx, extra_words) {
            return 0;
        }
        ctx.vecs[idx].capacity = new_logical_cap;
        sync_vec_header(ctx, idx);
        handle
    } else {
        let Some(words) = needed.checked_mul(slots) else {
            ctx.fault = FAULT_MEMORY;
            return 0;
        };
        let Some(mut data) = try_alloc_words(ctx, words) else {
            return 0;
        };
        data.extend_from_slice(&ctx.vecs[idx].data);
        push_vec(ctx, JitVec { elem_slots: slots, max_len, capacity: new_logical_cap, data })
    }
}

pub(super) extern "C" fn jit_vec_extend(
    ctx: *mut JitContext,
    handle: u64,
    other: u64,
    moved: u8,
    shape_id: u32,
) -> u64 {
    let ctx = unsafe { &mut *ctx };
    let (idx, oidx) = (handle as usize, other as usize);
    let (Some((len, max_len, slots, cap)), Some(olen)) = (
        ctx.vecs.get(idx).map(|v| (v.len(), v.max_len, v.elem_slots, v.capacity)),
        ctx.vecs.get(oidx).map(JitVec::len),
    ) else {
        ctx.fault = FAULT_INVALID_VALUE;
        return 0;
    };
    let Some(total) = len.checked_add(olen) else {
        ctx.fault = FAULT_INVALID_VALUE;
        return 0;
    };
    let Some(new_logical_cap) = grown_capacity(cap, total, max_len) else {
        ctx.fault = FAULT_INVALID_VALUE;
        return 0;
    };
    if moved != 0 {
        let Some(extra_words) = olen.checked_mul(slots) else {
            ctx.fault = FAULT_MEMORY;
            return 0;
        };
        if !try_reserve_extra(ctx, idx, extra_words) {
            return 0;
        }
        let Some(extra) = copy_elements(ctx, oidx, 0..extra_words, shape_id) else {
            return 0;
        };
        ctx.vecs[idx].data.extend_from_slice(&extra);
        ctx.vecs[idx].capacity = new_logical_cap;
        sync_vec_header(ctx, idx);
        handle
    } else {
        let Some(words) = total.checked_mul(slots) else {
            ctx.fault = FAULT_MEMORY;
            return 0;
        };
        let Some(mut data) = try_alloc_words(ctx, words) else {
            return 0;
        };
        data.extend_from_slice(&ctx.vecs[idx].data);
        data.extend_from_slice(&ctx.vecs[oidx].data);
        if clone_children(ctx, &mut data, slots, shape_id).is_none() {
            return 0;
        }
        push_vec(ctx, JitVec { elem_slots: slots, max_len, capacity: new_logical_cap, data })
    }
}

pub(super) extern "C" fn jit_vec_truncate(
    ctx: *mut JitContext,
    handle: u64,
    len_raw: u64,
    is_signed: u8,
    moved: u8,
) -> u64 {
    let ctx = unsafe { &mut *ctx };
    let Some(new_len) = parse_index(ctx, len_raw, is_signed) else {
        return 0;
    };
    let idx = handle as usize;
    let Some((slots, max_len, cap)) =
        ctx.vecs.get(idx).map(|v| (v.elem_slots, v.max_len, v.capacity))
    else {
        ctx.fault = FAULT_INVALID_VALUE;
        return 0;
    };
    let keep = new_len.saturating_mul(slots);
    if moved != 0 {
        ctx.vecs[idx].data.truncate(keep);
        sync_vec_header(ctx, idx);
        handle
    } else {
        let actual = keep.min(ctx.vecs[idx].data.len());
        let data = SliceExt::to_vec_in(&ctx.vecs[idx].data[..actual], Arena);
        if !check_mem(ctx, data.capacity().saturating_mul(8)) {
            return 0;
        }
        push_vec(ctx, JitVec { elem_slots: slots, max_len, capacity: cap, data })
    }
}

pub(super) extern "C" fn jit_vec_reverse(ctx: *mut JitContext, handle: u64, moved: u8) -> u64 {
    let ctx = unsafe { &mut *ctx };
    let idx = handle as usize;
    let Some((slots, max_len, cap)) =
        ctx.vecs.get(idx).map(|v| (v.elem_slots, v.max_len, v.capacity))
    else {
        ctx.fault = FAULT_INVALID_VALUE;
        return 0;
    };
    let rev = |data: &mut [u64]| {
        if slots == 1 {
            data.reverse();
        } else {
            let count = data.len() / slots;
            for i in 0..count / 2 {
                let a = i * slots;
                let b = (count - 1 - i) * slots;
                for s in 0..slots {
                    data.swap(a + s, b + s);
                }
            }
        }
    };
    if moved != 0 {
        rev(&mut ctx.vecs[idx].data);
        handle
    } else {
        let mut data = ctx.vecs[idx].data.clone();
        rev(&mut data);
        if !check_mem(ctx, data.capacity().saturating_mul(8)) {
            return 0;
        }
        push_vec(ctx, JitVec { elem_slots: slots, max_len, capacity: cap, data })
    }
}

pub(super) extern "C" fn jit_vec_swap(
    ctx: *mut JitContext,
    handle: u64,
    l_raw: u64,
    l_signed: u8,
    r_raw: u64,
    r_signed: u8,
    moved: u8,
) -> u64 {
    let ctx = unsafe { &mut *ctx };
    let (Some(l), Some(r)) = (parse_index(ctx, l_raw, l_signed), parse_index(ctx, r_raw, r_signed)) else {
        return 0;
    };
    let idx = handle as usize;
    let Some((len, slots, max_len, cap)) =
        ctx.vecs.get(idx).map(|v| (v.len(), v.elem_slots, v.max_len, v.capacity))
    else {
        ctx.fault = FAULT_INVALID_VALUE;
        return 0;
    };
    if l >= len || r >= len {
        ctx.fault = FAULT_INVALID_VALUE;
        return 0;
    }
    let do_swap = |data: &mut [u64]| {
        if l != r {
            for s in 0..slots {
                data.swap(l * slots + s, r * slots + s);
            }
        }
    };
    if moved != 0 {
        do_swap(&mut ctx.vecs[idx].data);
        handle
    } else {
        let mut data = ctx.vecs[idx].data.clone();
        do_swap(&mut data);
        if !check_mem(ctx, data.capacity().saturating_mul(8)) {
            return 0;
        }
        push_vec(ctx, JitVec { elem_slots: slots, max_len, capacity: cap, data })
    }
}

/// Pops last element into `ctx.vec_tmp[..elem_slots]`, sets `ctx.wide_tmp[0] = 1`
/// (Some) or `0` (None), and returns the updated vector handle.
pub(super) extern "C" fn jit_vec_pop(ctx: *mut JitContext, handle: u64, moved: u8) -> u64 {
    let ctx = unsafe { &mut *ctx };
    let idx = handle as usize;
    let Some((len, slots, max_len, cap)) =
        ctx.vecs.get(idx).map(|v| (v.len(), v.elem_slots, v.max_len, v.capacity))
    else {
        ctx.fault = FAULT_INVALID_VALUE;
        return 0;
    };
    if len == 0 {
        ctx.wide_tmp[0] = 0;
        if moved != 0 {
            return handle;
        }
        return push_vec(ctx, JitVec { elem_slots: slots, max_len, capacity: cap, data: ArenaVec::new_in(Arena) });
    }
    let keep = (len - 1) * slots;
    ctx.vec_tmp[..slots].copy_from_slice(&ctx.vecs[idx].data[keep..keep + slots]);
    ctx.wide_tmp[0] = 1;
    if moved != 0 {
        ctx.vecs[idx].data.truncate(keep);
        sync_vec_header(ctx, idx);
        handle
    } else {
        let data = SliceExt::to_vec_in(&ctx.vecs[idx].data[..keep], Arena);
        if !check_mem(ctx, data.capacity().saturating_mul(8)) {
            return 0;
        }
        push_vec(ctx, JitVec { elem_slots: slots, max_len, capacity: cap, data })
    }
}

/// Removes element at `index` into `ctx.vec_tmp[..elem_slots]` and returns updated handle.
pub(super) extern "C" fn jit_vec_remove(
    ctx: *mut JitContext,
    handle: u64,
    index_raw: u64,
    is_signed: u8,
    moved: u8,
) -> u64 {
    let ctx = unsafe { &mut *ctx };
    let Some(pos) = parse_index(ctx, index_raw, is_signed) else {
        return 0;
    };
    let idx = handle as usize;
    let Some((len, slots, max_len, cap)) =
        ctx.vecs.get(idx).map(|v| (v.len(), v.elem_slots, v.max_len, v.capacity))
    else {
        ctx.fault = FAULT_INVALID_VALUE;
        return 0;
    };
    if pos >= len {
        ctx.fault = FAULT_INVALID_VALUE;
        return 0;
    }
    let start = pos * slots;
    ctx.vec_tmp[..slots].copy_from_slice(&ctx.vecs[idx].data[start..start + slots]);
    if moved != 0 {
        ctx.vecs[idx].data.drain(start..start + slots);
        sync_vec_header(ctx, idx);
        handle
    } else {
        let mut data = ArenaVec::with_capacity_in((len - 1) * slots, Arena);
        data.extend_from_slice(&ctx.vecs[idx].data[..start]);
        data.extend_from_slice(&ctx.vecs[idx].data[start + slots..]);
        if !check_mem(ctx, data.capacity().saturating_mul(8)) {
            return 0;
        }
        push_vec(ctx, JitVec { elem_slots: slots, max_len, capacity: cap, data })
    }
}
