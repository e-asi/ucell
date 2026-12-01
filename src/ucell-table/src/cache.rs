//! High-performance Redis-style sharded cache table (`CacheTable`) with
//! monotonic millisecond TTL expiration and O(1) sampled approximate LRU eviction.
//!
//! Kept strictly separate from the four lean Erlang ETS tables so ETS hot paths
//! remain unaffected.
//!
//! Performance design:
//! - 64-byte cache-line-aligned shards with per-table randomized `FastBuildHasher` (`wymix`).
//! - Read-lock-only `get()` fast path: LRU timestamp updates use `AtomicU64::store(..., Relaxed)`
//!   so concurrent readers scale linearly across cores without write-lock upgrades.
//! - O(1) sampled approximate LRU eviction (`SAMPLE_K = 5`, matching Redis `maxmemory-samples`):
//!   prefers expired entries first, then evicts the oldest `last_access_ms` candidate.

use crate::fast_hash::FastBuildHasher;
use crate::snapshots::Error;
use std::collections::HashMap;
use std::hash::{BuildHasher, Hasher};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, RwLock};
use std::time::Instant;

const SAMPLE_K: usize = 5;

#[repr(align(64))]
struct CachePadded<T>(T);

struct CacheEntry {
    value: Arc<[u8]>,
    /// Monotonic milliseconds since `CacheTable::epoch`. `0` means no expiration.
    expires_at_ms: u64,
    /// Last access timestamp in monotonic milliseconds (updated atomically under read lock).
    last_access_ms: AtomicU64,
}

impl CacheEntry {
    #[inline]
    fn is_expired(&self, now_ms: u64) -> bool {
        self.expires_at_ms != 0 && now_ms >= self.expires_at_ms
    }
}

struct CacheShard {
    entries: HashMap<Arc<[u8]>, CacheEntry, FastBuildHasher>,
    /// Linear-indexed key ring for O(1) random sampling during LRU eviction.
    keys: Vec<Arc<[u8]>>,
    rng_state: u64,
}

impl CacheShard {
    fn new(seed: u64) -> Self {
        Self {
            entries: HashMap::with_hasher(FastBuildHasher::new()),
            keys: Vec::new(),
            rng_state: seed | 1,
        }
    }

    #[inline]
    fn next_rand(&mut self) -> usize {
        let mut x = self.rng_state;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.rng_state = x;
        x as usize
    }

    fn remove_key_entry(&mut self, key: &[u8]) -> Option<usize> {
        let (k, entry) = self.entries.remove_entry(key)?;
        let freed = k.len().saturating_add(entry.value.len());
        // Lazily compact `keys` vector when dead ratio exceeds 50%
        if self.keys.len() > self.entries.len().saturating_mul(2).saturating_add(16) {
            self.keys.retain(|cand| self.entries.contains_key(cand));
        }
        Some(freed)
    }

