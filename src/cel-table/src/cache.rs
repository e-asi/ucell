//! High-performance Redis-style sharded cache table (`CacheTable`) with
//! monotonic millisecond TTL expiration and O(1) sampled approximate LRU eviction.
//!
//! Kept strictly separate from the four lean Erlang ETS tables so ETS hot paths
//! remain unaffected.
//!
//! Concurrency & safety invariants (P0-03 / P0-04 / P0-05 / P1-14 / P1-15 / P2-05 / P2-06):
//! - Strict atomic CAS capacity reservation (`try_reserve_entry` / `try_reserve_bytes`)
//!   guarantees concurrent writers across shards never exceed `max_entries` or `max_bytes`.
//! - A dense indexed map provides constant-time sampling and swap removal with a single owned key.
//! - `clear()` drains each shard independently, subtracts only that shard's removed entries/bytes,
//!   and drops drained entries outside the shard lock (no global `store(0)` race or underflow).
//! - Cross-shard eviction re-checks the target key after re-acquiring the shard lock.
//! - `get()` uses read-lock-only `fetch_max` on `last_access_ms` (monotonic, zero regression).
//! - `evict_expired()` enforces a bounded scan budget per call via rotating shard cursor.

use crate::fast_hash::FastBuildHasher;
use crate::small_bytes::SmallBytes;
use crate::snapshots::Error;
use indexmap::IndexMap;
use std::hash::{BuildHasher, Hasher};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, RwLock};
use std::time::Instant;

const SAMPLE_K: usize = 5;

#[repr(align(64))]
struct CachePadded<T>(T);

struct CacheEntry {
    value: SmallBytes,
    /// Monotonic milliseconds since `CacheTable::epoch`. `0` means no expiration.
    expires_at_ms: u64,
    /// Monotonic last-access timestamp (updated via `fetch_max` under read lock).
    last_access_ms: AtomicU64,
}

impl CacheEntry {
    #[inline]
    fn is_expired(&self, now_ms: u64) -> bool {
        self.expires_at_ms != 0 && now_ms >= self.expires_at_ms
    }
}

struct CacheShard {
    entries: IndexMap<SmallBytes, CacheEntry, FastBuildHasher>,
    payload_bytes: usize,
    expire_cursor: usize,
    rng_state: u64,
}

