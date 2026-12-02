//! Managed `Binary` (`CowBinary`: `Rc<Vec<u8>>` + `(start, end)` sub-binary view)
//! runtime helpers for Tier 1 Cranelift JIT.
//!
//! - `binary:slice` and `rest/binary` pattern matching are O(1) zero-copy sub-binary views.
//! - `clone(bin)` is an O(1) `Rc::clone` with zero byte copy.
//! - `binary:push` / `binary:push_pair` append in-place in amortized O(1) when exclusively owned
//!   (`Rc::strong_count == 1 && end == data.len()`), and fall back to Copy-On-Write otherwise.

use std::ops::Deref;
use std::rc::Rc;
use ucellc_mir::sum_layout::max_heap_bytes;

use super::{JitContext, FAULT_INVALID_VALUE, FAULT_MEMORY};

#[derive(Clone, Debug)]
pub struct CowBinary {
    // Only the active JIT invocation holds these views. Values crossing its
    // boundary are materialized separately by the argument and result codecs.
    pub(super) data: Rc<Vec<u8>>,
    pub(super) start: usize,
    pub(super) end: usize,
}

impl CowBinary {
    #[inline]
    pub fn from_vec(bytes: Vec<u8>) -> Self {
        let end = bytes.len();
        Self { data: Rc::new(bytes), start: 0, end }
    }

    #[inline]
    pub fn as_slice(&self) -> &[u8] {
        &self.data[self.start..self.end]
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.end - self.start
    }

    #[inline]
    #[allow(dead_code)]
    pub fn capacity(&self) -> usize {
        self.data.capacity()
    }

    #[inline]
    pub fn slice_view(&self, start: usize, end: usize) -> Option<Self> {
        if start > end || end > self.len() {
            return None;
        }
        Some(Self {
            data: Rc::clone(&self.data),
            start: self.start + start,
            end: self.start + end,
        })
    }

    #[inline]
    pub fn to_vec(&self) -> Vec<u8> {
        self.as_slice().to_vec()
    }
}

impl Deref for CowBinary {
    type Target = [u8];
    #[inline]
    fn deref(&self) -> &[u8] {
        self.as_slice()
    }
}

fn check_alloc(ctx: &mut JitContext, extra_bytes: usize) -> bool {
    let next = ctx.heap_bytes.saturating_add(extra_bytes);
    if next > ctx.max_memory_bytes {
        ctx.fault = FAULT_MEMORY;
        return false;
    }
    ctx.heap_bytes = next;
    true
}

pub(super) fn push_view(ctx: &mut JitContext, view: CowBinary) -> Option<u64> {
    if !check_alloc(ctx, size_of::<super::vec::VecHeader<u8>>()) {
        return None;
    }
    let id = ctx.binaries.len() as u64;
    let slice = view.as_slice();
    ctx.binary_headers.push(super::vec::VecHeader {
        ptr: slice.as_ptr(),
        len: slice.len() as u64,
    });
    ctx.binary_headers_ptr = ctx.binary_headers.as_ptr();
    ctx.binaries.push(view);
    Some(id)
}

pub(super) fn push_buffer(ctx: &mut JitContext, bytes: Vec<u8>) -> Option<u64> {
    push_view(ctx, CowBinary::from_vec(bytes))
}

pub(super) extern "C" fn jit_binary_new(ctx: *mut JitContext) -> u64 {
    let ctx = unsafe { &mut *ctx };
    push_buffer(ctx, Vec::new()).unwrap_or(0)
}

pub(super) extern "C" fn jit_binary_clone(ctx: *mut JitContext, handle: u64) -> u64 {
    let ctx = unsafe { &mut *ctx };
    let Some(view) = ctx.binaries.get(handle as usize).cloned() else {
        ctx.fault = FAULT_INVALID_VALUE;
        return 0;
    };
    // O(1) zero-copy refcounted clone.
    push_view(ctx, view).unwrap_or(0)
}