    /// Sample up to `SAMPLE_K` live entries in O(1) and evict either an expired
    /// entry or the least-recently-used candidate. Returns `(evicted_bytes, was_expired)`.
    fn evict_one_sampled(&mut self, now_ms: u64) -> Option<(usize, bool)> {
        if self.entries.is_empty() {
            self.keys.clear();
            return None;
        }
        let mut best_key: Option<Arc<[u8]>> = None;
        let mut best_ts = u64::MAX;
        let mut best_expired = false;

        let mut probes = 0usize;
        let max_probes = SAMPLE_K.saturating_mul(3);
        while probes < max_probes && !self.keys.is_empty() {
            probes += 1;
            let idx = self.next_rand() % self.keys.len();
            let cand = Arc::clone(&self.keys[idx]);
            match self.entries.get(&cand) {
                None => {
                    self.keys.swap_remove(idx);
                }
                Some(entry) => {
                    if entry.is_expired(now_ms) {
                        best_key = Some(cand);
                        best_expired = true;
                        break;
                    }
                    let ts = entry.last_access_ms.load(Ordering::Relaxed);
                    if best_key.is_none() || ts < best_ts {
                        best_ts = ts;
                        best_key = Some(cand);
                    }
                }
            }
        }

        // Fallback if random probes only hit stale ring slots
        if best_key.is_none() {
            if let Some(first_k) = self.entries.keys().next().cloned() {
                best_expired = self
                    .entries
                    .get(&first_k)
                    .is_some_and(|e| e.is_expired(now_ms));
                best_key = Some(first_k);
            }
        }

        let victim = best_key?;
        let freed = self.remove_key_entry(&victim)?;
        Some((freed, best_expired))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CacheStats {
    pub hits: u64,
    pub misses: u64,
    pub evictions: u64,
    pub expirations: u64,
}

struct ShardSlot {
    lock: RwLock<CacheShard>,
    hits: AtomicU64,
    misses: AtomicU64,
}

pub struct CacheTable {
    shards: Box<[CachePadded<ShardSlot>]>,
    shard_mask: usize,
    hasher: FastBuildHasher,
    epoch: Instant,
    max_entries: usize,
    max_bytes: usize,
    used_bytes: CachePadded<AtomicUsize>,
    entry_count: CachePadded<AtomicUsize>,
    evictions: CachePadded<AtomicU64>,
    expirations: CachePadded<AtomicU64>,
}

impl CacheTable {
    pub fn new(shards: usize, max_entries: usize, max_bytes: usize) -> Self {
        let shard_count = shards.max(1).next_power_of_two();
        let hasher = FastBuildHasher::new();
        let shard_vec: Vec<_> = (0..shard_count)
            .map(|i| {
                let seed = 0x9e37_79b9_7f4a_7c15u64.wrapping_mul((i as u64) + 1);
                CachePadded(ShardSlot { lock: RwLock::new(CacheShard::new(seed)), hits: AtomicU64::new(0), misses: AtomicU64::new(0) })
            })
            .collect();
        Self {
            shards: shard_vec.into_boxed_slice(),
            shard_mask: shard_count - 1,
            hasher,
            epoch: Instant::now(),
            max_entries: max_entries.max(1),
            max_bytes: max_bytes.max(1),
            used_bytes: CachePadded(AtomicUsize::new(0)),
            entry_count: CachePadded(AtomicUsize::new(0)),
            evictions: CachePadded(AtomicU64::new(0)),
            expirations: CachePadded(AtomicU64::new(0)),
        }
    }

    #[inline]
    fn now_ms(&self) -> u64 {
        // Reserve 0 as "no expiration" sentinel; monotonic timestamps start at 1.
        (self.epoch.elapsed().as_millis() as u64).saturating_add(1)
    }

    #[inline]
    fn shard_index(&self, key: &[u8]) -> usize {
        let mut h = self.hasher.build_hasher();
        h.write(key);
        (h.finish() as usize) & self.shard_mask
    }

    pub fn len(&self) -> usize {
        self.entry_count.0.load(Ordering::Relaxed)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn limits(&self) -> (usize, usize) {
        (self.max_entries, self.max_bytes)
    }

    pub fn reclamation_size(&mut self) -> (usize, usize) {
        (self.len(), self.used_bytes())
    }

    pub fn used_bytes(&self) -> usize {
        self.used_bytes.0.load(Ordering::Relaxed)
    }

    pub fn stats(&self) -> CacheStats {
        let mut hits = 0u64;
        let mut misses = 0u64;
        for shard in self.shards.iter() {
            hits += shard.0.hits.load(Ordering::Relaxed);
            misses += shard.0.misses.load(Ordering::Relaxed);
        }
        CacheStats {
            hits,
            misses,
            evictions: self.evictions.0.load(Ordering::Relaxed),
            expirations: self.expirations.0.load(Ordering::Relaxed),
        }
    }

    /// Read-lock-only hot path. Updates LRU timestamp atomically without write lock.
    pub fn get(&self, key: &[u8]) -> Option<Arc<[u8]>> {
        let idx = self.shard_index(key);
        let now = self.now_ms();
        let expired = {
            let guard = self.shards[idx].0.lock.read().unwrap_or_else(|e| e.into_inner());
            match guard.entries.get(key) {
                None => {
                    self.shards[idx].0.misses.fetch_add(1, Ordering::Relaxed);
                    return None;
                }
                Some(entry) => {
                    if !entry.is_expired(now) {
                        if entry.last_access_ms.load(Ordering::Relaxed) != now {
                            entry.last_access_ms.store(now, Ordering::Relaxed);
                        }
                        self.shards[idx].0.hits.fetch_add(1, Ordering::Relaxed);
                        return Some(Arc::clone(&entry.value));
                    }
                    true
                }
            }
        };
        if expired {
            let mut guard = self.shards[idx].0.lock.write().unwrap_or_else(|e| e.into_inner());
            if guard.entries.get(key).is_some_and(|e| e.is_expired(now)) {
                if let Some(freed) = guard.remove_key_entry(key) {
                    self.used_bytes.0.fetch_sub(freed, Ordering::Relaxed);
                    self.entry_count.0.fetch_sub(1, Ordering::Relaxed);
                    self.expirations.0.fetch_add(1, Ordering::Relaxed);
                }
            }
        }
        self.shards[idx].0.misses.fetch_add(1, Ordering::Relaxed);
        None
    }

    /// Insert or update an entry with optional millisecond TTL (`0` = no expiration).
    /// Automatically performs O(1) sampled LRU eviction when `max_entries` or `max_bytes`
    /// would be exceeded.
    pub fn put_ex(&self, key: &[u8], value: &[u8], ttl_ms: u64) -> Result<bool, Error> {
        let entry_bytes = key.len().saturating_add(value.len());
        if entry_bytes > self.max_bytes {
            return Err(Error::ByteLimit);
        }
        let now = self.now_ms();
        let expires_at_ms = if ttl_ms == 0 {
            0
        } else {
            now.saturating_add(ttl_ms)
        };
        let idx = self.shard_index(key);

        // First try fast update/insert in target shard.
        {
            let mut guard = self.shards[idx].0.lock.write().unwrap_or_else(|e| e.into_inner());
            if let Some(existing) = guard.entries.get_mut(key) {
                let old_bytes = key.len().saturating_add(existing.value.len());
                if entry_bytes > old_bytes {
                    let extra = entry_bytes - old_bytes;
                    // Evict in this shard first if over byte budget
                    while self
                        .used_bytes
                        .0
                        .load(Ordering::Relaxed)
                        .saturating_add(extra)
                        > self.max_bytes
                    {
                        if let Some((freed, was_exp)) = guard.evict_one_sampled(now) {
                            self.used_bytes.0.fetch_sub(freed, Ordering::Relaxed);
                            self.entry_count.0.fetch_sub(1, Ordering::Relaxed);
                            if was_exp {
                                self.expirations.0.fetch_add(1, Ordering::Relaxed);
                            } else {
                                self.evictions.0.fetch_add(1, Ordering::Relaxed);
                            }
                            if !guard.entries.contains_key(key) {
                                // Victim happened to be our own key; fall through to fresh insert.
                                drop(guard);
                                return self.put_ex(key, value, ttl_ms);
                            }
                        } else {
                            break;
                        }
                    }
                    self.used_bytes.0.fetch_add(extra, Ordering::Relaxed);
                } else {
                    self.used_bytes
                        .0
                        .fetch_sub(old_bytes - entry_bytes, Ordering::Relaxed);
                }
                if let Some(existing) = guard.entries.get_mut(key) {
                    existing.value = Arc::from(value);
                    existing.expires_at_ms = expires_at_ms;
                    existing.last_access_ms.store(now, Ordering::Relaxed);
                    return Ok(true);
                }
            }

            // Fresh insert: evict locally in this shard while over budget
            while self.entry_count.0.load(Ordering::Relaxed) >= self.max_entries
                || self
                    .used_bytes
                    .0
                    .load(Ordering::Relaxed)
                    .saturating_add(entry_bytes)
                    > self.max_bytes
            {
                if let Some((freed, was_exp)) = guard.evict_one_sampled(now) {
                    self.used_bytes.0.fetch_sub(freed, Ordering::Relaxed);
                    self.entry_count.0.fetch_sub(1, Ordering::Relaxed);
                    if was_exp {
                        self.expirations.0.fetch_add(1, Ordering::Relaxed);
                    } else {
                        self.evictions.0.fetch_add(1, Ordering::Relaxed);
                    }
                } else {
                    break;
                }
            }

            if self.entry_count.0.load(Ordering::Relaxed) < self.max_entries
                && self
                    .used_bytes
                    .0
                    .load(Ordering::Relaxed)
                    .saturating_add(entry_bytes)
                    <= self.max_bytes
            {
                let key_arc: Arc<[u8]> = Arc::from(key);
                guard.keys.push(Arc::clone(&key_arc));
                guard.entries.insert(
                    key_arc,
                    CacheEntry {
                        value: Arc::from(value),
                        expires_at_ms,
                        last_access_ms: AtomicU64::new(now),
                    },
                );
                self.used_bytes.0.fetch_add(entry_bytes, Ordering::Relaxed);
                self.entry_count.0.fetch_add(1, Ordering::Relaxed);
                return Ok(true);
            }
        }

        // Cross-shard sampled eviction when target shard alone could not free enough space.
        self.evict_across_shards(idx, entry_bytes, now);

        let mut guard = self.shards[idx].0.lock.write().unwrap_or_else(|e| e.into_inner());
        if self.entry_count.0.load(Ordering::Relaxed) >= self.max_entries {
            return Err(Error::Full);
        }
        if self
            .used_bytes
            .0
            .load(Ordering::Relaxed)
            .saturating_add(entry_bytes)
            > self.max_bytes
        {
            return Err(Error::ByteLimit);
        }
        let key_arc: Arc<[u8]> = Arc::from(key);
        guard.keys.push(Arc::clone(&key_arc));
        guard.entries.insert(
            key_arc,
            CacheEntry {
                value: Arc::from(value),
                expires_at_ms,
                last_access_ms: AtomicU64::new(now),
            },
        );
        self.used_bytes.0.fetch_add(entry_bytes, Ordering::Relaxed);
        self.entry_count.0.fetch_add(1, Ordering::Relaxed);
        Ok(true)
    }

    fn evict_across_shards(&self, start_shard: usize, needed_bytes: usize, now: u64) {
        let total = self.shards.len();
        for offset in 1..total {
            if self.entry_count.0.load(Ordering::Relaxed) < self.max_entries
                && self
                    .used_bytes
                    .0
                    .load(Ordering::Relaxed)
                    .saturating_add(needed_bytes)
                    <= self.max_bytes
            {
                break;
            }
            let s = (start_shard + offset) & self.shard_mask;
            let mut guard = self.shards[s].0.lock.write().unwrap_or_else(|e| e.into_inner());
            while self.entry_count.0.load(Ordering::Relaxed) >= self.max_entries
                || self
                    .used_bytes
                    .0
                    .load(Ordering::Relaxed)
                    .saturating_add(needed_bytes)
                    > self.max_bytes
            {
                let Some((freed, was_exp)) = guard.evict_one_sampled(now) else {
                    break;
                };
                self.used_bytes.0.fetch_sub(freed, Ordering::Relaxed);
                self.entry_count.0.fetch_sub(1, Ordering::Relaxed);
                if was_exp {
                    self.expirations.0.fetch_add(1, Ordering::Relaxed);
                } else {
                    self.evictions.0.fetch_add(1, Ordering::Relaxed);
                }
            }
        }
    }

    pub fn put(&self, key: &[u8], value: &[u8]) -> Result<bool, Error> {
        self.put_ex(key, value, 0)
    }

    /// Remaining TTL in milliseconds (`Some(0)` if persistent, `None` if missing or expired).
    pub fn ttl(&self, key: &[u8]) -> Option<u64> {
        let idx = self.shard_index(key);
        let now = self.now_ms();
        let guard = self.shards[idx].0.lock.read().unwrap_or_else(|e| e.into_inner());
        let entry = guard.entries.get(key)?;
        if entry.is_expired(now) {
            return None;
        }
        if entry.expires_at_ms == 0 {
            Some(0)
        } else {
            Some(entry.expires_at_ms.saturating_sub(now).max(1))
        }
    }

    /// Remove expiration from a live key. Returns `true` if the key existed and was live.
    pub fn persist(&self, key: &[u8]) -> bool {
        let idx = self.shard_index(key);
        let now = self.now_ms();
        let mut guard = self.shards[idx].0.lock.write().unwrap_or_else(|e| e.into_inner());
        let Some(entry) = guard.entries.get_mut(key) else {
            return false;
        };
        if entry.is_expired(now) {
            if let Some(freed) = guard.remove_key_entry(key) {
                self.used_bytes.0.fetch_sub(freed, Ordering::Relaxed);
                self.entry_count.0.fetch_sub(1, Ordering::Relaxed);
                self.expirations.0.fetch_add(1, Ordering::Relaxed);
            }
            return false;
        }
        entry.expires_at_ms = 0;
        true
    }

    /// Refresh LRU timestamp for a live key without reading its payload.
    pub fn touch(&self, key: &[u8]) -> bool {
        let idx = self.shard_index(key);
        let now = self.now_ms();
        let guard = self.shards[idx].0.lock.read().unwrap_or_else(|e| e.into_inner());
        let Some(entry) = guard.entries.get(key) else {
            return false;
        };
        if entry.is_expired(now) {
            return false;
        }
        if entry.last_access_ms.load(Ordering::Relaxed) != now {
            entry.last_access_ms.store(now, Ordering::Relaxed);
        }
        true
    }

    pub fn remove(&self, key: &[u8]) -> bool {
        let idx = self.shard_index(key);
        let mut guard = self.shards[idx].0.lock.write().unwrap_or_else(|e| e.into_inner());
        let Some(freed) = guard.remove_key_entry(key) else {
            return false;
        };
        self.used_bytes.0.fetch_sub(freed, Ordering::Relaxed);
        self.entry_count.0.fetch_sub(1, Ordering::Relaxed);
        true
    }

    /// Actively sweep up to `budget` expired entries across shards.
    pub fn evict_expired(&self, budget: usize) -> usize {
        if budget == 0 {
            return 0;
        }
        let now = self.now_ms();
        let mut removed = 0usize;
        for shard in self.shards.iter() {
            if removed >= budget {
                break;
            }
            let mut guard = shard.0.lock.write().unwrap_or_else(|e| e.into_inner());
            let expired_keys: Vec<Arc<[u8]>> = guard
                .entries
                .iter()
                .filter(|(_, e)| e.is_expired(now))
                .take(budget - removed)
                .map(|(k, _)| Arc::clone(k))
                .collect();
            for k in expired_keys {
                if let Some(freed) = guard.remove_key_entry(&k) {
                    self.used_bytes.0.fetch_sub(freed, Ordering::Relaxed);
                    self.entry_count.0.fetch_sub(1, Ordering::Relaxed);
                    self.expirations.0.fetch_add(1, Ordering::Relaxed);
                    removed += 1;
                }
            }
        }
        removed
    }

    pub fn clear(&self) -> usize {
        let mut total = 0usize;
        for shard in self.shards.iter() {
            let mut guard = shard.0.lock.write().unwrap_or_else(|e| e.into_inner());
            total += guard.entries.len();
            guard.entries.clear();
            guard.keys.clear();
        }
        self.used_bytes.0.store(0, Ordering::Relaxed);
        self.entry_count.0.store(0, Ordering::Relaxed);
        total
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread;
    use std::time::Duration;

    #[test]
    fn cache_ttl_expiration_and_persist() {
        let c = CacheTable::new(4, 16, 4096);
        assert!(c.put_ex(b"short", b"v1", 25).unwrap());
        assert!(c.put_ex(b"keep", b"v2", 50).unwrap());
        assert_eq!(c.get(b"short").as_deref(), Some(&b"v1"[..]));
        assert!(c.ttl(b"short").is_some_and(|ms| ms > 0));
        assert!(c.persist(b"keep"));
        assert_eq!(c.ttl(b"keep"), Some(0));

        thread::sleep(Duration::from_millis(40));
        assert_eq!(c.get(b"short"), None);
        assert_eq!(c.get(b"keep").as_deref(), Some(&b"v2"[..]));
        assert!(c.stats().expirations >= 1);
    }

    #[test]
    fn cache_sampled_lru_eviction_respects_bounds() {
        let c = CacheTable::new(4, 4, 4096);
        for i in 0..4u8 {
            c.put(&[b'k', i], b"val").unwrap();
        }
        assert_eq!(c.len(), 4);
        // Sleep 5ms and touch k3 so it is fresher
        thread::sleep(Duration::from_millis(5));
        assert!(c.touch(b"k\x03"));
        // Insert 6 more entries; total entries must never exceed max_entries (4)
        for i in 4..10u8 {
            c.put(&[b'k', i], b"val").unwrap();
            assert!(c.len() <= 4);
        }
        assert!(c.stats().evictions >= 6);
        assert_eq!(c.clear(), c.len().max(4));
        assert_eq!(c.used_bytes(), 0);
    }
}
