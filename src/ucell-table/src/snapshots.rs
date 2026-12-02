//! Per-key atomic, versioned byte snapshots for managed Actor tables.
use super::{read, write, AlignedShard};
use crate::fast_hash::FastBuildHasher;
use indexmap::map::raw_entry_v1::RawEntryMut;
use indexmap::map::RawEntryApiV1;
use indexmap::IndexMap;
use std::borrow::Cow;
use std::hash::BuildHasher;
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
        self.bytes
            .as_ref()
            .try_into()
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

struct SnapshotShard {
    entries: IndexMap<Box<[u8]>, Row, FastBuildHasher>,
    payload_bytes: usize,
}

impl SnapshotShard {
    fn new(hasher: FastBuildHasher) -> Self {
        Self {
            entries: IndexMap::with_hasher(hasher),
            payload_bytes: 0,
        }
    }
}

pub struct RowPreview { pub key:Vec<u8>, pub key_len:usize, pub value:Vec<u8>, pub value_len:usize }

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

impl RowPreview {
    pub(crate) fn from_slices(key:&[u8],value:&[u8])->Self{
        Self{key:key[..key.len().min(32)].to_vec(),key_len:key.len(),
            value:value[..value.len().min(32)].to_vec(),value_len:value.len()}
    }
}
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
                s.entries.capacity()
            })
            .sum();
        (slots, self.bytes.0.load(Ordering::Relaxed))
    }

    /// Only the Arc is copied under the read lock. The caller can copy or decode later.
    pub fn get(&self, key: &[u8]) -> Option<Row> {
        let hash = self.shard_hash.hash_one(key);
        let shard = self.shard_hash.shard_from_hash(hash, self.shards.len());
        read(&self.shards[shard].0)
            .entries
            .raw_entry_v1()
            .from_key_hashed_nocheck(hash, key)
            .map(|(_, row)| row.clone())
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
        self.size
            .0
            .try_update(Ordering::AcqRel, Ordering::Relaxed, |count| {
                (count < self.max_entries).then(|| count + 1)
            })
            .map(|_| ())
            .map_err(|_| Error::Full)
    }

    #[inline]
    fn try_adjust_bytes(&self, old_bytes: usize, new_bytes: usize) -> Result<(), Error> {
        if new_bytes == old_bytes {
            return Ok(());
        }
        if new_bytes < old_bytes {
            self.bytes
                .0
                .fetch_sub(old_bytes - new_bytes, Ordering::AcqRel);
            return Ok(());
        }
        let delta = new_bytes - old_bytes;
        if delta > self.max_bytes {
            return Err(Error::ByteLimit);
        }
        self.bytes
            .0
            .try_update(Ordering::AcqRel, Ordering::Relaxed, |used| {
                used.checked_add(delta).filter(|&n| n <= self.max_bytes)
            })
            .map(|_| ())
            .map_err(|_| Error::ByteLimit)
    }

    /// Return false on a condition mismatch. An admission error preserves the old row.
    pub fn put(
        &self,
        key: Box<[u8]>,
        bytes: Box<[u8]>,
        condition: Condition,
    ) -> Result<bool, Error> {
        self.put_bytes(Cow::Owned(key.into_vec()), &bytes, condition)
    }

    /// Overwrite from a borrowed payload. The map takes ownership of the key only
    /// on insertion. Passing a slice borrows it until then; an owned Vec can move.
    pub fn put_bytes(
        &self,
        key: Cow<'_, [u8]>,
        bytes: &[u8],
        condition: Condition,
    ) -> Result<bool, Error> {
        let hash = self.shard_hash.hash_one(key.as_ref());
        let shard_idx = self.shard_hash.shard_from_hash(hash, self.shards.len());
        let mut guard = write(&self.shards[shard_idx].0);
        let SnapshotShard {
            entries,
            payload_bytes,
        } = &mut *guard;
        // Every shard uses the same FastBuildHasher seed as shard selection.
        let entry = entries
            .raw_entry_mut_v1()
            .from_key_hashed_nocheck(hash, key.as_ref());
        let (version, retired) = match entry {
            RawEntryMut::Occupied(mut slot) => {
                let row = slot.get_mut();
                match condition {
                    Condition::Absent => return Ok(false),
                    Condition::Version(n) if row.version != n => return Ok(false),
                    _ => {}
                }
                let version = self.next_version(shard_idx)?;
                let old_len = row.bytes.len();
                self.try_adjust_bytes(old_len, bytes.len())?;
                // A pinned Row must keep seeing its original immutable bytes.
                let unique = if old_len == bytes.len() {
                    Arc::get_mut(&mut row.bytes)
                } else {
                    None
                };
                let retired = if let Some(dest) = unique {
                    dest.copy_from_slice(bytes);
                    None
                } else {
                    Some(std::mem::replace(&mut row.bytes, Arc::from(bytes)))
                };
                row.version = version;
                *payload_bytes = *payload_bytes - old_len + bytes.len();
                (version, retired)
            }
            RawEntryMut::Vacant(slot) => {
                if matches!(condition, Condition::Version(_)) {
                    return Ok(false);
                }
                let version = self.next_version(shard_idx)?;
                let added = bytes
                    .len()
                    .checked_add(key.as_ref().len())
                    .ok_or(Error::ByteLimit)?;
                self.try_reserve_entry()?;
                if let Err(err) = self.try_adjust_bytes(0, added) {
                    self.size.0.fetch_sub(1, Ordering::AcqRel);
                    return Err(err);
                }
                slot.insert_hashed_nocheck(
                    hash,
                    key.into_owned().into_boxed_slice(),
                    Row {
                        version,
                        bytes: Arc::from(bytes),
                    },
                );
                *payload_bytes += added;
                (version, None)
            }
        };
        self.revisions[shard_idx]
            .0
            .store(version, Ordering::Relaxed);
        drop(guard);
        drop(retired);
        Ok(true)
    }

    /// Delete a matching key. Supplying a revision also checks for intervening writes.
    pub fn remove(&self, key: &[u8], version: Option<u64>) -> bool {
        let removed = {
            let mut shard = write(&self.shards[self.shard(key)].0);
            if version.is_some_and(|v| shard.entries.get(key).is_none_or(|row| row.version != v)) {
                return false;
            }
            let Some((owned_key, row)) = shard.entries.swap_remove_entry(key) else {
                return false;
            };
            let bytes = owned_key.len() + row.bytes.len();
            shard.payload_bytes -= bytes;
            self.bytes.0.fetch_sub(bytes, Ordering::AcqRel);
            self.size.0.fetch_sub(1, Ordering::AcqRel);
            if shard.entries.len() <= 256 && shard.entries.capacity() >= 8192 {
                shard.entries.shrink_to_fit();
            }
            (owned_key, row)
        };
        drop(removed);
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
                let old = std::mem::replace(&mut *guard, SnapshotShard::new(self.shard_hash));
                self.bytes.0.fetch_sub(old.payload_bytes, Ordering::AcqRel);
                self.size.0.fetch_sub(old.entries.len(), Ordering::AcqRel);
                old
            };
            total += old.entries.len();
            if old.entries.capacity() == 0 {
                continue;
            }
            detached.push(Box::new(old));
        }
        (total, detached)
    }

    /// Strict O(K)-per-page, O(N)-total shard-by-shard cursor scan via dense key ring (`AUD-04`).
    /// Cursor 0 starts at shard 0; a returned cursor of 0 indicates scan completion.
    pub fn scan(&self, cursor: u64, limit: usize, max_bytes: usize) -> Result<ScanPage, Error> {
        if limit == 0 {
            return Ok((cursor, Vec::new()));
        }
        let shards = self.shards.len() as u64;
        let mut shard_idx = (cursor % shards) as usize;
        let mut offset = usize::try_from(cursor / shards).unwrap_or(usize::MAX);
        let encode = |shard: usize, offset: usize| {
            (offset as u64)
                .checked_mul(shards)
                .and_then(|n| n.checked_add(shard as u64))
                .ok_or(Error::Overflow)
        };
        let mut out = Vec::with_capacity(limit.min(256));
        let mut remaining = max_bytes;
        while shard_idx < self.shards.len() && out.len() < limit {
            let shard = read(&self.shards[shard_idx].0);
            let total_in_shard = shard.entries.len();
            let mut consumed = 0usize;
            if let Some(page) = shard.entries.get_range(offset..) {
                for (key, row) in page.iter().take(limit - out.len()) {
                    let entry_bytes = key.len() + row.bytes.len();
                    if entry_bytes > remaining {
                        if out.is_empty() {
                            return Err(Error::ByteLimit);
                        }
                        let next = encode(shard_idx, offset + consumed)?;
                        return Ok((next, out));
                    }
                    remaining -= entry_bytes;
                    out.push((key.clone(), row.clone()));
                    consumed += 1;
                }
            }
            if offset + consumed < total_in_shard {
                let next_cursor = encode(shard_idx, offset + consumed)?;
                return Ok((next_cursor, out));
            }
            shard_idx += 1;
            offset = 0;
        }
        let next_cursor = if shard_idx < self.shards.len() {
            shard_idx as u64
        } else {
            0
        };
        Ok((next_cursor, out))
    }

    /// A weakly consistent, nonblocking page. Offsets index the current shard
    /// directly. Large keys and values are never cloned for inspection.
    pub fn preview(&self, cursor: u64, limit: usize) -> Option<(Option<u64>, Vec<RowPreview>)> {
        let count = self.shards.len() as u64;
        let mut shard_id = cursor % count;
        let mut offset = usize::try_from(cursor / count).ok()?;
        let limit = limit.clamp(1, 64);
        let mut rows = Vec::with_capacity(limit);
        let stop = shard_id.saturating_add((2 * limit) as u64);
        while shard_id < count {
            if shard_id == stop { return Some((Some(shard_id), rows)); }
            let shard = self.shards[shard_id as usize].0.try_read().ok()?;
            while let Some((key, row)) = shard.entries.get_index(offset) {
                if rows.len() == limit {
                    return Some((Some((offset as u64).checked_mul(count)?.checked_add(shard_id)?), rows));
                }
                rows.push(RowPreview::from_slices(key,&row.bytes));
                offset += 1;
            }
            shard_id += 1;
            offset = 0;
        }
        Some((None, rows))
    }

    /// Add to an existing eight-byte big-endian i64 and return the new value.
    pub fn update_counter(&self, key: &[u8], delta: i64) -> Result<i64, Error> {
        let shard_idx = self.shard(key);
        let mut shard = write(&self.shards[shard_idx].0);
        let slot = shard.entries.get_mut(key).ok_or(Error::InvalidCounter)?;
        let next = slot.counter()?.checked_add(delta).ok_or(Error::Overflow)?;
        slot.version = self.next_version(shard_idx)?;
        self.revisions[shard_idx]
            .0
            .store(slot.version, Ordering::Relaxed);
        if let Some(buf) = Arc::get_mut(&mut slot.bytes) {
            buf.copy_from_slice(&next.to_be_bytes());
        } else {
            slot.bytes = Arc::from(next.to_be_bytes().as_slice());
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
    fn equal_length_writes_reuse_only_unpinned_snapshot_storage() {
        let table = SnapshotTable::new(3, 1, 5);
        let key = b"k".as_slice();
        assert!(table
            .put_bytes(Cow::Borrowed(key), b"1234", Condition::Absent)
            .unwrap());
        let original = table.get(key).unwrap().bytes.as_ptr();
        assert!(table
            .put_bytes(Cow::Owned(key.to_vec()), b"abcd", Condition::Any)
            .unwrap());
        let pinned = table.get(key).unwrap();
        assert_eq!(pinned.bytes.as_ptr(), original);
        assert!(table
            .put_bytes(
                Cow::Borrowed(key),
                b"5678",
                Condition::Version(pinned.version)
            )
            .unwrap());
        let current = table.get(key).unwrap();
        assert_ne!(current.bytes.as_ptr(), pinned.bytes.as_ptr());
        assert_eq!(pinned.bytes.as_ref(), b"abcd");
        assert_eq!(current.bytes.as_ref(), b"5678");
        assert!(current.version > pinned.version);
        assert_eq!(table.used_bytes(), 5);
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
            t.put(
                k.as_bytes().into(),
                b"payload".as_slice().into(),
                Condition::Any,
            )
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
