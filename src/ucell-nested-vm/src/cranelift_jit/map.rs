//! Managed `Map<K, V>` arena runtime helpers for Tier 1 Cranelift JIT.
//!
//! Preserves insertion order (matching the VM `OrderedMap` semantics) while
//! keeping O(1) amortized lookup, insertion, and removal via an index `HashMap`
//! alongside a dense entry vector.

use std::borrow::Borrow;
use std::collections::HashMap;
use std::hash::Hash;

use super::{JitContext, FAULT_INVALID_VALUE, FAULT_MEMORY};

#[derive(Clone)]
pub(super) struct OrderedTable<K, V> {
    pub entries: Vec<Option<(K, V)>>,
    pub index: HashMap<K, usize>,
    ordinal_cursor: (usize, usize),
}

impl<K: Eq + Hash + Clone, V> OrderedTable<K, V> {
    pub(super) fn new() -> Self {
        Self {
            entries: Vec::new(),
            index: HashMap::new(),
            ordinal_cursor: (0, 0),
        }
    }

    pub(super) fn with_capacity(cap: usize) -> Self {
        Self {
            entries: Vec::with_capacity(cap),
            index: HashMap::with_capacity(cap),
            ordinal_cursor: (0, 0),
        }
    }

    pub(super) fn len(&self) -> usize {
        self.index.len()
    }

    pub(super) fn capacity(&self) -> usize {
        self.entries.capacity().max(self.index.capacity())
    }

    pub(super) fn contains_key<Q>(&self, key: &Q) -> bool
    where
        K: Borrow<Q>,
        Q: Hash + Eq + ?Sized,
    {
        self.index.contains_key(key)
    }

    pub(super) fn get<Q>(&self, key: &Q) -> Option<&V>
    where
        K: Borrow<Q>,
        Q: Hash + Eq + ?Sized,
    {
        let &pos = self.index.get(key)?;
        self.entries.get(pos)?.as_ref().map(|(_, v)| v)
    }

    fn get_mut<Q>(&mut self, key: &Q) -> Option<&mut V>
    where
        K: Borrow<Q>,
        Q: Hash + Eq + ?Sized,
    {
        let &pos = self.index.get(key)?;
        self.entries.get_mut(pos)?.as_mut().map(|(_, value)| value)
    }

    pub(super) fn insert(&mut self, key: K, val: V) {
        use std::collections::hash_map::Entry;
        match self.index.entry(key) {
            Entry::Occupied(entry) => {
                self.entries[*entry.get()].as_mut().expect("live map index").1 = val;
            }
            Entry::Vacant(entry) => {
                let key = entry.key().clone();
                entry.insert(self.entries.len());
                self.entries.push(Some((key, val)));
            }
        }
    }

    pub(super) fn remove<Q>(&mut self, key: &Q) -> Option<V>
    where
        K: Borrow<Q>,
        Q: Hash + Eq + ?Sized,
    {
        let pos = self.index.remove(key)?;
        self.ordinal_cursor = (0, 0);
        let (_, val) = self.entries.get_mut(pos)?.take()?;
        if self.entries.len() > 64 && self.index.len() * 2 < self.entries.len() {
            self.compact();
        }
        Some(val)
    }

    fn compact(&mut self) {
        let mut compacted = Vec::with_capacity(self.index.len());
        self.index.clear();
        for entry in self.entries.drain(..).flatten() {
            let pos = compacted.len();
            self.index.insert(entry.0.clone(), pos);
            compacted.push(Some(entry));
        }
        self.entries = compacted;
        self.ordinal_cursor = (0, 0);
    }

