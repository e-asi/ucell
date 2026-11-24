//! Managed `Binary` (`Vec<u8>`) arena runtime helpers for Tier 1 Cranelift JIT.
//!
//! Each `Binary` value in JIT code is a `u64` index into `JitContext::binaries`.
//! All buffers live inside `JitContext` and are dropped automatically when the
//! invocation returns, enforcing `MAX_HEAP_BYTES` and `max_memory_bytes`.

use ucellc_mir::sum_layout::MAX_HEAP_BYTES;

use super::{JitContext, FAULT_INVALID_VALUE, FAULT_MEMORY};

fn check_alloc(ctx: &mut JitContext, extra_bytes: usize) -> bool {
    let next = ctx.heap_bytes.saturating_add(extra_bytes);
    if next > ctx.max_memory_bytes {
        ctx.fault = FAULT_MEMORY;
        return false;
    }
    ctx.heap_bytes = next;
    true
}

pub(super) extern "C" fn jit_binary_new(ctx: *mut JitContext) -> u64 {
    let ctx = unsafe { &mut *ctx };
    let id = ctx.binaries.len() as u64;
    ctx.binaries.push(Vec::new());
    id
}

pub(super) extern "C" fn jit_binary_clone(ctx: *mut JitContext, handle: u64) -> u64 {
    let ctx = unsafe { &mut *ctx };
    let Some(src) = ctx.binaries.get(handle as usize) else {
        ctx.fault = FAULT_INVALID_VALUE;
        return 0;
    };
    let cloned = src.clone();
    if !check_alloc(ctx, cloned.capacity()) {
        return 0;
    }
    let id = ctx.binaries.len() as u64;
    ctx.binaries.push(cloned);
    id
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
    let Some(len) = ctx.binaries.get(idx).map(Vec::len) else {
        ctx.fault = FAULT_INVALID_VALUE;
        return 0;
    };
    if len >= MAX_HEAP_BYTES {
        ctx.fault = FAULT_INVALID_VALUE;
        return 0;
    }

    if moved != 0 {
        let old_cap = ctx.binaries[idx].capacity();
        ctx.binaries[idx].push(byte);
        let new_cap = ctx.binaries[idx].capacity();
        if new_cap > old_cap && !check_alloc(ctx, new_cap - old_cap) {
            return 0;
        }
        handle
    } else {
        let mut cloned = Vec::with_capacity(len + 1);
        cloned.extend_from_slice(&ctx.binaries[idx]);
        cloned.push(byte);
        if !check_alloc(ctx, cloned.capacity()) {
            return 0;
        }
        let id = ctx.binaries.len() as u64;
        ctx.binaries.push(cloned);
        id
    }
}

pub(super) extern "C" fn jit_binary_concat(
    ctx: *mut JitContext,
    left: u64,
    right: u64,
) -> u64 {
    let ctx = unsafe { &mut *ctx };
    let (Some(l), Some(r)) = (ctx.binaries.get(left as usize), ctx.binaries.get(right as usize)) else {
        ctx.fault = FAULT_INVALID_VALUE;
        return 0;
    };
    let Some(total) = l.len().checked_add(r.len()) else {
        ctx.fault = FAULT_INVALID_VALUE;
        return 0;
    };
    if total > MAX_HEAP_BYTES {
        ctx.fault = FAULT_INVALID_VALUE;
        return 0;
    }
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(l);
    out.extend_from_slice(r);
    if !check_alloc(ctx, out.capacity()) {
        return 0;
    }
    let id = ctx.binaries.len() as u64;
    ctx.binaries.push(out);
    id
}

pub(super) extern "C" fn jit_binary_len(ctx: *mut JitContext, handle: u64) -> u64 {
    let ctx = unsafe { &*ctx };
    ctx.binaries.get(handle as usize).map_or(0, |b| b.len() as u64)
}

pub(super) extern "C" fn jit_binary_index(
    ctx: *mut JitContext,
    handle: u64,
    index: u64,
    is_signed: u8,
) -> u64 {
    let ctx = unsafe { &mut *ctx };
    let idx = if is_signed != 0 {
        let s = index as i64;
        if s < 0 {
            ctx.fault = FAULT_INVALID_VALUE;
            return 0;
        }
        s as usize
    } else {
        index as usize
    };
    match ctx.binaries.get(handle as usize).and_then(|b| b.get(idx)) {
        Some(&byte) => u64::from(byte),
        None => {
            ctx.fault = FAULT_INVALID_VALUE;
            0
        }
    }
}

pub(super) extern "C" fn jit_binary_eq(ctx: *mut JitContext, left: u64, right: u64) -> u8 {
    let ctx = unsafe { &*ctx };
    match (ctx.binaries.get(left as usize), ctx.binaries.get(right as usize)) {
        (Some(a), Some(b)) => u8::from(a == b),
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
    let Some(sliced) = ctx
        .binaries
        .get(handle as usize)
        .and_then(|b| b.get(start..end))
        .map(<[u8]>::to_vec)
    else {
        ctx.fault = FAULT_INVALID_VALUE;
        return 0;
    };
    if !check_alloc(ctx, sliced.capacity()) {
        return 0;
    }
    let id = ctx.binaries.len() as u64;
    ctx.binaries.push(sliced);
    id
}