pub(super) extern "C" fn jit_binary_push(
    ctx: *mut JitContext,
    handle: u64,
    byte_val: u64,
    is_signed: u8,
    moved: u8,
) -> u64 {
    let ctx = unsafe { &mut *ctx };
    let byte = if is_signed != 0 {
        let signed = byte_val as i64;
        if !(0..=255).contains(&signed) {
            ctx.fault = FAULT_INVALID_VALUE;
            return 0;
        }
        signed as u8
    } else {
        if byte_val > 255 {
            ctx.fault = FAULT_INVALID_VALUE;
            return 0;
        }
        byte_val as u8
    };

    let idx = handle as usize;
    let Some(len) = ctx.binaries.get(idx).map(CowBinary::len) else {
        ctx.fault = FAULT_INVALID_VALUE;
        return 0;
    };
    if len >= max_heap_bytes() {
        ctx.fault = FAULT_INVALID_VALUE;
        return 0;
    }

    if moved != 0 {
        let slot = &mut ctx.binaries[idx];
        let at_tail = slot.end == slot.data.len();
        if at_tail {
            if let Some(vec) = Rc::get_mut(&mut slot.data) {
                let old_cap = vec.capacity();
                vec.push(byte);
                slot.end += 1;
                let new_cap = vec.capacity();
                let slice = slot.as_slice();
                ctx.binary_headers[idx] = super::vec::VecHeader {
                    ptr: slice.as_ptr(),
                    len: slice.len() as u64,
                };
                if new_cap > old_cap && !check_alloc(ctx, new_cap - old_cap) {
                    return 0;
                }
                return handle;
            }
        }
        // COW fallback when shared with a sub-binary or clone.
        let mut owned = Vec::with_capacity(len + 1);
        owned.extend_from_slice(slot.as_slice());
        owned.push(byte);
        let cap = owned.capacity();
        *slot = CowBinary::from_vec(owned);
        let slice = slot.as_slice();
        ctx.binary_headers[idx] = super::vec::VecHeader {
            ptr: slice.as_ptr(),
            len: slice.len() as u64,
        };
        if !check_alloc(ctx, cap) {
            return 0;
        }
        handle
    } else {
        let mut cloned = Vec::with_capacity(len + 1);
        cloned.extend_from_slice(ctx.binaries[idx].as_slice());
        cloned.push(byte);
        if !check_alloc(ctx, cloned.capacity()) {
            return 0;
        }
        push_buffer(ctx, cloned).unwrap_or(0)
    }
}

/// Delay the first append only across infallible scalar instructions. Both
/// handles must be consumed, so the intermediate buffer cannot be observed.
pub(super) fn pair_follows(
    f: &ucellc_mir::nested::Function, ops: &[ucellc_mir::nested::Op], block: usize,
    first: usize, intermediate: ucellc_mir::nested::Reg,
    plan: &ucellc_mir::vector_liveness::VectorPlan,
) -> bool {
    use ucellc_mir::nested::{Binary, Op};
    use ucellc_mir::sum_layout::{Value, ValueShape};
    let mut divisor = None;
    for (at, op) in ops.iter().enumerate().skip(first + 1).take(8) {
        match op {
            Op::BinaryPush { source, .. } => return *source == intermediate && plan.moves_update_source(block, at),
            Op::Const { dest, value: Value::U64(n) } => divisor = (*n != 0).then_some(*dest),
            Op::Binary { op: Binary::Divide | Binary::Remainder, left, right, .. }
                if f.kinds[left.0] == ValueShape::U64 && Some(*right) == divisor => {}
            Op::Binary { op: Binary::Bits(bit), left, .. }
                if !bit.is_shift() && f.kinds[left.0] == ValueShape::U64 => {}
            _ => return false,
        }
    }
    false
}

