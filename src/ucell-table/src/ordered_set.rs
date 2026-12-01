//! Ordered key-value table (ETS `ordered_set`-inspired) backed by a `BTreeMap`.
//!
//! Provides lexicographic byte-order navigation (`first`/`last`/`next`/`prev`),
//! bounded range and prefix scans, per-key versioned CAS, atomic 8-byte i64
//! counters, lock-free atomic byte/row quotas, and off-lock value reclamation.

use crate::snapshots::{Condition, Error, KeyedRow, Row};
use std::collections::btree_map::Entry;
use std::collections::BTreeMap;
use std::ops::Bound;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, RwLock};

/// Lexicographically ordered byte-snapshot table with bounded rows and bytes.
pub struct OrderedSetTable {
    map: RwLock<BTreeMap<Box<[u8]>, Row>>,
    size: AtomicUsize,
    used_bytes: AtomicUsize,
    max_entries: usize,
    max_bytes: usize,
    revision: AtomicU64,
}

impl OrderedSetTable {
    pub fn new(max_entries: usize, max_bytes: usize) -> Self {
        Self {
            map: RwLock::new(BTreeMap::new()),
            size: AtomicUsize::new(0),
            used_bytes: AtomicUsize::new(0),
            max_entries,
            max_bytes,
            revision: AtomicU64::new(0),
        }
    }

    pub fn limits(&self) -> (usize, usize) {
        (self.max_entries, self.max_bytes)
    }

