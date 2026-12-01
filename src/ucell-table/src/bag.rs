//! Sharded multi-value tables (ETS `bag` and `duplicate_bag`-inspired).
//!
//! - `bag` (`allow_duplicates = false`): one key maps to a set of distinct byte
//!   values; inserting an identical `(key, value)` pair is a no-op returning `false`.
//! - `duplicate_bag` (`allow_duplicates = true`): one key maps to a multiset of
//!   byte values; identical `(key, value)` pairs are preserved.
//!
//! Both modes share lock-free atomic entry/byte quotas across shards and always
//! drop evicted/removed storage outside shard locks.

use crate::fast_hash::FastBuildHasher;
use crate::snapshots::Error;
use crate::AlignedShard;
use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, RwLock};

const DEDUP_PROMOTE_THRESHOLD: usize = 16;
/// Approximate per-entry Arc/Vec pointer metadata overhead for accurate reclamation sizing (P1-04).
const PER_OBJECT_RECLAIM_BYTES: usize = 32;

struct BagBucket {
    items: Vec<Arc<[u8]>>,
    /// Lazily promoted in `bag` mode once `items.len() > DEDUP_PROMOTE_THRESHOLD` (P1-08).
    dedup: Option<HashSet<Arc<[u8]>, FastBuildHasher>>,
}

impl BagBucket {
    fn with_first(val: Arc<[u8]>) -> Self {
        Self {
            items: vec![val],
            dedup: None,
        }
    }

    fn contains(&self, value: &[u8]) -> bool {
        if let Some(set) = &self.dedup {
            set.contains(value)
        } else {
            self.items.iter().any(|existing| existing.as_ref() == value)
        }
    }

    fn push(&mut self, val: Arc<[u8]>, allow_duplicates: bool, hasher: FastBuildHasher) {
        if !allow_duplicates {
            if let Some(set) = &mut self.dedup {
                set.insert(Arc::clone(&val));
            } else if self.items.len() >= DEDUP_PROMOTE_THRESHOLD {
                let mut set = HashSet::with_capacity_and_hasher(self.items.len() + 4, hasher);
                for existing in &self.items {
                    set.insert(Arc::clone(existing));
                }
                set.insert(Arc::clone(&val));
                self.dedup = Some(set);
            }
        }
        self.items.push(val);
    }

    fn remove_matching(&mut self, value: &[u8], evicted: &mut Vec<Arc<[u8]>>) -> usize {
        if let Some(set) = &mut self.dedup {
            set.remove(value);
        }
        let mut removed = 0usize;
        let mut i = 0usize;
        while i < self.items.len() {
            if self.items[i].as_ref() == value {
                evicted.push(self.items.swap_remove(i));
                removed += 1;
            } else {
                i += 1;
            }
        }
        removed
    }

    fn reclaim_slots(&self) -> usize {
        self.items
            .capacity()
            .saturating_add(self.dedup.as_ref().map_or(0, HashSet::capacity))
    }
}

type ShardMap = HashMap<Box<[u8]>, BagBucket, FastBuildHasher>;

/// Bounded sharded multi-value table supporting ETS `bag` and `duplicate_bag`.
pub struct BagTable {
    shards: Vec<AlignedShard<ShardMap>>,
    shard_hash: FastBuildHasher,
    allow_duplicates: bool,
    entries: AtomicUsize,
    used_bytes: AtomicUsize,
    max_entries: usize,
    max_bytes: usize,
}

impl BagTable {
    pub fn new(shards: usize, max_entries: usize, max_bytes: usize, allow_duplicates: bool) -> Self {
        assert!(shards > 0);
        let hasher = FastBuildHasher::new();
        Self {
            shards: (0..shards)
                .map(|_| AlignedShard(RwLock::new(HashMap::with_hasher(hasher))))
                .collect(),
            shard_hash: hasher,
            allow_duplicates,
            entries: AtomicUsize::new(0),
            used_bytes: AtomicUsize::new(0),
            max_entries,
            max_bytes,
        }
    }

