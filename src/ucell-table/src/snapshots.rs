//! Per-key atomic, versioned byte snapshots for managed Actor tables.
use super::{read, write, AlignedShard};
use crate::fast_hash::FastBuildHasher;
use std::collections::HashMap;
use std::sync::{
    atomic::{AtomicU64, AtomicUsize, Ordering},
    Arc, RwLock,
};

/// An immutable value and its revision. Cloning pins its storage.
/// One owned key paired with its immutable row snapshot.
pub type KeyedRow = (Box<[u8]>, Row);
/// Next scan cursor paired with one bounded page of keyed rows.
pub type ScanPage = (u64, Vec<KeyedRow>);

#[derive(Clone, Debug)]
pub struct Row {
    /// Compare revisions of successive observations of the same key.
    pub version: u64,
    /// Compact shared storage for the value bytes.
    pub bytes: Arc<[u8]>,
}
impl Row {
    /// Read the eight-byte big-endian representation used by table counters.
    pub fn counter(&self) -> Result<i64, Error> {
        self.bytes.as_ref().try_into()
            .map(i64::from_be_bytes)
            .map_err(|_| Error::InvalidCounter)
    }
}

/// A write precondition evaluated under the same shard lock as the mutation.
#[derive(Clone, Copy)]
pub enum Condition {
    /// Replace an existing row or insert a missing one.
    Any,
    /// Insert only if the key has no row.
    Absent,
    /// Replace only the row with this observed revision.
    Version(u64),
}

/// Errors leave the target row and both quotas unchanged.
#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    /// A new key would exceed the maximum row count.
    Full,
    /// The new sum of key and value lengths would exceed the byte limit.
    ByteLimit,
    /// The shard has assigned all available revisions.
    VersionExhausted,
    /// The counter is absent or its payload is not eight bytes.
    InvalidCounter,
    /// The requested addition would overflow a signed 64-bit integer.
    Overflow,
}

/// Bounds key and value bytes as well as entry count, across all shards.
#[repr(align(64))]
struct AlignedAtomicUsize(AtomicUsize);

struct Slot {
    row: Row,
    /// Exact index in `SnapshotShard::keys` for O(1) swap-remove and O(K) pagination (AUD-04).
    ring_idx: usize,
}

struct SnapshotShard {
    entries: HashMap<Arc<[u8]>, Slot, FastBuildHasher>,
    keys: Vec<Arc<[u8]>>,
}

impl SnapshotShard {
    fn new(hasher: FastBuildHasher) -> Self {
        Self {
            entries: HashMap::with_hasher(hasher),
            keys: Vec::new(),
        }
    }

    fn insert_fresh(&mut self, key: Arc<[u8]>, row: Row) {
        let ring_idx = self.keys.len();
        self.keys.push(Arc::clone(&key));
        self.entries.insert(key, Slot { row, ring_idx });
    }

    fn remove_key(&mut self, key: &[u8]) -> Option<(Arc<[u8]>, Row)> {
        let (owned_key, slot) = self.entries.remove_entry(key)?;
        let idx = slot.ring_idx;
        let last = self.keys.len() - 1;
        self.keys.swap_remove(idx);
        if idx < last {
            let moved_key = &self.keys[idx];
            if let Some(moved_slot) = self.entries.get_mut(moved_key) {
                moved_slot.ring_idx = idx;
            }
        }
        Some((owned_key, slot.row))
    }
}

pub struct SnapshotTable {
    shards: Vec<AlignedShard<SnapshotShard>>,
    shard_hash: FastBuildHasher,
    size: AlignedAtomicUsize,
    max_entries: usize,
    // Cache-line-isolated atomic byte quota eliminates false sharing with `size`.
    bytes: AlignedAtomicUsize,
    max_bytes: usize,
    revisions: Vec<Revision>,
}

// A version is compared only for its own key. Keep independent writers
// off a global revision counter and preserve revisions across removal.
#[repr(align(64))]
struct Revision(AtomicU64);

impl SnapshotTable {
    /// Allocate the shard headers. Storage for rows is allocated on demand.
    pub fn new(shards: usize, entries: usize, max_bytes: usize) -> Self {
        assert!(shards > 0);
        let shard_hash = FastBuildHasher::new();
        Self {
            shards: (0..shards)
                .map(|_| AlignedShard(RwLock::new(SnapshotShard::new(shard_hash))))
                .collect(),
            shard_hash,
            size: AlignedAtomicUsize(AtomicUsize::new(0)),
            max_entries: entries,
            bytes: AlignedAtomicUsize(AtomicUsize::new(0)),
            max_bytes,
            revisions: (0..shards).map(|_| Revision(AtomicU64::new(0))).collect(),
        }
    }