    pub fn len(&self) -> usize {
        self.size.load(Ordering::Acquire)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn used_bytes(&self) -> usize {
        self.used_bytes.load(Ordering::Acquire)
    }

    pub fn reclamation_size(&mut self) -> (usize, usize) {
        (
            self.map.get_mut().unwrap_or_else(|e| e.into_inner()).len(),
            self.used_bytes.load(Ordering::Relaxed),
        )
    }

    fn next_version(&self) -> Result<u64, Error> {
        self.revision
            .load(Ordering::Relaxed)
            .checked_add(1)
            .ok_or(Error::VersionExhausted)
    }

    pub fn get(&self, key: &[u8]) -> Option<Row> {
        self.map
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .get(key)
            .cloned()
    }

    pub fn put(
        &self,
        key: Box<[u8]>,
        bytes: Box<[u8]>,
        condition: Condition,
    ) -> Result<bool, Error> {
        let mut map = self.map.write().unwrap_or_else(|e| e.into_inner());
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
        let version = self.next_version()?;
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
        if inserting && self.size.load(Ordering::Relaxed) >= self.max_entries {
            return Err(Error::Full);
        }
        let cur_used = self.used_bytes.load(Ordering::Relaxed);
        let next_used = (cur_used - old_bytes)
            .checked_add(new_bytes)
            .filter(|n| *n <= self.max_bytes)
            .ok_or(Error::ByteLimit)?;
        self.used_bytes.store(next_used, Ordering::Release);
        if inserting {
            self.size.fetch_add(1, Ordering::Release);
        }
        let row = Row {
            version,
            bytes: Arc::from(bytes),
        };
        let replaced = match slot {
            Entry::Occupied(mut e) => Some(e.insert(row)),
            Entry::Vacant(e) => {
                e.insert(row);
                None
            }
        };
        self.revision.store(version, Ordering::Relaxed);
        drop(map);
        drop(replaced);
        Ok(true)
    }

    pub fn remove(&self, key: &[u8], version: Option<u64>) -> bool {
        let mut map = self.map.write().unwrap_or_else(|e| e.into_inner());
        if version.is_some_and(|v| map.get(key).is_none_or(|r| r.version != v)) {
            return false;
        }
        let Some((owned_key, row)) = map.remove_entry(key) else {
            return false;
        };
        let freed = owned_key.len() + row.bytes.len();
        self.used_bytes.fetch_sub(freed, Ordering::Release);
        self.size.fetch_sub(1, Ordering::Release);
        drop(map);
        drop(owned_key);
        drop(row);
        true
    }

    pub fn update_counter(&self, key: &[u8], delta: i64) -> Result<i64, Error> {
        let mut map = self.map.write().unwrap_or_else(|e| e.into_inner());
        let row = map.get_mut(key).ok_or(Error::InvalidCounter)?;
        let next = row.counter()?.checked_add(delta).ok_or(Error::Overflow)?;
        let version = self.next_version()?;
        row.version = version;
        self.revision.store(version, Ordering::Relaxed);
        if let Some(buf) = Arc::get_mut(&mut row.bytes) { buf.copy_from_slice(&next.to_be_bytes()); } else { row.bytes = Arc::from(next.to_be_bytes().as_slice()); }
        Ok(next)
    }

    pub fn clear(&self) -> usize {
        let old = {
            let mut map = self.map.write().unwrap_or_else(|e| e.into_inner());
            let old = std::mem::take(&mut *map);
            self.size.store(0, Ordering::Release);
            self.used_bytes.store(0, Ordering::Release);
            old
        };
        let count = old.len();
        drop(old);
        count
    }

    pub fn first(&self) -> Option<(Box<[u8]>, Row)> {
        let map = self.map.read().unwrap_or_else(|e| e.into_inner());
        map.first_key_value().map(|(k, v)| (k.clone(), v.clone()))
    }

    pub fn last(&self) -> Option<(Box<[u8]>, Row)> {
        let map = self.map.read().unwrap_or_else(|e| e.into_inner());
        map.last_key_value().map(|(k, v)| (k.clone(), v.clone()))
    }

    /// Return the smallest key strictly greater than `key`.
    pub fn next(&self, key: &[u8]) -> Option<(Box<[u8]>, Row)> {
        let map = self.map.read().unwrap_or_else(|e| e.into_inner());
        map.range::<[u8], _>((Bound::Excluded(key), Bound::Unbounded))
            .next()
            .map(|(k, v)| (k.clone(), v.clone()))
    }

    /// Return the largest key strictly less than `key`.
    pub fn prev(&self, key: &[u8]) -> Option<(Box<[u8]>, Row)> {
        let map = self.map.read().unwrap_or_else(|e| e.into_inner());
        map.range::<[u8], _>((Bound::Unbounded, Bound::Excluded(key)))
            .next_back()
            .map(|(k, v)| (k.clone(), v.clone()))
    }

    /// Return up to `limit` entries with `start <= key <= end` (inclusive),
    /// bounded by `max_bytes` total payload.
    pub fn range(
        &self,
        start: &[u8],
        end: &[u8],
        limit: usize,
        max_bytes: usize,
    ) -> Result<Vec<KeyedRow>, Error> {
        if start > end || limit == 0 {
            return Ok(Vec::new());
        }
        let map = self.map.read().unwrap_or_else(|e| e.into_inner());
        let mut out = Vec::new();
        let mut remaining = max_bytes;
        for (k, v) in map.range::<[u8], _>((Bound::Included(start), Bound::Included(end))) {
            if out.len() >= limit {
                break;
            }
            let entry_bytes = k.len() + v.bytes.len();
            remaining = remaining.checked_sub(entry_bytes).ok_or(Error::ByteLimit)?;
            out.push((k.clone(), v.clone()));
        }
        Ok(out)
    }

    /// Return up to `limit` entries whose keys start with `prefix`, bounded by
    /// `max_bytes` total payload.
    pub fn prefix(
        &self,
        prefix: &[u8],
        limit: usize,
        max_bytes: usize,
    ) -> Result<Vec<KeyedRow>, Error> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let map = self.map.read().unwrap_or_else(|e| e.into_inner());
        let mut out = Vec::new();
        let mut remaining = max_bytes;
        for (k, v) in map.range::<[u8], _>((Bound::Included(prefix), Bound::Unbounded)) {
            if !k.starts_with(prefix) || out.len() >= limit {
                break;
            }
            let entry_bytes = k.len() + v.bytes.len();
            remaining = remaining.checked_sub(entry_bytes).ok_or(Error::ByteLimit)?;
            out.push((k.clone(), v.clone()));
        }
        Ok(out)
    }

