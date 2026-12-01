//! High-performance Redis-style sharded cache table (`CacheTable`) with
//! monotonic millisecond TTL expiration and O(1) sampled approximate LRU eviction.
//!
//! Kept strictly separate from the four lean Erlang ETS tables so ETS hot paths
//! remain unaffected.
//!
//! Concurrency & safety invariants (P0-03 / P0-04 / P0-05 / P1-14 / P1-15 / P2-05 / P2-06):
//! - Strict atomic CAS capacity reservation (`try_reserve_entry` / `try_reserve_bytes`)
//!   guarantees concurrent writers across shards never exceed `max_entries` or `max_bytes`.
//! - Exact `ring_idx` + O(1) swap-remove eliminates stale sampling indices and duplicate ring slots.
//! - `clear()` drains each shard independently, subtracts only that shard's removed entries/bytes,
//!   and drops drained entries outside the shard lock (no global `store(0)` race or underflow).
//! - Cross-shard eviction re-checks the target key after re-acquiring the shard lock.
//! - `get()` uses read-lock-only `fetch_max` on `last_access_ms` (monotonic, zero regression).
//! - `evict_expired()` enforces a bounded scan budget per call via rotating shard cursor.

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
    /// Monotonic last-access timestamp (updated via `fetch_max` under read lock).
    last_access_ms: AtomicU64,
    /// Exact index in `CacheShard::keys` for O(1) swap-remove with zero stale slots.
    ring_idx: usize,
}

impl CacheEntry {
    #[inline]
    fn is_expired(&self, now_ms: u64) -> bool {
        self.expires_at_ms != 0 && now_ms >= self.expires_at_ms
    }
}

struct CacheShard {
    entries: HashMap<Arc<[u8]>, CacheEntry, FastBuildHasher>,
    /// Exact 1-to-1 dense key ring synchronized with `CacheEntry::ring_idx`.
    keys: Vec<Arc<[u8]>>,
    /// Persistent per-shard scan cursor over `keys` so active expiration never starves tail entries (AUD-08).
    expire_cursor: usize,
    rng_state: u64,
}