    pub fn new_bag(shards: usize, max_entries: usize, max_bytes: usize) -> Self {
        Self::new(shards, max_entries, max_bytes, false)
    }

    pub fn new_duplicate_bag(shards: usize, max_entries: usize, max_bytes: usize) -> Self {
        Self::new(shards, max_entries, max_bytes, true)
    }

    pub fn allow_duplicates(&self) -> bool {
        self.allow_duplicates
    }

    pub fn limits(&self) -> (usize, usize) {
        (self.max_entries, self.max_bytes)
    }

    pub fn len(&self) -> usize {
        self.entries.load(Ordering::Acquire)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn used_bytes(&self) -> usize {
        self.used_bytes.load(Ordering::Acquire)
    }

    pub fn reclamation_size(&mut self) -> (usize, usize) {
        let mut slots = 0usize;
        for s in &mut self.shards {
            let map = s.0.get_mut().unwrap_or_else(|e| e.into_inner());
            slots = slots.saturating_add(map.capacity());
            for bucket in map.values() {
                slots = slots.saturating_add(bucket.reclaim_slots());
            }
        }
        let entries = self.entries.load(Ordering::Relaxed);
        let bytes = self
            .used_bytes
            .load(Ordering::Relaxed)
            .saturating_add(entries.saturating_mul(PER_OBJECT_RECLAIM_BYTES));
        (slots, bytes)
    }

    #[inline(always)]
    fn shard(&self, key: &[u8]) -> usize {
        self.shard_hash.shard_index(key, self.shards.len())
    }

    fn try_reserve_entry(&self) -> Result<(), Error> {
        loop {
            let cur = self.entries.load(Ordering::Acquire);
            if cur >= self.max_entries {
                return Err(Error::Full);
            }
            if self
                .entries
                .compare_exchange_weak(cur, cur + 1, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
            {
                return Ok(());
            }
        }
    }

    fn try_reserve_bytes(&self, add: usize) -> Result<(), Error> {
        if add == 0 {
            return Ok(());
        }
        loop {
            let cur = self.used_bytes.load(Ordering::Acquire);
            let next = cur
                .checked_add(add)
                .filter(|n| *n <= self.max_bytes)
                .ok_or(Error::ByteLimit)?;
            if self
                .used_bytes
                .compare_exchange_weak(cur, next, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
            {
                return Ok(());
            }
        }
    }

    /// Insert `(key, value)`. Returns `Ok(false)` in `bag` mode if an identical
    /// `(key, value)` pair already exists; otherwise `Ok(true)`.
    pub fn insert(&self, key: Box<[u8]>, value: Box<[u8]>) -> Result<bool, Error> {
        let shard = self.shard(&key);
        let mut map = self.shards[shard].0
            .write()
            .unwrap_or_else(|e| e.into_inner());
        match map.entry(key) {
            Entry::Occupied(mut occ) => {
                if !self.allow_duplicates
                    && occ.get().contains(value.as_ref())
                {
                    drop(map);
                    drop(value);
                    return Ok(false);
                }
                let add_bytes = value.len();
                self.try_reserve_entry()?;
                if let Err(err) = self.try_reserve_bytes(add_bytes) {
                    self.entries.fetch_sub(1, Ordering::AcqRel);
                    drop(map);
                    drop(value);
                    return Err(err);
                }
                occ.get_mut().push(Arc::from(value), self.allow_duplicates, self.shard_hash);
            }
            Entry::Vacant(vac) => {
                let add_bytes = vac
                    .key()
                    .len()
                    .checked_add(value.len())
                    .ok_or(Error::ByteLimit)?;
                self.try_reserve_entry()?;
                if let Err(err) = self.try_reserve_bytes(add_bytes) {
                    self.entries.fetch_sub(1, Ordering::AcqRel);
                    drop(map);
                    drop(value);
                    return Err(err);
                }
                vac.insert(BagBucket::with_first(Arc::from(value)));
            }
        }
        Ok(true)
    }

    /// Return all values stored under `key` (bounded by `max_bytes` total payload).
    pub fn lookup(&self, key: &[u8], max_bytes: usize) -> Result<Vec<Arc<[u8]>>, Error> {
        let map = self.shards[self.shard(key)].0
            .read()
            .unwrap_or_else(|e| e.into_inner());
        let Some(bucket) = map.get(key) else {
            return Ok(Vec::new());
        };
        let mut remaining = max_bytes;
        let mut out = Vec::with_capacity(bucket.items.len());
        for val in &bucket.items {
            remaining = remaining.checked_sub(val.len()).ok_or(Error::ByteLimit)?;
            out.push(Arc::clone(val));
        }
        Ok(out)
    }

    pub fn contains(&self, key: &[u8], value: &[u8]) -> bool {
        let map = self.shards[self.shard(key)].0
            .read()
            .unwrap_or_else(|e| e.into_inner());
        map.get(key)
            .is_some_and(|bucket| bucket.contains(value))
    }

    pub fn count(&self, key: &[u8]) -> usize {
        let map = self.shards[self.shard(key)].0
            .read()
            .unwrap_or_else(|e| e.into_inner());
        map.get(key).map_or(0, |b| b.items.len())
    }

    /// Delete `key` and all of its associated values. Returns number of removed values.
    pub fn delete_key(&self, key: &[u8]) -> usize {
        let removed = {
            let mut map = self.shards[self.shard(key)].0
                .write()
                .unwrap_or_else(|e| e.into_inner());
            map.remove_entry(key)
        };
        let Some((owned_key, values)) = removed else {
            return 0;
        };
        let count = values.items.len();
        let freed_bytes = owned_key.len() + values.items.iter().map(|v| v.len()).sum::<usize>();
        self.entries.fetch_sub(count, Ordering::AcqRel);
        self.used_bytes.fetch_sub(freed_bytes, Ordering::AcqRel);
        drop(owned_key);
        drop(values);
        count
    }

    /// Delete all occurrences of `(key, value)` (matching Erlang `ets:delete_object/2`).
    /// Returns number of removed occurrences.
    pub fn delete_object(&self, key: &[u8], value: &[u8]) -> usize {
        let mut removed_key: Option<Box<[u8]>> = None;
        let mut removed_vals: Vec<Arc<[u8]>> = Vec::new();
        {
            let mut map = self.shards[self.shard(key)].0
                .write()
                .unwrap_or_else(|e| e.into_inner());
            let mut empty = false;
            if let Some(bucket) = map.get_mut(key) {
                let _ = bucket.remove_matching(value, &mut removed_vals);
                empty = bucket.items.is_empty();
            }
            if empty {
                if let Some((owned_key, _)) = map.remove_entry(key) {
                    removed_key = Some(owned_key);
                }
            }
        }
        let count = removed_vals.len();
        if count > 0 {
            let freed_bytes = removed_key.as_ref().map_or(0, |k| k.len())
                + removed_vals.iter().map(|v| v.len()).sum::<usize>();
            self.entries.fetch_sub(count, Ordering::AcqRel);
            self.used_bytes.fetch_sub(freed_bytes, Ordering::AcqRel);
        }
        drop(removed_key);
        drop(removed_vals);
        count
    }

    pub fn clear(&self) -> usize {
        let mut total_removed = 0usize;
        for shard in &self.shards {
            let old = {
                let mut map = shard.0.write().unwrap_or_else(|e| e.into_inner());
                std::mem::replace(&mut *map, HashMap::with_hasher(self.shard_hash))
            };
            if old.is_empty() {
                continue;
            }
            let mut shard_entries = 0usize;
            let mut shard_bytes = 0usize;
            for (k, vals) in &old {
                shard_entries += vals.items.len();
                shard_bytes += k.len() + vals.items.iter().map(|v| v.len()).sum::<usize>();
            }
            self.entries.fetch_sub(shard_entries, Ordering::AcqRel);
            self.used_bytes.fetch_sub(shard_bytes, Ordering::AcqRel);
            total_removed += shard_entries;
            drop(old);
        }
        total_removed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn b(s: &[u8]) -> Box<[u8]> {
        s.into()
    }

    #[test]
    fn bag_deduplicates_and_tracks_quotas() {
        let t = BagTable::new_bag(4, 8, 128);
        assert!(t.insert(b(b"tag"), b(b"rust")).unwrap());
        assert!(!t.insert(b(b"tag"), b(b"rust")).unwrap()); // duplicate ignored
        assert!(t.insert(b(b"tag"), b(b"ucell")).unwrap());
        assert_eq!(t.len(), 2);
        assert_eq!(t.count(b"tag"), 2);
        assert!(t.contains(b"tag", b"rust"));
        assert_eq!(t.lookup(b"tag", 1024).unwrap().len(), 2);

        assert_eq!(t.delete_object(b"tag", b"rust"), 1);
        assert_eq!(t.len(), 1);
        assert!(!t.contains(b"tag", b"rust"));

        assert_eq!(t.delete_key(b"tag"), 1);
        assert_eq!(t.len(), 0);
        assert_eq!(t.used_bytes(), 0);
    }

    #[test]
    fn duplicate_bag_preserves_duplicates_and_clears() {
        let t = BagTable::new_duplicate_bag(4, 8, 128);
        assert!(t.insert(b(b"ev"), b(b"click")).unwrap());
        assert!(t.insert(b(b"ev"), b(b"click")).unwrap());
        assert!(t.insert(b(b"ev"), b(b"view")).unwrap());
        assert_eq!(t.len(), 3);
        assert_eq!(t.count(b"ev"), 3);

        // delete_object removes all identical occurrences, matching ETS.
        assert_eq!(t.delete_object(b"ev", b"click"), 2);
        assert_eq!(t.len(), 1);
        assert_eq!(t.clear(), 1);
        assert_eq!(t.len(), 0);
        assert_eq!(t.used_bytes(), 0);
    }

    #[test]
    fn bag_promotes_large_bucket_to_hashset_and_reports_reclamation_overhead() {
        let mut t = BagTable::new_bag(4, 1024, 65536);
        for i in 0..64u32 {
            let v = format!("val_{i:04}");
            assert!(t.insert(b(b"hot"), b(v.as_bytes())).unwrap());
            // Re-inserting immediately must deduplicate cleanly even after HashSet promotion (>16 items).
            assert!(!t.insert(b(b"hot"), b(v.as_bytes())).unwrap());
        }
        assert_eq!(t.count(b"hot"), 64);
        assert!(t.contains(b"hot", b"val_0000"));
        assert!(t.contains(b"hot", b"val_0063"));
        assert!(!t.contains(b"hot", b"val_9999"));

        // Empty binaries still carry non-zero reclamation overhead (P1-04).
        let mut empty_t = BagTable::new_duplicate_bag(4, 1024, 65536);
        for _ in 0..32 {
            assert!(empty_t.insert(b(b""), b(b"")).unwrap());
        }
        let (slots, bytes) = empty_t.reclamation_size();
        assert!(slots >= 32, "expected >=32 slots, got {slots}");
        assert!(bytes >= 32 * 32, "expected non-zero object overhead bytes, got {bytes}");

        // Large bag reclamation size also accounts for HashSet + Vec capacity.
        let (hot_slots, hot_bytes) = t.reclamation_size();
        assert!(hot_slots >= 64);
        assert!(hot_bytes > t.used_bytes());
    }
}
