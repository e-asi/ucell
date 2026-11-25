//! Per-key atomic, versioned byte snapshots for managed Actor tables.
use super::{write, ShardedTable};
use std::collections::hash_map::Entry;
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc, Mutex,
};

/// An immutable value and its revision. Cloning pins its storage.
#[derive(Clone, Debug)]
pub struct Row {
    /// Compare revisions of successive observations of the same key.
    pub version: u64,
    /// Compact shared storage for the value bytes.
    pub bytes: Arc<Box<[u8]>>,
}
impl Row {
    /// Read the eight-byte big-endian representation used by table counters.
    pub fn counter(&self) -> Result<i64, Error> {
        self.bytes
            .as_ref()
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
pub struct SnapshotTable {
    rows: ShardedTable<Box<[u8]>, Row>,
    // This guard serializes changes to BOTH the row and byte quotas. Same-size
    // replacements and counter increments only need their shard's write lock.
    bytes: Mutex<usize>,
    max_bytes: usize,
    revisions: Vec<Revision>,
}

// A version is compared only for its own key. Keep independent writers
// off a global revision counter and preserve revisions across removal.
#[repr(align(64))]
struct Revision(AtomicU64);

impl SnapshotTable {
    /// Allocate the shard headers. Storage for rows is allocated on demand.
    /// As with ShardedTable::new, shards must be positive.
    pub fn new(shards: usize, entries: usize, max_bytes: usize) -> Self {
        Self {
            rows: ShardedTable::new(shards, entries),
            bytes: Mutex::new(0),
            max_bytes,
            revisions: (0..shards).map(|_| Revision(AtomicU64::new(0))).collect(),
        }
    }
    /// Return the configured maximum number of rows and total key/value bytes.
    pub fn limits(&self) -> (usize, usize) {
        (self.rows.max_entries, self.max_bytes)
    }
    /// Number of admitted rows at the time of the read.
    pub fn len(&self) -> usize {
        self.rows.len()
    }
    /// Returns true when no rows are admitted.
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }
    /// Bucket capacity and resident logical payload after the caller detaches
    /// the table. A once-large table may still own buckets after its last erase.
    pub fn reclamation_size(&mut self) -> (usize, usize) {
        let slots = self
            .rows
            .shards
            .iter_mut()
            .map(|shard| {
                shard
                    .get_mut()
                    .unwrap_or_else(|e| e.into_inner())
                    .capacity()
            })
            .sum();
        (
            slots,
            *self.bytes.get_mut().unwrap_or_else(|e| e.into_inner()),
        )
    }

    /// Only the Arc is copied under the read lock. The caller can copy or decode later.
    pub fn get(&self, key: &[u8]) -> Option<Row> {
        super::read(&self.rows.shards[self.rows.shard(key)])
            .get(key)
            .cloned()
    }

    // Caller holds this shard's write lock.
    fn next_version(&self, shard: usize) -> Result<u64, Error> {
        self.revisions[shard]
            .0
            .load(Ordering::Relaxed)
            .checked_add(1)
            .ok_or(Error::VersionExhausted)
    }

    /// Return false on a condition mismatch. An admission error preserves the old row.
    pub fn put(
        &self,
        key: Box<[u8]>,
        bytes: Box<[u8]>,
        condition: Condition,
    ) -> Result<bool, Error> {
        let shard = self.rows.shard(&key);
        let mut map = write(&self.rows.shards[shard]);
        let slot = map.entry(key);
        let old = match &slot {
            Entry::Occupied(e) => Some(e.get()),
            Entry::Vacant(_) => None,
        };
        match condition {
            Condition::Absent if old.is_some() => return Ok(false),
            Condition::Version(n) if old.map(|row| row.version) != Some(n) => return Ok(false),
            _ => {}
        }
        let version = self.next_version(shard)?;
        let old_bytes = old.map_or(0, |row| row.bytes.len());
        let inserting = old.is_none();
        let new_bytes = if inserting {
            bytes
                .len()
                .checked_add(slot.key().len())
                .ok_or(Error::ByteLimit)?
        } else {
            bytes.len()
        };
        if inserting || old_bytes != new_bytes {
            let mut used = self.bytes.lock().unwrap_or_else(|e| e.into_inner());
            if inserting && self.rows.len() == self.rows.max_entries {
                return Err(Error::Full);
            }
            let next = (*used - old_bytes)
                .checked_add(new_bytes)
                .filter(|n| *n <= self.max_bytes)
                .ok_or(Error::ByteLimit)?;
            *used = next;
            if inserting {
                self.rows.size.fetch_add(1, Ordering::Relaxed);
            }
        }
        let row = Row {
            version,
            bytes: Arc::new(bytes),
        };
        match slot {
            Entry::Occupied(mut e) => {
                e.insert(row);
            }
            Entry::Vacant(e) => {
                e.insert(row);
            }
        }
        self.revisions[shard].0.store(version, Ordering::Relaxed);
        Ok(true)
    }
    /// Delete a matching key. Supplying a revision also checks for intervening writes.
    pub fn remove(&self, key: &[u8], version: Option<u64>) -> bool {
        let mut map = write(&self.rows.shards[self.rows.shard(key)]);
        if version.is_some_and(|v| map.get(key).is_none_or(|r| r.version != v)) {
            return false;
        }
        let Some((key, row)) = map.remove_entry(key) else {
            return false;
        };
        {
            let mut used = self.bytes.lock().unwrap_or_else(|e| e.into_inner());
            *used -= key.len() + row.bytes.len();
            self.rows.size.fetch_sub(1, Ordering::Relaxed);
        }
        true
    }
    /// Add to an existing eight-byte big-endian i64 and return the new value.
    pub fn update_counter(&self, key: &[u8], delta: i64) -> Result<i64, Error> {
        let shard = self.rows.shard(key);
        let mut map = write(&self.rows.shards[shard]);
        let row = map.get_mut(key).ok_or(Error::InvalidCounter)?;
        let next = row.counter()?.checked_add(delta).ok_or(Error::Overflow)?;
        row.version = self.next_version(shard)?;
        self.revisions[shard]
            .0
            .store(row.version, Ordering::Relaxed);
        Arc::make_mut(&mut row.bytes).copy_from_slice(&next.to_be_bytes());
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
        assert_eq!(saved.bytes.as_ref().as_ref(), b"12");
        assert!(!table.remove(b"a", Some(saved.version)));
        assert!(table.remove(b"a", None));
        assert!(table.put(b(b"a"), b(b"34"), Condition::Absent).unwrap());
        assert!(!table
            .put(b(b"a"), b(b"56"), Condition::Version(saved.version))
            .unwrap());
        assert_eq!(*table.bytes.lock().unwrap(), 6);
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
        assert_eq!(row.bytes.as_ref().as_ref(), &8000i64.to_be_bytes());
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
        assert_eq!(table.rows.len(), 10);
        assert_eq!(*table.bytes.lock().unwrap(), 30);
    }
}