    // A forward traversal visits each physical slot once, including tombstones.
    fn at(&mut self, ordinal: usize) -> Option<(&(K, V), usize)> {
        if ordinal >= self.len() { return None; }
        if self.len() == self.entries.len() {
            return Some((self.entries[ordinal].as_ref()?, 1));
        }
        let (rank, start) = if ordinal >= self.ordinal_cursor.0 { self.ordinal_cursor } else { (0, 0) };
        let (offset, entry) = self.entries[start..].iter().enumerate()
            .filter_map(|(i, e)| Some((i, e.as_ref()?))).nth(ordinal - rank)?;
        self.ordinal_cursor = (ordinal, start + offset);
        Some((entry, offset + 1))
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = &(K, V)> {
        self.entries.iter().flatten()
    }
}

impl<K: PartialEq, V: PartialEq> PartialEq for OrderedTable<K, V> {
    fn eq(&self, other: &Self) -> bool {
        self.index.len() == other.index.len()
            && self.entries.iter().flatten().eq(other.entries.iter().flatten())
    }
}

pub(super) enum JitMap {
    Scalar {
        max_len: usize,
        entries: OrderedTable<u64, u64>,
    },
    Multi {
        key_slots: usize,
        val_slots: usize,
        max_len: usize,
        entries: OrderedTable<Vec<u64>, Vec<u64>>,
    },
}

impl JitMap {
    pub(super) fn len(&self) -> usize {
        match self {
            Self::Scalar { entries, .. } => entries.len(),
            Self::Multi { entries, .. } => entries.len(),
        }
    }
    pub(super) fn clone_map(&self) -> Self {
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
    pub(super) fn estimated_bytes(&self) -> usize {
        match self {
            Self::Scalar { entries, .. } => entries.capacity().saturating_mul(32),
            Self::Multi { key_slots, val_slots, entries, .. } => {
                entries.capacity().saturating_mul((key_slots + val_slots + 4) * 8)
            }
        }
    }
}

/// Load one insertion-ordered entry for MIR Map ordinal traversal. The key
/// occupies the first slot; String keys need a new independently mutable text.
pub(super) extern "C" fn jit_map_at(ctx: *mut JitContext, handle: u64, index: u64, text_key: u8) {
    let ctx = unsafe { &mut *ctx };
    let mut load = || -> Option<()> {
        let map = ctx.maps.get_mut(usize::try_from(handle).ok()?)?;
        let index = usize::try_from(index).ok()?;
        let cost = match map {
            JitMap::Scalar { entries, .. } => {
                let (&(key, value), cost) = entries.at(index)?;
                ctx.vec_tmp[..2].copy_from_slice(&[key, value]);
                cost
            }
            JitMap::Multi { entries, .. } => {
                let ((key, value), cost) = entries.at(index)?;
                let [key] = key.as_slice() else { return None };
                ctx.vec_tmp[0] = *key;
                ctx.vec_tmp.get_mut(1..=value.len())?.copy_from_slice(value);
                cost
            }
        };
        ctx.slice_fuel = ctx.slice_fuel.saturating_sub(cost as i64);
        if ctx.slice_fuel < 0 && super::jit_safepoint(ctx) != 0 {
            return None;
        }
        if text_key != 0 {
            let id = usize::try_from(ctx.vec_tmp[0]).ok()?;
            let len = ctx.map_strings.get_index(id)?.len();
            if !check_mem(ctx, len) { return None; }
            ctx.vec_tmp[0] = ctx.texts.len() as u64;
            ctx.texts.push(ctx.map_strings.get_index(id)?.to_string());
        }
        Some(())
    };
    if load().is_none() && ctx.fault == 0 { ctx.fault = FAULT_INVALID_VALUE; }
}

pub(super) fn check_mem(ctx: &mut JitContext, extra_bytes: usize) -> bool {
    let next = ctx.heap_bytes.saturating_add(extra_bytes);
    if next > ctx.max_memory_bytes {
        ctx.fault = FAULT_MEMORY;
        return false;
    }
    ctx.heap_bytes = next;
    true
}

pub(super) enum KeySource<'a> {
    Host(&'a str),
    Text(u64),
}

pub(super) fn string_key_id(ctx: &mut JitContext, source: KeySource<'_>, insert: bool) -> Option<u64> {
    let key = match source {
        KeySource::Host(s) => s,
        KeySource::Text(handle) => match super::text::resolve_str(ctx, handle) {
            Some(s) => s,
            None => { ctx.fault = FAULT_INVALID_VALUE; return None; }
        },
    };
    if let Some(index) = ctx.map_strings.get_index_of(key) {
        return Some(index as u64);
    }
    if !insert {
        return Some(u64::MAX);
    }
    // Charge one byte buffer and a conservative allowance for the dense entry,
    // cached hash, bucket index and spare capacity before allocating the key.
    const METADATA: usize = 2 * (size_of::<Box<str>>() + 2 * size_of::<usize>());
    let available = ctx.max_memory_bytes.saturating_sub(ctx.heap_bytes);
    let bytes = key.len().saturating_add(METADATA);
    if bytes > available {
        ctx.fault = FAULT_MEMORY;
        return None;
    }
    let owned = Box::<str>::from(key);
    ctx.heap_bytes += bytes;
    Some(ctx.map_strings.insert_full(owned).0 as u64)
}

pub(super) const KEY_CACHE_SIZE: usize = 8;

pub(super) extern "C" fn jit_map_string_key(ctx: *mut JitContext, text: u64, insert: u8) -> u64 {
    let ctx = unsafe { &mut *ctx };
    let index = text as usize % KEY_CACHE_SIZE;
    if let Some((source, interned)) = ctx.string_key_cache[index] {
        if source == text {
            return interned;
        }
    }
    let Some(handle) = string_key_id(ctx, KeySource::Text(text), insert != 0) else { return 0; };
    if handle != u64::MAX {
        ctx.string_key_cache[index] = Some((text, handle));
    }
    handle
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
            entries: OrderedTable::new(),
        }
    } else {
        JitMap::Multi {
            key_slots: key_slots as usize,
            val_slots: val_slots as usize,
            max_len: max_len as usize,
            entries: OrderedTable::new(),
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
            if entries.len() >= *max_len && !entries.contains_key(&key) {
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
    let old_bytes = ctx.maps[target_idx].estimated_bytes();
    match &mut ctx.maps[target_idx] {
        JitMap::Multi { key_slots, val_slots, max_len, entries } => {
            let key = &ctx.map_key_tmp[..*key_slots];
            let value = &ctx.vec_tmp[..*val_slots];
            if let Some(existing) = entries.get_mut(key) {
                existing.copy_from_slice(value);
                return target_idx as u64;
            }
            if entries.len() >= *max_len {
                ctx.fault = FAULT_INVALID_VALUE;
                return 0;
            }
            entries.insert(key.to_vec(), value.to_vec());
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
    let found = match ctx.maps.get(handle as usize) {
        Some(JitMap::Multi { key_slots, entries, .. }) => {
            entries.get(&ctx.map_key_tmp[..*key_slots])
        }
        _ => {
            ctx.fault = FAULT_INVALID_VALUE;
            return 0;
        }
    };
    match found {
        Some(v) => {
            ctx.vec_tmp[..v.len()].copy_from_slice(v);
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
    let key_tmp = &ctx.map_key_tmp;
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
