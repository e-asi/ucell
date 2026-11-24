//! Managed `Map<K, V>` arena runtime helpers for Tier 1 Cranelift JIT.
//!
//! Uses a fast unboxed `HashMap<u64, u64>` path for 1-slot scalar keys/values
//! (e.g. `Map<u64, u64>`, `Map<i64, u64>`, `Map<atom, i64>`) and a general
//! flattened-slot `HashMap<Vec<u64>, Vec<u64>>` for multi-slot keys/values.

use std::collections::HashMap;

use super::{JitContext, FAULT_INVALID_VALUE, FAULT_MEMORY};

pub(super) enum JitMap {
    Scalar {
        max_len: usize,
        entries: HashMap<u64, u64>,
    },
    Multi {
        key_slots: usize,
        val_slots: usize,
        max_len: usize,
        entries: HashMap<Vec<u64>, Vec<u64>>,
    },
}

impl JitMap {
    fn len(&self) -> usize {
        match self {
            Self::Scalar { entries, .. } => entries.len(),
            Self::Multi { entries, .. } => entries.len(),
        }
    }
    fn clone_map(&self) -> Self {
        match self {
            Self::Scalar { max_len, entries } => Self::Scalar {
                max_len: *max_len,
                entries: entries.clone(),
            },
            Self::Multi { key_slots, val_slots, max_len, entries } => Self::Multi {
                key_slots: *key_slots,
                val_slots: *val_slots,
                max_len: *max_len,
                entries: entries.clone(),
            },
        }
    }
    fn estimated_bytes(&self) -> usize {
        match self {
            Self::Scalar { entries, .. } => entries.capacity().saturating_mul(24),
            Self::Multi { key_slots, val_slots, entries, .. } => {
                entries.capacity().saturating_mul((key_slots + val_slots + 2) * 8)
            }
        }
    }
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

pub(super) extern "C" fn jit_map_new(
    ctx: *mut JitContext,
    key_slots: u32,
    val_slots: u32,
    max_len: u64,
) -> u64 {
    let ctx = unsafe { &mut *ctx };
    let id = ctx.maps.len() as u64;
    let map = if key_slots == 1 && val_slots == 1 {
        JitMap::Scalar {
            max_len: max_len as usize,
            entries: HashMap::new(),
        }
    } else {
        JitMap::Multi {
            key_slots: key_slots as usize,
            val_slots: val_slots as usize,
            max_len: max_len as usize,
            entries: HashMap::new(),
        }
    };
    ctx.maps.push(map);
    id
}

pub(super) extern "C" fn jit_map_clone(ctx: *mut JitContext, handle: u64) -> u64 {
    let ctx = unsafe { &mut *ctx };
    let Some(cloned) = ctx.maps.get(handle as usize).map(JitMap::clone_map) else {
        ctx.fault = FAULT_INVALID_VALUE;
        return 0;
    };
    if !check_mem(ctx, cloned.estimated_bytes()) {
        return 0;
    }
    let id = ctx.maps.len() as u64;
    ctx.maps.push(cloned);
    id
}

pub(super) extern "C" fn jit_map_len(ctx: *mut JitContext, handle: u64) -> u64 {
    let ctx = unsafe { &*ctx };
    ctx.maps.get(handle as usize).map_or(0, |m| m.len() as u64)
}

pub(super) extern "C" fn jit_map_put1(
    ctx: *mut JitContext,
    handle: u64,
    key: u64,
    val: u64,
    moved: u8,
) -> u64 {
    let ctx = unsafe { &mut *ctx };
    let idx = handle as usize;
    let target_idx = if moved != 0 {
        if idx >= ctx.maps.len() {
            ctx.fault = FAULT_INVALID_VALUE;
            return 0;
        }
        idx
    } else {
        let Some(cloned) = ctx.maps.get(idx).map(JitMap::clone_map) else {
            ctx.fault = FAULT_INVALID_VALUE;
            return 0;
        };
        if !check_mem(ctx, cloned.estimated_bytes()) {
            return 0;
        }
        let new_id = ctx.maps.len();
        ctx.maps.push(cloned);
        new_id
    };
    let old_bytes = ctx.maps[target_idx].estimated_bytes();
    match &mut ctx.maps[target_idx] {
        JitMap::Scalar { max_len, entries } => {
            if !entries.contains_key(&key) && entries.len() >= *max_len {
                ctx.fault = FAULT_INVALID_VALUE;
                return 0;
            }
            entries.insert(key, val);
        }
        JitMap::Multi { .. } => {
            ctx.fault = FAULT_INVALID_VALUE;
            return 0;
        }
    }
    let new_bytes = ctx.maps[target_idx].estimated_bytes();
    if new_bytes > old_bytes && !check_mem(ctx, new_bytes - old_bytes) {
        return 0;
    }
    target_idx as u64
}

pub(super) extern "C" fn jit_map_get1(ctx: *mut JitContext, handle: u64, key: u64) -> u8 {
    let ctx = unsafe { &mut *ctx };
    match ctx.maps.get(handle as usize) {
        Some(JitMap::Scalar { entries, .. }) => match entries.get(&key) {
            Some(&v) => {
                ctx.wide_tmp[0] = v;
                1
            }
            None => {
                ctx.wide_tmp[0] = 0;
                0
            }
        },
        _ => {
            ctx.fault = FAULT_INVALID_VALUE;
            0
        }
    }
}

pub(super) extern "C" fn jit_map_remove1(
    ctx: *mut JitContext,
    handle: u64,
    key: u64,
    moved: u8,
) -> u64 {
    let ctx = unsafe { &mut *ctx };
    let idx = handle as usize;
    let target_idx = if moved != 0 {
        if idx >= ctx.maps.len() {
            ctx.fault = FAULT_INVALID_VALUE;
            return 0;
        }
        idx
    } else {
        let Some(cloned) = ctx.maps.get(idx).map(JitMap::clone_map) else {
            ctx.fault = FAULT_INVALID_VALUE;
            return 0;
        };
        if !check_mem(ctx, cloned.estimated_bytes()) {
            return 0;
        }
        let new_id = ctx.maps.len();
        ctx.maps.push(cloned);
        new_id
    };
    let removed = match &mut ctx.maps[target_idx] {
        JitMap::Scalar { entries, .. } => entries.remove(&key),
        JitMap::Multi { .. } => {
            ctx.fault = FAULT_INVALID_VALUE;
            return 0;
        }
    };
    match removed {
        Some(v) => {
            ctx.wide_tmp[0] = 1;
            ctx.wide_tmp[1] = v;
        }
        None => {
            ctx.wide_tmp[0] = 0;
            ctx.wide_tmp[1] = 0;
        }
    }
    target_idx as u64
}

/// Multi-slot put: key in `ctx.map_key_tmp[..key_slots]`, value in `ctx.vec_tmp[..val_slots]`.
pub(super) extern "C" fn jit_map_put_tmp(ctx: *mut JitContext, handle: u64, moved: u8) -> u64 {
    let ctx = unsafe { &mut *ctx };
    let idx = handle as usize;
    let target_idx = if moved != 0 {
        if idx >= ctx.maps.len() {
            ctx.fault = FAULT_INVALID_VALUE;
            return 0;
        }
        idx
    } else {
        let Some(cloned) = ctx.maps.get(idx).map(JitMap::clone_map) else {
            ctx.fault = FAULT_INVALID_VALUE;
            return 0;
        };
        if !check_mem(ctx, cloned.estimated_bytes()) {
            return 0;
        }
        let new_id = ctx.maps.len();
        ctx.maps.push(cloned);
        new_id
    };
    let key_tmp = ctx.map_key_tmp;
    let val_tmp = ctx.vec_tmp;
    let old_bytes = ctx.maps[target_idx].estimated_bytes();
    match &mut ctx.maps[target_idx] {
        JitMap::Multi { key_slots, val_slots, max_len, entries } => {
            let k = key_tmp[..*key_slots].to_vec();
            if !entries.contains_key(&k) && entries.len() >= *max_len {
                ctx.fault = FAULT_INVALID_VALUE;
                return 0;
            }
            entries.insert(k, val_tmp[..*val_slots].to_vec());
        }
        JitMap::Scalar { .. } => {
            ctx.fault = FAULT_INVALID_VALUE;
            return 0;
        }
    }
    let new_bytes = ctx.maps[target_idx].estimated_bytes();
    if new_bytes > old_bytes && !check_mem(ctx, new_bytes - old_bytes) {
        return 0;
    }
    target_idx as u64
}

/// Multi-slot get: key in `ctx.map_key_tmp[..key_slots]`; value written to `ctx.vec_tmp[..val_slots]`.
pub(super) extern "C" fn jit_map_get_tmp(ctx: *mut JitContext, handle: u64) -> u8 {
    let ctx = unsafe { &mut *ctx };
    let key_tmp = ctx.map_key_tmp;
    let found = match ctx.maps.get(handle as usize) {
        Some(JitMap::Multi { key_slots, entries, .. }) => {
            entries.get(&key_tmp[..*key_slots]).cloned()
        }
        _ => {
            ctx.fault = FAULT_INVALID_VALUE;
            return 0;
        }
    };
    match found {
        Some(v) => {
            ctx.vec_tmp[..v.len()].copy_from_slice(&v);
            1
        }
        None => 0,
    }
}

/// Multi-slot remove: key in `ctx.map_key_tmp[..key_slots]`; tag in `ctx.wide_tmp[0]`, value in `ctx.vec_tmp`.
pub(super) extern "C" fn jit_map_remove_tmp(ctx: *mut JitContext, handle: u64, moved: u8) -> u64 {
    let ctx = unsafe { &mut *ctx };
    let idx = handle as usize;
    let target_idx = if moved != 0 {
        if idx >= ctx.maps.len() {
            ctx.fault = FAULT_INVALID_VALUE;
            return 0;
        }
        idx
    } else {
        let Some(cloned) = ctx.maps.get(idx).map(JitMap::clone_map) else {
            ctx.fault = FAULT_INVALID_VALUE;
            return 0;
        };
        if !check_mem(ctx, cloned.estimated_bytes()) {
            return 0;
        }
        let new_id = ctx.maps.len();
        ctx.maps.push(cloned);
        new_id
    };
    let key_tmp = ctx.map_key_tmp;
    let removed = match &mut ctx.maps[target_idx] {
        JitMap::Multi { key_slots, entries, .. } => entries.remove(&key_tmp[..*key_slots]),
        JitMap::Scalar { .. } => {
            ctx.fault = FAULT_INVALID_VALUE;
            return 0;
        }
    };
    match removed {
        Some(v) => {
            ctx.wide_tmp[0] = 1;
            ctx.vec_tmp[..v.len()].copy_from_slice(&v);
        }
        None => {
            ctx.wide_tmp[0] = 0;
        }
    }
    target_idx as u64
}

pub(super) extern "C" fn jit_map_eq(ctx: *mut JitContext, left: u64, right: u64) -> u8 {
    let ctx = unsafe { &*ctx };
    match (ctx.maps.get(left as usize), ctx.maps.get(right as usize)) {
        (Some(JitMap::Scalar { entries: a, .. }), Some(JitMap::Scalar { entries: b, .. })) => {
            u8::from(a == b)
        }
        (
            Some(JitMap::Multi { key_slots: ak, val_slots: av, entries: a, .. }),
            Some(JitMap::Multi { key_slots: bk, val_slots: bv, entries: b, .. }),
        ) => u8::from(ak == bk && av == bv && a == b),
        _ => 0,
    }
}