impl CacheShard {
    fn new(seed: u64) -> Self {
        Self {
            entries: HashMap::with_hasher(FastBuildHasher::new()),
            keys: Vec::new(),
            expire_cursor: 0,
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

    fn insert_fresh(&mut self, key_arc: Arc<[u8]>, value: Arc<[u8]>, expires_at_ms: u64, now: u64) {
        let ring_idx = self.keys.len();
        self.keys.push(Arc::clone(&key_arc));
        self.entries.insert(
            key_arc,
            CacheEntry {
                value,
                expires_at_ms,
                last_access_ms: AtomicU64::new(now),
                ring_idx,
            },
        );
    }

    /// O(1) exact removal keeping `keys` and `ring_idx` strictly 1-to-1.
    /// Returns `(freed_bytes, removed_value_for_off_lock_drop)`.
    fn remove_key_entry(&mut self, key: &[u8]) -> Option<(usize, Arc<[u8]>)> {
        let (k, entry) = self.entries.remove_entry(key)?;
        let freed = k.len().saturating_add(entry.value.len());
        let idx = entry.ring_idx;
        let last = self.keys.len() - 1;
        self.keys.swap_remove(idx);
        if idx < last {
            let moved_key = &self.keys[idx];
            if let Some(moved_entry) = self.entries.get_mut(moved_key) {
                moved_entry.ring_idx = idx;
            }
        }
        Some((freed, entry.value))
    }

    /// Sample up to `SAMPLE_K` live entries in O(1) with zero stale slots and evict
    /// either an expired entry or the least-recently-used candidate.
    /// Returns `(evicted_bytes, was_expired, evicted_value_for_off_lock_drop)`.
    fn evict_one_sampled(&mut self, now_ms: u64) -> Option<(usize, bool, Arc<[u8]>)> {
        let len = self.keys.len();
        if len == 0 {
            return None;
        }
        let mut best_key: Option<Arc<[u8]>> = None;
        let mut best_ts = u64::MAX;
        let mut best_expired = false;

        let samples = SAMPLE_K.min(len);
        let start = self.next_rand() % len;
        let step = if len > 1 {
            (self.next_rand() % (len - 1)) + 1
        } else {
            1
        };
        for i in 0..samples {
            let idx = (start + i.wrapping_mul(step)) % len;
            let cand = &self.keys[idx];
            if let Some(entry) = self.entries.get(cand) {
                if entry.is_expired(now_ms) {
                    best_key = Some(Arc::clone(cand));
                    best_expired = true;
                    break;
                }
                let ts = entry.last_access_ms.load(Ordering::Relaxed);
                if best_key.is_none() || ts < best_ts {
                    best_ts = ts;
                    best_key = Some(Arc::clone(cand));
                }
            }
        }

        let victim = best_key?;
        let (freed, val) = self.remove_key_entry(&victim)?;
        Some((freed, best_expired, val))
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
    sweep_cursor: CachePadded<AtomicUsize>,
}

impl CacheTable {
    pub fn new(shards: usize, max_entries: usize, max_bytes: usize) -> Self {
        let shard_count = shards.max(1).next_power_of_two();
        let hasher = FastBuildHasher::new();
        let shard_vec: Vec<_> = (0..shard_count)
            .map(|i| {
                let seed = 0x9e37_79b9_7f4a_7c15u64.wrapping_mul((i as u64) + 1);
                CachePadded(ShardSlot {
                    lock: RwLock::new(CacheShard::new(seed)),
                    hits: AtomicU64::new(0),
                    misses: AtomicU64::new(0),
                })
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
            sweep_cursor: CachePadded(AtomicUsize::new(0)),
        }
    }

    #[inline]
    fn now_ms(&self) -> u64 {
        (self.epoch.elapsed().as_millis() as u64).saturating_add(1)
    }

    #[inline]
    fn shard_index(&self, key: &[u8]) -> usize {
        let mut h = self.hasher.build_hasher();
        h.write(key);
        (h.finish() as usize) & self.shard_mask
    }

    /// Atomic CAS reservation for `extra_bytes` without exceeding `max_bytes`.
    #[inline]
    fn try_reserve_bytes(&self, extra_bytes: usize) -> bool {
        if extra_bytes == 0 {
            return true;
        }
        let mut cur = self.used_bytes.0.load(Ordering::Acquire);
        loop {
            let Some(next) = cur.checked_add(extra_bytes) else {
                return false;
            };
            if next > self.max_bytes {
                return false;
            }
            match self.used_bytes.0.compare_exchange_weak(
                cur,
                next,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => return true,
                Err(actual) => cur = actual,
            }
        }
    }

    /// Atomic CAS reservation for 1 entry + `entry_bytes` without exceeding limits.
    #[inline]
    fn try_reserve_entry(&self, entry_bytes: usize) -> bool {
        let mut cur_cnt = self.entry_count.0.load(Ordering::Acquire);
        loop {
            if cur_cnt >= self.max_entries {
                return false;
            }
            match self.entry_count.0.compare_exchange_weak(
                cur_cnt,
                cur_cnt + 1,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => break,
                Err(actual) => cur_cnt = actual,
            }
        }
        if self.try_reserve_bytes(entry_bytes) {
            true
        } else {
            self.entry_count.0.fetch_sub(1, Ordering::Release);
            false
        }
    }

    pub fn len(&self) -> usize {
        self.entry_count.0.load(Ordering::Acquire)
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
        self.used_bytes.0.load(Ordering::Acquire)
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

    /// Read-lock-only hot path. Uses monotonic `fetch_max` so concurrent readers
    /// never regress `last_access_ms` or require write-lock upgrades.
    pub fn get(&self, key: &[u8]) -> Option<Arc<[u8]>> {
        let idx = self.shard_index(key);
        let now = self.now_ms();
        let expired = {
            let guard = self.shards[idx]
                .0
                .lock
                .read()
                .unwrap_or_else(|e| e.into_inner());
            match guard.entries.get(key) {
                None => {
                    self.shards[idx].0.misses.fetch_add(1, Ordering::Relaxed);
                    return None;
                }
                Some(entry) => {
                    if !entry.is_expired(now) {
                        if entry.last_access_ms.load(Ordering::Relaxed) < now {
                            entry.last_access_ms.fetch_max(now, Ordering::Relaxed);
                        }
                        self.shards[idx].0.hits.fetch_add(1, Ordering::Relaxed);
                        return Some(Arc::clone(&entry.value));
                    }
                    true
                }
            }
        };
        if expired {
            let dropped = {
                let mut guard = self.shards[idx]
                    .0
                    .lock
                    .write()
                    .unwrap_or_else(|e| e.into_inner());
                if guard.entries.get(key).is_some_and(|e| e.is_expired(now)) {
                    if let Some((freed, val)) = guard.remove_key_entry(key) {
                        self.used_bytes.0.fetch_sub(freed, Ordering::Release);
                        self.entry_count.0.fetch_sub(1, Ordering::Release);
                        self.expirations.0.fetch_add(1, Ordering::Relaxed);
                        Some(val)
                    } else {
                        None
                    }
                } else {
                    None
                }
            };
            drop(dropped);
        }
        self.shards[idx].0.misses.fetch_add(1, Ordering::Relaxed);
        None
    }

    /// Insert or update an entry with optional millisecond TTL (`0` = no expiration).
    /// Strictly enforces `max_entries` and `max_bytes` via atomic CAS reservation
    /// and O(1) sampled LRU eviction across shards, dropping evicted values off-lock.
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
        const MAX_PUT_EVICTIONS_PER_CALL: usize = 256;
        let idx = self.shard_index(key);
        let new_val: Arc<[u8]> = Arc::from(value);
        let mut evicted_this_call = 0usize;

        for _attempt in 0..4 {
            let mut evicted_off_lock: Vec<Arc<[u8]>> = Vec::new();
            let mut need_cross_shard = false;

            {
                let mut guard = self.shards[idx]
                    .0
                    .lock
                    .write()
                    .unwrap_or_else(|e| e.into_inner());

                // Path A: key already exists in this shard (also handles P0-05 re-check after cross-shard eviction!)
                if let Some(existing) = guard.entries.get_mut(key) {
                    let old_bytes = key.len().saturating_add(existing.value.len());
                    if entry_bytes <= old_bytes {
                        let old_val = std::mem::replace(&mut existing.value, Arc::clone(&new_val));
                        existing.expires_at_ms = expires_at_ms;
                        existing.last_access_ms.fetch_max(now, Ordering::Relaxed);
                        self.used_bytes
                            .0
                            .fetch_sub(old_bytes - entry_bytes, Ordering::Release);
                        drop(guard);
                        drop(old_val);
                        return Ok(true);
                    }
                    let extra = entry_bytes - old_bytes;
                    // Try CAS reserving `extra`, evicting locally in this shard if needed.
                    while !self.try_reserve_bytes(extra) {
                        if evicted_this_call >= MAX_PUT_EVICTIONS_PER_CALL {
                            drop(guard);
                            drop(evicted_off_lock);
                            return Err(Error::ByteLimit);
                        }
                        if let Some((freed, was_exp, val)) = guard.evict_one_sampled(now) {
                            self.used_bytes.0.fetch_sub(freed, Ordering::Release);
                            self.entry_count.0.fetch_sub(1, Ordering::Release);
                            if was_exp {
                                self.expirations.0.fetch_add(1, Ordering::Relaxed);
                            } else {
                                self.evictions.0.fetch_add(1, Ordering::Relaxed);
                            }
                            evicted_off_lock.push(val);
                            evicted_this_call += 1;
                            if !guard.entries.contains_key(key) {
                                // Our own key was evicted; retry as fresh insert on next loop iteration.
                                break;
                            }
                        } else {
                            need_cross_shard = true;
                            break;
                        }
                    }
                    if !need_cross_shard {
                        if let Some(existing) = guard.entries.get_mut(key) {
                            let old_val =
                                std::mem::replace(&mut existing.value, Arc::clone(&new_val));
                            existing.expires_at_ms = expires_at_ms;
                            existing.last_access_ms.fetch_max(now, Ordering::Relaxed);
                            drop(guard);
                            drop(old_val);
                            drop(evicted_off_lock);
                            return Ok(true);
                        }
                        // Key was evicted above; continue to retry cleanly.
                        drop(guard);
                        drop(evicted_off_lock);
                        continue;
                    }
                } else {
                    // Path B: fresh insert — reserve slot+bytes via atomic CAS, evicting locally if needed.
                    while !self.try_reserve_entry(entry_bytes) {
                        if evicted_this_call >= MAX_PUT_EVICTIONS_PER_CALL {
                            drop(guard);
                            drop(evicted_off_lock);
                            return Err(Error::ByteLimit);
                        }
                        if let Some((freed, was_exp, val)) = guard.evict_one_sampled(now) {
                            self.used_bytes.0.fetch_sub(freed, Ordering::Release);
                            self.entry_count.0.fetch_sub(1, Ordering::Release);
                            if was_exp {
                                self.expirations.0.fetch_add(1, Ordering::Relaxed);
                            } else {
                                self.evictions.0.fetch_add(1, Ordering::Relaxed);
                            }
                            evicted_off_lock.push(val);
                            evicted_this_call += 1;
                        } else {
                            need_cross_shard = true;
                            break;
                        }
                    }
                    if !need_cross_shard {
                        guard.insert_fresh(Arc::from(key), Arc::clone(&new_val), expires_at_ms, now);
                        drop(guard);
                        drop(evicted_off_lock);
                        return Ok(true);
                    }
                }
            }
            drop(evicted_off_lock);

            // Cross-shard sampled eviction when target shard alone could not free enough capacity.
            self.evict_across_shards(idx, entry_bytes, now);
        }

        if self.len() >= self.max_entries {
            Err(Error::Full)
        } else {
            Err(Error::ByteLimit)
        }
    }

    fn evict_across_shards(&self, start_shard: usize, needed_bytes: usize, now: u64) {
        let total = self.shards.len();
        for offset in 1..total {
            if self.entry_count.0.load(Ordering::Acquire) < self.max_entries
                && self
                    .used_bytes
                    .0
                    .load(Ordering::Acquire)
                    .saturating_add(needed_bytes)
                    <= self.max_bytes
            {
                break;
            }
            let s = (start_shard + offset) & self.shard_mask;
            let mut evicted_off_lock = Vec::new();
            {
                let mut guard = self.shards[s]
                    .0
                    .lock
                    .write()
                    .unwrap_or_else(|e| e.into_inner());
                while self.entry_count.0.load(Ordering::Acquire) >= self.max_entries
                    || self
                        .used_bytes
                        .0
                        .load(Ordering::Acquire)
                        .saturating_add(needed_bytes)
                        > self.max_bytes
                {
                    let Some((freed, was_exp, val)) = guard.evict_one_sampled(now) else {
                        break;
                    };
                    self.used_bytes.0.fetch_sub(freed, Ordering::Release);
                    self.entry_count.0.fetch_sub(1, Ordering::Release);
                    if was_exp {
                        self.expirations.0.fetch_add(1, Ordering::Relaxed);
                    } else {
                        self.evictions.0.fetch_add(1, Ordering::Relaxed);
                    }
                    evicted_off_lock.push(val);
                }
            }
            drop(evicted_off_lock);
        }
    }

    pub fn put(&self, key: &[u8], value: &[u8]) -> Result<bool, Error> {
        self.put_ex(key, value, 0)
    }

    /// Remaining TTL in milliseconds (`Some(0)` if persistent, `None` if missing or expired).
    pub fn ttl(&self, key: &[u8]) -> Option<u64> {
        let idx = self.shard_index(key);
        let now = self.now_ms();
        let guard = self.shards[idx]
            .0
            .lock
            .read()
            .unwrap_or_else(|e| e.into_inner());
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
        let dropped = {
            let mut guard = self.shards[idx]
                .0
                .lock
                .write()
                .unwrap_or_else(|e| e.into_inner());
            let Some(entry) = guard.entries.get_mut(key) else {
                return false;
            };
            if entry.is_expired(now) {
                if let Some((freed, val)) = guard.remove_key_entry(key) {
                    self.used_bytes.0.fetch_sub(freed, Ordering::Release);
                    self.entry_count.0.fetch_sub(1, Ordering::Release);
                    self.expirations.0.fetch_add(1, Ordering::Relaxed);
                    Some(val)
                } else {
                    None
                }
            } else {
                entry.expires_at_ms = 0;
                return true;
            }
        };
        drop(dropped);
        false
    }

    /// Refresh LRU timestamp for a live key without reading its payload.
    pub fn touch(&self, key: &[u8]) -> bool {
        let idx = self.shard_index(key);
        let now = self.now_ms();
        let guard = self.shards[idx]
            .0
            .lock
            .read()
            .unwrap_or_else(|e| e.into_inner());
        let Some(entry) = guard.entries.get(key) else {
            return false;
        };
        if entry.is_expired(now) {
            return false;
        }
        if entry.last_access_ms.load(Ordering::Relaxed) < now {
            entry.last_access_ms.fetch_max(now, Ordering::Relaxed);
        }
        true
    }

    pub fn remove(&self, key: &[u8]) -> bool {
        let idx = self.shard_index(key);
        let dropped = {
            let mut guard = self.shards[idx]
                .0
                .lock
                .write()
                .unwrap_or_else(|e| e.into_inner());
            let Some((freed, val)) = guard.remove_key_entry(key) else {
                return false;
            };
            self.used_bytes.0.fetch_sub(freed, Ordering::Release);
            self.entry_count.0.fetch_sub(1, Ordering::Release);
            val
        };
        drop(dropped);
        true
    }

    /// Actively sweep expired entries with BOTH an eviction budget AND a strict
    /// scan budget (`max_scans`) using a rotating shard cursor (P1-14).
    pub fn evict_expired(&self, budget: usize) -> usize {
        if budget == 0 {
            return 0;
        }
        let now = self.now_ms();
        let max_scans = budget.saturating_mul(4).clamp(64, 4096);
        let mut scanned = 0usize;
        let mut removed = 0usize;
        let total_shards = self.shards.len();
        let start_shard = self.sweep_cursor.0.fetch_add(1, Ordering::Relaxed) & self.shard_mask;

        for offset in 0..total_shards {
            if removed >= budget || scanned >= max_scans {
                break;
            }
            let s = (start_shard + offset) & self.shard_mask;
            let mut dropped_off_lock = Vec::new();
            {
                let mut guard = self.shards[s]
                    .0
                    .lock
                    .write()
                    .unwrap_or_else(|e| e.into_inner());
                let initial_len = guard.keys.len();
                if initial_len == 0 {
                    guard.expire_cursor = 0;
                } else {
                    let mut cursor = guard.expire_cursor % initial_len;
                    let mut shard_steps = 0usize;
                    while scanned < max_scans
                        && removed < budget
                        && shard_steps < initial_len
                        && !guard.keys.is_empty()
                    {
                        if cursor >= guard.keys.len() {
                            cursor = 0;
                        }
                        scanned += 1;
                        shard_steps += 1;
                        let is_exp = guard
                            .entries
                            .get(&guard.keys[cursor])
                            .is_some_and(|e| e.is_expired(now));
                        if is_exp {
                            let k = Arc::clone(&guard.keys[cursor]);
                            if let Some((freed, val)) = guard.remove_key_entry(&k) {
                                self.used_bytes.0.fetch_sub(freed, Ordering::Release);
                                self.entry_count.0.fetch_sub(1, Ordering::Release);
                                self.expirations.0.fetch_add(1, Ordering::Relaxed);
                                dropped_off_lock.push(val);
                                removed += 1;
                            }
                            // Do NOT advance cursor: swap_remove moved the tail element into `cursor`.
                        } else {
                            cursor += 1;
                        }
                    }
                    guard.expire_cursor = if guard.keys.is_empty() {
                        0
                    } else {
                        cursor % guard.keys.len()
                    };
                }
            }
            drop(dropped_off_lock);
        }
        removed
    }

    /// Per-shard clear that subtracts ONLY what each shard actually removed and
    /// drops drained memory outside the shard lock (P0-04 & P1-15).
    pub fn clear(&self) -> usize {
        let (total, detached) = self.clear_detached();
        drop(detached);
        total
    }

    /// Detach all shard maps + key rings so large clears can be dropped off Actor worker threads (`AUD-05`).
    pub fn clear_detached(&self) -> (usize, Vec<Box<dyn std::any::Any + Send>>) {
        let mut total = 0usize;
        let mut detached: Vec<Box<dyn std::any::Any + Send>> = Vec::new();
        for shard in self.shards.iter() {
            let (drained_entries, drained_keys) = {
                let mut guard = shard.0.lock.write().unwrap_or_else(|e| e.into_inner());
                if guard.entries.is_empty() {
                    continue;
                }
                let drained_entries = std::mem::replace(
                    &mut guard.entries,
                    HashMap::with_hasher(FastBuildHasher::new()),
                );
                let drained_keys = std::mem::take(&mut guard.keys);
                guard.expire_cursor = 0;
                (drained_entries, drained_keys)
            };
            let removed = drained_entries.len();
            let freed_bytes: usize = drained_entries
                .iter()
                .map(|(k, e)| k.len().saturating_add(e.value.len()))
                .sum();
            self.used_bytes.0.fetch_sub(freed_bytes, Ordering::Release);
            self.entry_count.0.fetch_sub(removed, Ordering::Release);
            total += removed;
            detached.push(Box::new((drained_entries, drained_keys)));
        }
        (total, detached)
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
        thread::sleep(Duration::from_millis(5));
        assert!(c.touch(b"k\x03"));
        for i in 4..10u8 {
            c.put(&[b'k', i], b"val").unwrap();
            assert!(c.len() <= 4);
        }
        assert!(c.stats().evictions >= 6);
        let cleared = c.clear();
        assert_eq!(cleared, 4);
        assert_eq!(c.len(), 0);
        assert_eq!(c.used_bytes(), 0);
    }

    #[test]
    fn concurrent_writers_eviction_and_clear_never_exceed_bounds_or_underflow() {
        let max_entries = 64usize;
        let max_bytes = 2048usize;
        let c = Arc::new(CacheTable::new(8, max_entries, max_bytes));
        let mut threads = Vec::new();
        for tid in 0..4usize {
            let tbl = Arc::clone(&c);
            threads.push(thread::spawn(move || {
                for i in 0..1000usize {
                    let key = format!("k:{}:{}", tid, i % 128);
                    let val = format!("v:{tid}:{i:04}");
                    let _ = tbl.put_ex(key.as_bytes(), val.as_bytes(), 500);
                    assert!(tbl.len() <= max_entries, "len exceeded: {}", tbl.len());
                    assert!(
                        tbl.used_bytes() <= max_bytes,
                        "used_bytes exceeded: {}",
                        tbl.used_bytes()
                    );
                    if i % 250 == 0 {
                        let _ = tbl.clear();
                    }
                    let _ = tbl.get(key.as_bytes());
                }
            }));
        }
        for t in threads {
            t.join().unwrap();
        }
        assert!(c.len() <= max_entries);
        assert!(c.used_bytes() <= max_bytes);
        let _ = c.clear();
        assert_eq!(c.len(), 0);
        assert_eq!(c.used_bytes(), 0);
    }

    #[test]
    fn aud08_expire_cursor_sweeps_tail_entries_without_starvation() {
        let c = CacheTable::new(4, 4096, 1024 * 1024);
        // Fill with 1000 permanent entries first, then 40 short-TTL entries at the tail.
        for i in 0..1000u32 {
            let k = format!("perm:{i:04}");
            c.put_ex(k.as_bytes(), b"keep", 0).unwrap();
        }
        for i in 0..40u32 {
            let k = format!("ttl:{i:04}");
            c.put_ex(k.as_bytes(), b"temp", 15).unwrap();
        }
        std::thread::sleep(std::time::Duration::from_millis(35));
        let mut total_swept = 0usize;
        for _ in 0..64 {
            total_swept += c.evict_expired(16);
            if total_swept >= 40 {
                break;
            }
        }
        assert_eq!(total_swept, 40, "expire_cursor must reach all tail expired entries");
        assert_eq!(c.len(), 1000);
    }
}