    /// Delete all entries with `start <= key <= end` (inclusive), dropping
    /// removed entries outside the write lock. Returns removed count.
    pub fn remove_range(&self, start: &[u8], end: &[u8]) -> usize {
        if start > end {
            return 0;
        }
        let removed: Vec<(Box<[u8]>, Row)> = {
            let mut map = self.map.write().unwrap_or_else(|e| e.into_inner());
            let keys: Vec<Box<[u8]>> = map
                .range::<[u8], _>((Bound::Included(start), Bound::Included(end)))
                .map(|(k, _)| k.clone())
                .collect();
            let mut removed = Vec::with_capacity(keys.len());
            let mut freed_bytes = 0usize;
            for k in keys {
                if let Some((owned_k, row)) = map.remove_entry(&k) {
                    freed_bytes += owned_k.len() + row.bytes.len();
                    removed.push((owned_k, row));
                }
            }
            if !removed.is_empty() {
                self.size.fetch_sub(removed.len(), Ordering::Release);
                self.used_bytes.fetch_sub(freed_bytes, Ordering::Release);
            }
            removed
        };
        let count = removed.len();
        drop(removed);
        count
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn b(s: &[u8]) -> Box<[u8]> {
        s.into()
    }

    #[test]
    fn ordered_navigation_range_prefix_and_remove_range() {
        let t = OrderedSetTable::new(16, 1024);
        for (k, v) in [
            (&b"user:02"[..], &b"bob"[..]),
            (&b"user:01"[..], &b"alice"[..]),
            (&b"user:03"[..], &b"carol"[..]),
            (&b"item:01"[..], &b"sword"[..]),
        ] {
            assert!(t.put(b(k), b(v), Condition::Absent).unwrap());
        }
        assert_eq!(t.len(), 4);
        assert_eq!(t.first().unwrap().0.as_ref(), b"item:01");
        assert_eq!(t.last().unwrap().0.as_ref(), b"user:03");
        assert_eq!(t.next(b"item:01").unwrap().0.as_ref(), b"user:01");
        assert_eq!(t.prev(b"user:02").unwrap().0.as_ref(), b"user:01");
        assert!(t.prev(b"item:01").is_none());
        assert!(t.next(b"user:03").is_none());

        let users = t.prefix(b"user:", 10, 4096).unwrap();
        let keys: Vec<&[u8]> = users.iter().map(|(k, _)| k.as_ref()).collect();
        assert_eq!(keys, vec![&b"user:01"[..], &b"user:02"[..], &b"user:03"[..]]);

        let slice = t.range(b"user:01", b"user:02", 10, 4096).unwrap();
        assert_eq!(slice.len(), 2);

        assert_eq!(t.remove_range(b"user:01", b"user:02"), 2);
        assert_eq!(t.len(), 2);
        assert_eq!(t.clear(), 2);
        assert_eq!(t.len(), 0);
        assert_eq!(t.used_bytes(), 0);
    }

    #[test]
    fn ordered_set_cas_and_counters() {
        let t = OrderedSetTable::new(4, 256);
        assert!(t.put(b(b"k"), b(b"v1"), Condition::Absent).unwrap());
        let r1 = t.get(b"k").unwrap();
        assert!(!t.put(b(b"k"), b(b"v2"), Condition::Version(r1.version + 1)).unwrap());
        assert!(t.put(b(b"k"), b(b"v2"), Condition::Version(r1.version)).unwrap());

        assert!(t.put(b(b"c"), Box::new(10i64.to_be_bytes()), Condition::Absent).unwrap());
        assert_eq!(t.update_counter(b"c", 5).unwrap(), 15);
        assert_eq!(t.get(b"c").unwrap().counter().unwrap(), 15);
    }
}