    #[inline(always)]
    fn shard(&self, key: &[u8]) -> usize {
        self.shard_hash.shard_index(key, self.shards.len())
    }

    /// Return the configured maximum number of rows and total key/value bytes.
    pub fn limits(&self) -> (usize, usize) {
        (self.max_entries, self.max_bytes)
    }

    /// Number of admitted rows at the time of the read.
    pub fn len(&self) -> usize {
        self.size.0.load(Ordering::Acquire)
    }

    /// Returns true when no rows are admitted.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Bucket capacity and resident logical payload after the caller detaches
    /// the table. A once-large table may still own buckets after its last erase.
    pub fn reclamation_size(&mut self) -> (usize, usize) {
        let slots = self
            .shards
            .iter_mut()
            .map(|shard| {
                let s = shard.0.get_mut().unwrap_or_else(|e| e.into_inner());
                s.entries.capacity().saturating_add(s.keys.capacity())
            })
            .sum();
        (slots, self.bytes.0.load(Ordering::Relaxed))
    }

    /// Only the Arc is copied under the read lock. The caller can copy or decode later.
    pub fn get(&self, key: &[u8]) -> Option<Row> {
        read(&self.shards[self.shard(key)].0)
            .entries
            .get(key)
            .map(|slot| slot.row.clone())
    }

    // Caller holds this shard's write lock.
    fn next_version(&self, shard: usize) -> Result<u64, Error> {
        self.revisions[shard]
            .0
            .load(Ordering::Relaxed)
            .checked_add(1)
            .ok_or(Error::VersionExhausted)
    }

    /// Current logical key+value bytes admitted across all shards.
    pub fn used_bytes(&self) -> usize {
        self.bytes.0.load(Ordering::Acquire)
    }

    #[inline]
    fn try_reserve_entry(&self) -> Result<(), Error> {
        let prev = self.size.0.fetch_add(1, Ordering::AcqRel);
        if prev >= self.max_entries {
            self.size.0.fetch_sub(1, Ordering::AcqRel);
            return Err(Error::Full);
        }
        Ok(())
    }

    #[inline]
    fn try_adjust_bytes(&self, old_bytes: usize, new_bytes: usize) -> Result<(), Error> {
        if new_bytes == old_bytes {
            return Ok(());
        }
        if new_bytes < old_bytes {
            self.bytes.0.fetch_sub(old_bytes - new_bytes, Ordering::AcqRel);
            return Ok(());
        }
        let delta = new_bytes - old_bytes;
        if delta > self.max_bytes {
            return Err(Error::ByteLimit);
        }
        let prev = self.bytes.0.fetch_add(delta, Ordering::AcqRel);
        if prev > self.max_bytes - delta {
            self.bytes.0.fetch_sub(delta, Ordering::AcqRel);
            return Err(Error::ByteLimit);
        }
        Ok(())
    }

    /// Return false on a condition mismatch. An admission error preserves the old row.
    pub fn put(
        &self,
        key: Box<[u8]>,
        bytes: Box<[u8]>,
        condition: Condition,
    ) -> Result<bool, Error> {
        let shard_idx = self.shard(&key);
        let mut shard = write(&self.shards[shard_idx].0);
        if let Some(existing) = shard.entries.get_mut(key.as_ref()) {
            match condition {
                Condition::Absent => return Ok(false),
                Condition::Version(n) if existing.row.version != n => return Ok(false),
                _ => {}
            }
            let version = self.next_version(shard_idx)?;
            let old_bytes = existing.row.bytes.len();
            let new_bytes = bytes.len();
            self.try_adjust_bytes(old_bytes, new_bytes)?;
            let replaced = std::mem::replace(
                &mut existing.row,
                Row {
                    version,
                    bytes: Arc::from(bytes),
                },
            );
            self.revisions[shard_idx].0.store(version, Ordering::Relaxed);
            drop(shard);
            drop(replaced);
            drop(key);
            return Ok(true);
        }

        // Fresh key insertion
        if matches!(condition, Condition::Version(_)) {
            return Ok(false);
        }
        let version = self.next_version(shard_idx)?;
        let new_bytes = bytes
            .len()
            .checked_add(key.len())
            .ok_or(Error::ByteLimit)?;
        self.try_reserve_entry()?;
        if let Err(err) = self.try_adjust_bytes(0, new_bytes) {
            self.size.0.fetch_sub(1, Ordering::AcqRel);
            return Err(err);
        }
        let key_arc: Arc<[u8]> = Arc::from(key);
        shard.insert_fresh(
            key_arc,
            Row {
                version,
                bytes: Arc::from(bytes),
            },
        );
        self.revisions[shard_idx].0.store(version, Ordering::Relaxed);
        drop(shard);
        Ok(true)
    }