pub(super) extern "C" fn jit_binary_push_pair(raw: *mut JitContext, handle: u64, a: u64, b: u64) {
    let ctx = unsafe { &mut *raw };
    let idx = handle as usize;
    let Some(slot) = ctx.binaries.get_mut(idx) else {
        ctx.fault = FAULT_INVALID_VALUE;
        return;
    };
    let len = slot.len();
    if (a | b) <= 255 && len <= max_heap_bytes().saturating_sub(2) && slot.end == slot.data.len() {
        if let Some(bytes) = Rc::get_mut(&mut slot.data) {
            if bytes.capacity() - bytes.len() >= 2 {
                bytes.extend_from_slice(&[a as u8, b as u8]);
                slot.end += 2;
                ctx.binary_headers[idx].len = (len + 2) as u64;
                return;
            }
        }
    }
    // Preserve the exact growth charges, COW semantics, and first failing append.
    jit_binary_push(raw, handle, a, 0, 1);
    if unsafe { (*raw).fault } == 0 {
        jit_binary_push(raw, handle, b, 0, 1);
    }
}

pub(super) extern "C" fn jit_binary_concat(
    ctx: *mut JitContext,
    left: u64,
    right: u64,
    moved: u8,
) -> u64 {
    let ctx = unsafe { &mut *ctx };
    let l_idx = left as usize;
    let r_idx = right as usize;
    let (Some(l_len), Some(r_view)) = (
        ctx.binaries.get(l_idx).map(CowBinary::len),
        ctx.binaries.get(r_idx).cloned(),
    ) else {
        ctx.fault = FAULT_INVALID_VALUE;
        return 0;
    };
    let Some(total) = l_len.checked_add(r_view.len()) else {
        ctx.fault = FAULT_INVALID_VALUE;
        return 0;
    };
    if total > max_heap_bytes() {
        ctx.fault = FAULT_INVALID_VALUE;
        return 0;
    }
    if moved != 0 && l_idx != r_idx {
        let slot = &mut ctx.binaries[l_idx];
        if slot.end == slot.data.len() {
            if let Some(vec) = Rc::get_mut(&mut slot.data) {
                let old_cap = vec.capacity();
                vec.extend_from_slice(r_view.as_slice());
                slot.end = vec.len();
                let new_cap = vec.capacity();
                let slice = slot.as_slice();
                ctx.binary_headers[l_idx] = super::vec::VecHeader {
                    ptr: slice.as_ptr(),
                    len: slice.len() as u64,
                };
                if new_cap > old_cap && !check_alloc(ctx, new_cap - old_cap) {
                    return 0;
                }
                return left;
            }
        }
    }
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(ctx.binaries[l_idx].as_slice());
    out.extend_from_slice(r_view.as_slice());
    if !check_alloc(ctx, out.capacity()) {
        return 0;
    }
    push_buffer(ctx, out).unwrap_or(0)
}

pub(super) extern "C" fn jit_binary_eq(ctx: *mut JitContext, left: u64, right: u64) -> u8 {
    let ctx = unsafe { &*ctx };
    match (ctx.binaries.get(left as usize), ctx.binaries.get(right as usize)) {
        (Some(a), Some(b)) => u8::from(a.as_slice() == b.as_slice()),
        _ => 0,
    }
}

pub(super) extern "C" fn jit_binary_slice(
    ctx: *mut JitContext,
    handle: u64,
    start_raw: u64,
    start_signed: u8,
    end_raw: u64,
    end_signed: u8,
) -> u64 {
    let ctx = unsafe { &mut *ctx };
    let parse = |raw: u64, signed: u8| -> Option<usize> {
        if signed != 0 {
            usize::try_from(raw as i64).ok()
        } else {
            usize::try_from(raw).ok()
        }
    };
    let (Some(start), Some(end)) = (parse(start_raw, start_signed), parse(end_raw, end_signed)) else {
        ctx.fault = FAULT_INVALID_VALUE;
        return 0;
    };
    let Some(view) = ctx
        .binaries
        .get(handle as usize)
        .and_then(|b| b.slice_view(start, end))
    else {
        ctx.fault = FAULT_INVALID_VALUE;
        return 0;
    };
    // O(1) zero-copy sub-binary view sharing the underlying Rc<Vec<u8>>.
    push_view(ctx, view).unwrap_or(0)
}