impl CacheShard {
    fn new(seed: u64) -> Self {
        Self {
            entries: IndexMap::with_hasher(FastBuildHasher::new()),
            payload_bytes: 0,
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

    fn insert_fresh(&mut self, key: &[u8], value: SmallBytes, expires_at_ms: u64, now: u64) {
        self.payload_bytes += key.len() + value.len();
        self.entries.insert(
            SmallBytes::from_slice(key),
            CacheEntry {
                value,
                expires_at_ms,
                last_access_ms: AtomicU64::new(now),
            },
        );
    }

    fn remove_index(&mut self, index: usize) -> (usize, CacheEntry) {
        let (key, entry) = self
            .entries
            .swap_remove_index(index)
            .expect("live cache index");
        let bytes = key.len() + entry.value.len();
        self.payload_bytes -= bytes;
        if self.entries.capacity() >= 8192 && self.entries.len() <= 256 {
            self.entries.shrink_to_fit();
        }
        (bytes, entry)
    }

    fn remove_key_entry(&mut self, key: &[u8]) -> Option<(usize, SmallBytes)> {
        let index = self.entries.get_index_of(key)?;
        let (bytes, entry) = self.remove_index(index);
        Some((bytes, entry.value))
    }

    // Sample distinct dense indices. A growing replacement must keep its old value
    // until admission succeeds, even when that value is the only local entry.
    fn evict_one_sampled(
        &mut self,
        now: u64,
        protect: Option<usize>,
    ) -> Option<(usize, bool, SmallBytes)> {
        let available = self.entries.len() - usize::from(protect.is_some());
        if available == 0 {
            return None;
        }
        let start = self.next_rand() % available;
        let mut best = 0;
        let mut oldest = u64::MAX;
        for step in 0..SAMPLE_K.min(available) {
            let offset = (start + step) % available;
            let idx = offset + usize::from(protect.is_some_and(|p| p <= offset));
            let entry = self.entries.get_index(idx).unwrap().1;
            if entry.is_expired(now) {
                best = idx;
                break;
            }
            let ts = entry.last_access_ms.load(Ordering::Relaxed);
            if step == 0 || ts < oldest {
                best = idx;
                oldest = ts;
            }
        }
        let (bytes, entry) = self.remove_index(best);
        Some((bytes, entry.is_expired(now), entry.value))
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
        (
            self.shards
                .iter_mut()
                .map(|s| {
                    s.0.lock
                        .get_mut()
                        .unwrap_or_else(|p| p.into_inner())
                        .entries
                        .capacity()
                })
                .sum(),
            self.used_bytes(),
        )
    }

    pub fn used_bytes(&self) -> usize {
        self.used_bytes.0.load(Ordering::Acquire)
    }

    /// A page examines a bounded number of slots even when every item has expired.
    /// Sampling never touches TTL, LRU, hits or misses.
    pub fn preview(&self,cursor:u64,limit:usize)->Option<(Option<u64>,Vec<crate::snapshots::RowPreview>)>{
        let count=self.shards.len() as u64;
        let mut shard_id=cursor%count;let mut offset=usize::try_from(cursor/count).ok()?;
        let limit=limit.clamp(1,64);let now=self.now_ms();let mut examined=0;let mut rows=Vec::with_capacity(limit);
        let stop=shard_id.saturating_add((2*limit) as u64);
        while shard_id<count{
            if shard_id==stop{return Some((Some(shard_id),rows));}
            let shard=self.shards[shard_id as usize].0.lock.try_read().ok()?;
            while let Some((key,row))=shard.entries.get_index(offset){
                if rows.len()==limit||examined==limit*2{
                    return Some((Some((offset as u64).checked_mul(count)?.checked_add(shard_id)?),rows));
                }
                if !row.is_expired(now){rows.push(crate::snapshots::RowPreview::from_slices(key,&row.value));}
                offset+=1;examined+=1;
            }
            offset=0;shard_id+=1;
        }
        Some((None,rows))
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
        self.get_small(key).map(|v| v.to_arc())
    }

    pub fn get_small(&self, key: &[u8]) -> Option<SmallBytes> {
        let idx = self.shard_index(key);
        let expired = {
            let guard = self.shards[idx]
                .0
                .lock
                .read()
                .unwrap_or_else(|e| e.into_inner());
            let now = self.now_ms();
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
                        return Some(entry.value.clone());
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
                if guard
                    .entries
                    .get(key)
                    .is_some_and(|e| e.is_expired(self.now_ms()))
                {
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

    /// Zero-clone 8-byte u64 fast path for JIT fused `cache_table:get` + `unpack_u64`.
    pub fn get_u64(&self, key: &[u8], little: bool) -> Option<(usize, u64)> {
        let idx = self.shard_index(key);
        let expired = {
            let guard = self.shards[idx]
                .0
                .lock
                .read()
                .unwrap_or_else(|e| e.into_inner());
            let now = self.now_ms();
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
                        let bytes = entry.value.as_slice();
                        let val = if let Ok(arr) = <[u8; 8]>::try_from(bytes) {
                            if little { u64::from_le_bytes(arr) } else { u64::from_be_bytes(arr) }
                        } else {
                            0
                        };
                        return Some((bytes.len(), val));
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
                if guard
                    .entries
                    .get(key)
                    .is_some_and(|e| e.is_expired(self.now_ms()))
                {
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
        let idx = self.shard_index(key);
        let value = SmallBytes::from_slice(value);
        let mut remaining = 256usize;
        let mut dropped = Vec::new();
        for _ in 0..4 {
            let mut guard = self.shards[idx]
                .0
                .lock
                .write()
                .unwrap_or_else(|e| e.into_inner());
            let now = self.now_ms();
            let expires = if ttl_ms == 0 {
                0
            } else {
                now.saturating_add(ttl_ms)
            };
            let (fresh, needed) = loop {
                let position = guard.entries.get_index_of(key);
                let (fresh, needed) = match position {
                    Some(index) => {
                        let entry = guard.entries.get_index_mut(index).unwrap().1;
                        let old_len = entry.value.len();
                        let extra = value.len().saturating_sub(old_len);
                        if self.try_reserve_bytes(extra) {
                            let old = std::mem::replace(&mut entry.value, value);
                            entry.expires_at_ms = expires;
                            entry.last_access_ms.store(now, Ordering::Relaxed);
                            let freed = old_len.saturating_sub(entry_bytes - key.len());
                            guard.payload_bytes =
                                guard.payload_bytes - old_len + (entry_bytes - key.len());
                            if freed > 0 {
                                self.used_bytes.0.fetch_sub(freed, Ordering::Release);
                            }
                            drop(guard);
                            drop(old);
                            return Ok(true);
                        }
                        (false, extra)
                    }
                    None => {
                        if self.try_reserve_entry(entry_bytes) {
                            guard.insert_fresh(key, value, expires, now);
                            return Ok(true);
                        }
                        (true, entry_bytes)
                    }
                };
                if remaining == 0 {
                    return Err(Error::ByteLimit);
                }
                if let Some(victim) = guard.evict_one_sampled(now, position) {
                    dropped.push(self.release_victim(victim));
                    remaining -= 1;
                } else {
                    break (fresh, needed);
                }
            };
            drop(guard);
            dropped.clear();
            // Release the target lock before taking another shard. The target
            // key and both quotas are checked again on the next attempt.
            for offset in 1..self.shards.len() {
                let full = || {
                    (fresh && self.len() >= self.max_entries)
                        || self.used_bytes() > self.max_bytes - needed
                };
                if !full() || remaining == 0 {
                    break;
                }
                let mut other = self.shards[(idx + offset) & self.shard_mask]
                    .0
                    .lock
                    .write()
                    .unwrap_or_else(|e| e.into_inner());
                while remaining > 0 && full() {
                    let Some(victim) = other.evict_one_sampled(now, None) else {
                        break;
                    };
                    dropped.push(self.release_victim(victim));
                    remaining -= 1;
                }
                drop(other);
                dropped.clear();
            }
        }
        if self.len() >= self.max_entries {
            Err(Error::Full)
        } else {
            Err(Error::ByteLimit)
        }
    }

    fn release_victim(&self, (bytes, expired, value): (usize, bool, SmallBytes)) -> SmallBytes {
        self.used_bytes.0.fetch_sub(bytes, Ordering::Release);
        self.entry_count.0.fetch_sub(1, Ordering::Release);
        let counter = if expired {
            &self.expirations
        } else {
            &self.evictions
        };
        counter.0.fetch_add(1, Ordering::Relaxed);
        value
    }

    pub fn put(&self, key: &[u8], value: &[u8]) -> Result<bool, Error> {
        self.put_ex(key, value, 0)
    }

    /// Remaining TTL in milliseconds (`Some(0)` if persistent, `None` if missing or expired).
    pub fn ttl(&self, key: &[u8]) -> Option<u64> {
        let idx = self.shard_index(key);
        let guard = self.shards[idx]
            .0
            .lock
            .read()
            .unwrap_or_else(|e| e.into_inner());
        let now = self.now_ms();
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
        let dropped = {
            let mut guard = self.shards[idx]
                .0
                .lock
                .write()
                .unwrap_or_else(|e| e.into_inner());
            let now = self.now_ms();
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
        let guard = self.shards[idx]
            .0
            .lock
            .read()
            .unwrap_or_else(|e| e.into_inner());
        let now = self.now_ms();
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
        let max_scans = budget.saturating_mul(4).max(64);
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
                let initial_len = guard.entries.len();
                if initial_len == 0 {
                    guard.expire_cursor = 0;
                } else {
                    let mut cursor = guard.expire_cursor % initial_len;
                    let mut shard_steps = 0usize;
                    while scanned < max_scans
                        && removed < budget
                        && shard_steps < initial_len
                        && !guard.entries.is_empty()
                    {
                        if cursor >= guard.entries.len() {
                            cursor = 0;
                        }
                        scanned += 1;
                        shard_steps += 1;
                        let expired = guard.entries.get_index(cursor).unwrap().1.is_expired(now);
                        if expired {
                            let (freed, entry) = guard.remove_index(cursor);
                            dropped_off_lock.push(self.release_victim((freed, true, entry.value)));
                            removed += 1;
                            // Do NOT advance cursor: swap_remove moved the tail element into `cursor`.
                        } else {
                            cursor += 1;
                        }
                    }
                    guard.expire_cursor = if guard.entries.is_empty() {
                        0
                    } else {
                        cursor % guard.entries.len()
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
            let drained = {
                let mut guard = shard.0.lock.write().unwrap_or_else(|e| e.into_inner());
                if guard.entries.capacity() == 0 {
                    continue;
                }
                let hasher = *guard.entries.hasher();
                let drained = std::mem::replace(&mut guard.entries, IndexMap::with_hasher(hasher));
                guard.expire_cursor = 0;
                self.used_bytes
                    .0
                    .fetch_sub(std::mem::take(&mut guard.payload_bytes), Ordering::Release);
                self.entry_count
                    .0
                    .fetch_sub(drained.len(), Ordering::Release);
                drained
            };
            total += drained.len();
            detached.push(Box::new(drained));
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
    fn growing_value_keeps_original_and_bounds_cross_shard_eviction() {
        let cache = CacheTable::new(2, 401, 401 * 9);
        let key = 0u64.to_be_bytes();
        cache.put(&key, b"x").unwrap();
        let target = cache.shard_index(&key);
        let victims = (1u64..)
            .map(u64::to_be_bytes)
            .filter(|k| cache.shard_index(k) != target)
            .take(400);
        for victim in victims {
            cache.put(&victim, b"y").unwrap();
        }
        assert_eq!(cache.put(&key, &vec![7; 3600]), Err(Error::ByteLimit));
        assert_eq!(cache.get(&key).unwrap().as_ref(), b"x");
        assert_eq!(cache.stats().evictions, 256);
        assert_eq!(cache.used_bytes(), cache.len() * 9);
    }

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
        assert_eq!(
            total_swept, 40,
            "expire_cursor must reach all tail expired entries"
        );
        assert_eq!(c.len(), 1000);
    }
}