    /// Delete a matching key. Supplying a revision also checks for intervening writes.
    pub fn remove(&self, key: &[u8], version: Option<u64>) -> bool {
        let removed = {
            let mut shard = write(&self.shards[self.shard(key)].0);
            if version.is_some_and(|v| shard.entries.get(key).is_none_or(|s| s.row.version != v)) {
                return false;
            }
            shard.remove_key(key)
        };
        let Some((owned_key, row)) = removed else {
            return false;
        };
        self.bytes.0
            .fetch_sub(owned_key.len() + row.bytes.len(), Ordering::AcqRel);
        self.size.0.fetch_sub(1, Ordering::AcqRel);
        drop(owned_key);
        drop(row);
        true
    }

    /// Remove every entry across all shards, dropping storage outside shard locks.
    pub fn clear(&self) -> usize {
        let (total, detached) = self.clear_detached();
        drop(detached);
        total
    }

    /// Detach all shard maps + key rings so large clears can be dropped off Actor worker threads (`AUD-05`).
    pub fn clear_detached(&self) -> (usize, Vec<Box<dyn std::any::Any + Send>>) {
        let mut total = 0usize;
        let mut detached: Vec<Box<dyn std::any::Any + Send>> = Vec::new();
        for shard in &self.shards {
            let old = {
                let mut guard = write(&shard.0);
                std::mem::replace(&mut *guard, SnapshotShard::new(self.shard_hash))
            };
            if old.entries.is_empty() {
                continue;
            }
            let count = old.entries.len();
            let freed: usize = old
                .entries
                .iter()
                .map(|(k, slot)| k.len() + slot.row.bytes.len())
                .sum();
            self.bytes.0.fetch_sub(freed, Ordering::AcqRel);
            self.size.0.fetch_sub(count, Ordering::AcqRel);
            total += count;
            detached.push(Box::new(old));
        }
        (total, detached)
    }

    /// Strict O(K)-per-page, O(N)-total shard-by-shard cursor scan via dense key ring (`AUD-04`).
    /// Cursor 0 starts at shard 0; a returned cursor of 0 indicates scan completion.
    pub fn scan(
        &self,
        cursor: u64,
        limit: usize,
        max_bytes: usize,
    ) -> Result<ScanPage, Error> {
        if limit == 0 {
            return Ok((cursor, Vec::new()));
        }
        let mut shard_idx = (cursor >> 32) as usize;
        let mut offset = (cursor & 0xffff_ffff) as usize;
        let mut out = Vec::with_capacity(limit.min(256));
        let mut remaining = max_bytes;
        while shard_idx < self.shards.len() && out.len() < limit {
            let shard = read(&self.shards[shard_idx].0);
            let total_in_shard = shard.keys.len();
            let mut consumed = 0usize;
            if offset < total_in_shard {
                for key in &shard.keys[offset..] {
                    if out.len() >= limit {
                        break;
                    }
                    if let Some(slot) = shard.entries.get(key) {
                        let entry_bytes = key.len() + slot.row.bytes.len();
                        if entry_bytes > remaining {
                            if out.is_empty() {
                                return Err(Error::ByteLimit);
                            }
                            let next_cursor =
                                ((shard_idx as u64) << 32) | ((offset + consumed) as u64);
                            return Ok((next_cursor, out));
                        }
                        remaining -= entry_bytes;
                        out.push((Box::from(key.as_ref()), slot.row.clone()));
                    }
                    consumed += 1;
                }
            }
            if offset + consumed < total_in_shard {
                let next_cursor = ((shard_idx as u64) << 32) | ((offset + consumed) as u64);
                return Ok((next_cursor, out));
            }
            shard_idx += 1;
            offset = 0;
        }
        let next_cursor = if shard_idx < self.shards.len() {
            (shard_idx as u64) << 32
        } else {
            0
        };
        Ok((next_cursor, out))
    }

    /// Add to an existing eight-byte big-endian i64 and return the new value.
    pub fn update_counter(&self, key: &[u8], delta: i64) -> Result<i64, Error> {
        let shard_idx = self.shard(key);
        let mut shard = write(&self.shards[shard_idx].0);
        let slot = shard.entries.get_mut(key).ok_or(Error::InvalidCounter)?;
        let next = slot.row.counter()?.checked_add(delta).ok_or(Error::Overflow)?;
        slot.row.version = self.next_version(shard_idx)?;
        self.revisions[shard_idx]
            .0
            .store(slot.row.version, Ordering::Relaxed);
        if let Some(buf) = Arc::get_mut(&mut slot.row.bytes) {
            buf.copy_from_slice(&next.to_be_bytes());
        } else {
            slot.row.bytes = Arc::from(next.to_be_bytes().as_slice());
        }
        Ok(next)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Barrier;
    fn b(v: &[u8]) -> Box<[u8]> {
        v.into()
    }
    #[test]
    fn versions_and_quotas_survive_overwrite_delete_and_reinsert() {
        let table = SnapshotTable::new(4, 2, 6);
        assert!(table.put(b(b"a"), b(b"12"), Condition::Absent).unwrap());
        let saved = table.get(b"a").unwrap();
        assert!(table.put(b(b"b"), b(b"ab"), Condition::Any).unwrap());
        assert_eq!(
            table.put(b(b"a"), b(b"123"), Condition::Any),
            Err(Error::ByteLimit)
        );
        assert_eq!(table.put(b(b"c"), b(b""), Condition::Any), Err(Error::Full));
        assert!(!table.put(b(b"a"), b(b"XX"), Condition::Absent).unwrap());
        assert!(table
            .put(b(b"a"), b(b""), Condition::Version(saved.version))
            .unwrap());
        assert_eq!(saved.bytes.as_ref(), b"12");
        assert!(!table.remove(b"a", Some(saved.version)));
        assert!(table.remove(b"a", None));
        assert!(table.put(b(b"a"), b(b"34"), Condition::Absent).unwrap());
        assert!(!table
            .put(b(b"a"), b(b"56"), Condition::Version(saved.version))
            .unwrap());
        assert_eq!(table.used_bytes(), 6);
    }
    #[test]
    fn contending_writers_preserve_snapshot_and_counter() {
        let table = SnapshotTable::new(8, 16, 200);
        let ready = Barrier::new(8);
        std::thread::scope(|s| {
            for _ in 0..8 {
                s.spawn(|| {
                    ready.wait();
                    table
                        .put(b(b"c"), b(&0i64.to_be_bytes()), Condition::Absent)
                        .unwrap();
                    for _ in 0..1000 {
                        table.update_counter(b"c", 1).unwrap();
                    }
                });
            }
        });
        let row = table.get(b"c").unwrap();
        assert_eq!(row.bytes.as_ref(), &8000i64.to_be_bytes());
        assert_eq!(table.update_counter(b"c", i64::MAX), Err(Error::Overflow));
        assert_eq!(table.get(b"c").unwrap().version, row.version);
    }
    #[test]
    fn independent_shards_share_the_byte_budget() {
        let table = SnapshotTable::new(16, 32, 30);
        let ready = Barrier::new(16);
        std::thread::scope(|s| {
            for i in 0..16 {
                let t = &table;
                let barrier = &ready;
                s.spawn(move || {
                    barrier.wait();
                    let _ = t.put(b(&[i]), b(&[0, 0]), Condition::Any);
                });
            }
        });
        assert_eq!(table.len(), 10);
        assert_eq!(table.used_bytes(), 30);
    }

    #[test]
    fn aud04_dense_key_ring_full_table_scan_visits_every_entry_once_in_linear_time() {
        let t = SnapshotTable::new(16, 20_000, 10 * 1024 * 1024);
        for i in 0..10_000u32 {
            let k = format!("k:{i:05}");
            t.put(k.as_bytes().into(), b"payload".as_slice().into(), Condition::Any)
                .unwrap();
        }
        // Delete 2,000 keys to exercise swap_remove ring_idx updates.
        for i in (0..10_000u32).step_by(5) {
            let k = format!("k:{i:05}");
            assert!(t.remove(k.as_bytes(), None));
        }
        assert_eq!(t.len(), 8_000);

        let mut cursor = 0u64;
        let mut seen = std::collections::HashSet::with_capacity(8_000);
        loop {
            let (next, page) = t.scan(cursor, 64, 1024 * 1024).unwrap();
            for (k, _) in page {
                assert!(seen.insert(k), "duplicate key during dense-ring pagination");
            }
            if next == 0 {
                break;
            }
            cursor = next;
        }
        assert_eq!(seen.len(), 8_000);
    }
}
