//! Ordered byte snapshots with lexicographic range partitions.
use super::{read, write, AlignedShard};
use crate::snapshots::{Condition, Error, KeyedRow, Row};
use std::collections::{btree_map::Entry, BTreeMap};
use std::ops::Bound;
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc, Mutex, RwLock,
};

type Tree = BTreeMap<Box<[u8]>, Row>;
// A split is structural, and infrequent. Small tables keep a single tree.
const SPLIT_ROWS: usize = 2048;

struct Partition {
    // Inclusive lower bound. The first partition starts at the empty key.
    lower: Box<[u8]>,
    tree: AlignedShard<Tree>,
}

impl Partition {
    fn new(lower: Box<[u8]>, tree: Tree) -> Self {
        Self {
            lower,
            tree: AlignedShard(RwLock::new(tree)),
        }
    }
}

fn empty_index() -> Vec<Partition> {
    vec![Partition::new(Box::default(), Tree::new())]
}

fn partition(index: &[Partition], key: &[u8]) -> usize {
    if index.len() == 1 {
        return 0;
    }
    // Ordered walks, adjacent writes and hot keys often revisit one range.
    // Cache only an index. Check both bounds under the current directory guard
    // so splits, removal, clear and switching tables cannot stale the lookup.
    thread_local! { static LAST: std::cell::Cell<usize> = const { std::cell::Cell::new(0) }; }
    LAST.with(|last| {
        let i = last.get();
        if index.get(i).is_some_and(|p| p.lower.as_ref() <= key)
            && index.get(i + 1).is_none_or(|p| key < p.lower.as_ref())
        {
            return i;
        }
        let i = index.partition_point(|p| p.lower.as_ref() <= key) - 1;
        last.set(i);
        i
    })
}

#[derive(Default)]
struct Usage {
    rows: usize,
    bytes: usize,
}

/// Ordered snapshots with table-wide quotas and monotonic CAS revisions.
/// Point operations hold the directory read lock and one partition lock.
/// Structural changes take the directory write lock, then adjust accounting.
pub struct OrderedSetTable {
    index: AlignedShard<Vec<Partition>>,
    usage: Mutex<Usage>,
    max_entries: usize,
    max_bytes: usize,
    revision: AtomicU64,
}

impl OrderedSetTable {
    pub fn new(max_entries: usize, max_bytes: usize) -> Self {
        Self {
            index: AlignedShard(RwLock::new(empty_index())),
            usage: Mutex::default(),
            max_entries,
            max_bytes,
            revision: AtomicU64::new(0),
        }
    }
    pub fn limits(&self) -> (usize, usize) {
        (self.max_entries, self.max_bytes)
    }
    fn usage(&self) -> std::sync::MutexGuard<'_, Usage> {
        self.usage.lock().unwrap_or_else(|e| e.into_inner())
    }
    pub fn len(&self) -> usize {
        self.usage().rows
    }
    /// The cursor addresses a partition and a position in that partition.
    pub fn preview(&self,cursor:u64,limit:usize)->Option<(Option<u64>,Vec<crate::snapshots::RowPreview>)>{
        let index=self.index.0.try_read().ok()?;let start=(cursor>>32) as usize;
        let mut offset=cursor as u32 as usize;let limit=limit.clamp(1,64);let mut rows=Vec::with_capacity(limit);
        for (i,partition) in index.iter().enumerate().skip(start){
            // Empty partitions may survive large delete bursts. Bound work even on an empty page.
            if i-start>=limit*2{return Some((Some((i as u64)<<32),rows));}
            let tree=partition.tree.0.try_read().ok()?;
            for (key,row) in tree.iter().skip(offset){
                if rows.len()==limit{return Some((Some(((i as u64)<<32)|offset as u64),rows));}
                rows.push(crate::snapshots::RowPreview::from_slices(key,&row.bytes));offset+=1;
            }
            offset=0;
        }
        Some((None,rows))
    }
    pub fn try_usage(&self) -> Option<(usize,usize)> {
        let usage=self.usage.try_lock().ok()?;
        Some((usage.rows,usage.bytes))
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    pub fn used_bytes(&self) -> usize {
        self.usage().bytes
    }
    pub fn reclamation_size(&mut self) -> (usize, usize) {
        let u = self.usage.get_mut().unwrap_or_else(|e| e.into_inner());
        (u.rows, u.bytes)
    }

    fn next_version(&self) -> Result<u64, Error> {
        self.revision
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
            .map(|n| n + 1)
            .map_err(|_| Error::VersionExhausted)
    }
    // Check both quotas before publishing either one. Equal-size replacements
    // do not touch the shared accounting lock.
    fn admit(&self, key: usize, old: Option<usize>, new: usize) -> Result<u64, Error> {
        if old == Some(new) {
            return self.next_version();
        }
        let mut u = self.usage();
        if old.is_none() && u.rows == self.max_entries {
            return Err(Error::Full);
        }
        let bytes = (u.bytes - old.unwrap_or(0))
            .checked_add(new)
            .and_then(|b| b.checked_add(if old.is_none() { key } else { 0 }))
            .filter(|&b| b <= self.max_bytes)
            .ok_or(Error::ByteLimit)?;
        let v = self.next_version()?;
        u.bytes = bytes;
        u.rows += usize::from(old.is_none());
        Ok(v)
    }

    pub fn get(&self, key: &[u8]) -> Option<Row> {
        let idx = read(&self.index.0);
        let tree = read(&idx[partition(&idx, key)].tree.0);
        tree.get(key).cloned()
    }
    pub fn put(
        &self,
        key: Box<[u8]>,
        bytes: Box<[u8]>,
        condition: Condition,
    ) -> Result<bool, Error> {
        let idx = read(&self.index.0);
        let page = &idx[partition(&idx, &key)];
        let mut tree = write(&page.tree.0);
        let mut slot = tree.entry(key);
        let old = match &slot {
            Entry::Occupied(e) => Some(e.get()),
            Entry::Vacant(_) => None,
        };
        match condition {
            Condition::Absent if old.is_some() => return Ok(false),
            Condition::Version(v) if old.map(|r| r.version) != Some(v) => return Ok(false),
            _ => {}
        }
        let version = self.admit(slot.key().len(), old.map(|r| r.bytes.len()), bytes.len())?;
        if let Entry::Occupied(e) = &mut slot {
            let row = e.get_mut();
            if row.bytes.len() == bytes.len() {
                if let Some(dest) = Arc::get_mut(&mut row.bytes) {
                    dest.copy_from_slice(&bytes);
                    row.version = version;
                    return Ok(true);
                }
            }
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
        let split = (replaced.is_none() && tree.len() > SPLIT_ROWS).then(|| page.lower.clone());
        drop(tree);
        drop(idx);
        drop(replaced);
        if let Some(lower) = split {
            self.split(&lower);
        }
        Ok(true)
    }
    fn split(&self, lower: &[u8]) {
        let mut idx = write(&self.index.0);
        let i = partition(&idx, lower);
        let tree = idx[i].tree.0.get_mut().unwrap_or_else(|e| e.into_inner());
        if tree.len() <= SPLIT_ROWS {
            return;
        }
        let pivot = tree.keys().nth(tree.len() / 2).unwrap().clone();
        let right = tree.split_off(&pivot);
        idx.insert(i + 1, Partition::new(pivot, right));
    }

    pub fn remove(&self, key: &[u8], version: Option<u64>) -> bool {
        let idx = read(&self.index.0);
        let i = partition(&idx, key);
        let mut tree = write(&idx[i].tree.0);
        if version.is_some_and(|v| tree.get(key).is_none_or(|r| r.version != v)) {
            return false;
        }
        let Some(removed) = tree.remove_entry(key) else {
            return false;
        };
        {
            let mut u = self.usage();
            u.rows -= 1;
            u.bytes -= removed.0.len() + removed.1.bytes.len();
        }
        let prune = i != 0 && tree.is_empty();
        drop(tree);
        drop(idx);
        if prune {
            let mut idx = write(&self.index.0);
            let i = partition(&idx, key);
            if i != 0
                && idx[i]
                    .tree
                    .0
                    .get_mut()
                    .unwrap_or_else(|e| e.into_inner())
                    .is_empty()
            {
                idx.remove(i);
                if idx.len() <= 256 && idx.capacity() > 1024 {
                    idx.shrink_to_fit();
                }
            }
        }
        true
    }
    pub fn update_counter(&self, key: &[u8], delta: i64) -> Result<i64, Error> {
        let idx = read(&self.index.0);
        let mut tree = write(&idx[partition(&idx, key)].tree.0);
        let row = tree.get_mut(key).ok_or(Error::InvalidCounter)?;
        let next = row.counter()?.checked_add(delta).ok_or(Error::Overflow)?;
        row.version = self.next_version()?;
        if let Some(buf) = Arc::get_mut(&mut row.bytes) {
            buf.copy_from_slice(&next.to_be_bytes());
        } else {
            row.bytes = Arc::from(next.to_be_bytes().as_slice());
        }
        Ok(next)
    }
    pub fn clear(&self) -> usize {
        self.clear_detached().0
    }
    pub fn clear_detached(&self) -> (usize, Vec<Box<dyn std::any::Any + Send>>) {
        let mut idx = write(&self.index.0);
        let rows = std::mem::take(&mut *self.usage()).rows;
        if rows == 0 {
            return (0, Vec::new());
        }
        let old = std::mem::replace(&mut *idx, empty_index());
        (rows, vec![Box::new(old)])
    }

    pub fn first(&self) -> Option<KeyedRow> {
        self.neighbor(None, false)
    }
    pub fn last(&self) -> Option<KeyedRow> {
        self.neighbor(None, true)
    }
    pub fn next(&self, key: &[u8]) -> Option<KeyedRow> {
        self.neighbor(Some(key), false)
    }
    pub fn prev(&self, key: &[u8]) -> Option<KeyedRow> {
        self.neighbor(Some(key), true)
    }

    fn neighbor(&self, key: Option<&[u8]>, reverse: bool) -> Option<KeyedRow> {
        fn candidate(tree: &Tree, key: Option<&[u8]>, reverse: bool) -> Option<KeyedRow> {
            let pair = match (key, reverse) {
                (Some(k), false) => tree
                    .range::<[u8], _>((Bound::Excluded(k), Bound::Unbounded))
                    .next(),
                (Some(k), true) => tree
                    .range::<[u8], _>((Bound::Unbounded, Bound::Excluded(k)))
                    .next_back(),
                (None, false) => tree.first_key_value(),
                (None, true) => tree.last_key_value(),
            };
            pair.map(|(k, v)| (k.clone(), v.clone()))
        }
        let start = |idx: &[Partition]| {
            key.map_or(if reverse { idx.len() - 1 } else { 0 }, |k| {
                partition(idx, k)
            })
        };
        {
            let idx = read(&self.index.0);
            let i = start(&idx);
            let found = candidate(&read(&idx[i].tree.0), key, reverse);
            if found.is_some() || (reverse && i == 0) || (!reverse && i + 1 == idx.len()) {
                return found;
            }
        }
        // Recheck both sides of a boundary under one directory guard. Never take
        // a second partition lock in reverse order while an ascending scan holds one.
        let mut idx = write(&self.index.0);
        let mut i = start(&idx);
        let mut bound = key;
        loop {
            let tree = idx[i].tree.0.get_mut().unwrap_or_else(|e| e.into_inner());
            if let Some(row) = candidate(tree, bound, reverse) {
                return Some(row);
            }
            if reverse {
                i = i.checked_sub(1)?;
            } else {
                i += 1;
                if i == idx.len() {
                    return None;
                }
            }
            bound = None;
        }
    }

    /// Collect rows in the inclusive interval within both reply limits.
    pub fn range(
        &self,
        start: &[u8],
        end: &[u8],
        limit: usize,
        max_bytes: usize,
    ) -> Result<Vec<KeyedRow>, Error> {
        if start > end {
            return Ok(Vec::new());
        }
        self.scan(start, Some(end), None, limit, max_bytes)
    }
    /// Collect consecutive rows whose keys start with the supplied prefix.
    pub fn prefix(
        &self,
        prefix: &[u8],
        limit: usize,
        max_bytes: usize,
    ) -> Result<Vec<KeyedRow>, Error> {
        self.scan(prefix, None, Some(prefix), limit, max_bytes)
    }
    fn scan(
        &self,
        start: &[u8],
        end: Option<&[u8]>,
        prefix: Option<&[u8]>,
        limit: usize,
        mut remaining: usize,
    ) -> Result<Vec<KeyedRow>, Error> {
        let mut out = Vec::new();
        if limit == 0 {
            return Ok(out);
        }
        let idx = read(&self.index.0);
        let begin = partition(&idx, start);
        let last = end.map_or(idx.len() - 1, |key| partition(&idx, key));
        let mut held = Vec::new();
        for p in &idx[begin..=last] {
            let tree = read(&p.tree.0);
            for (k, v) in tree.range::<[u8], _>((
                Bound::Included(start),
                end.map_or(Bound::Unbounded, Bound::Included),
            )) {
                if prefix.is_some_and(|pre| !k.starts_with(pre)) {
                    return Ok(out);
                }
                remaining = remaining
                    .checked_sub(k.len() + v.bytes.len())
                    .ok_or(Error::ByteLimit)?;
                out.push((k.clone(), v.clone()));
                if out.len() == limit {
                    return Ok(out);
                }
            }
            held.push(tree);
        }
        Ok(out)
    }

    /// Remove an inclusive interval atomically and drop the detached rows off-lock.
    pub fn remove_range(&self, start: &[u8], end: &[u8]) -> usize {
        if start > end {
            return 0;
        }
        let mut idx = write(&self.index.0);
        let begin = partition(&idx, start);
        let last = partition(&idx, end);
        let mut removed = Vec::new();
        let mut bytes = 0;
        for p in &mut idx[begin..=last] {
            let tree = p.tree.0.get_mut().unwrap_or_else(|e| e.into_inner());
            removed.extend(tree.extract_if(
                Box::<[u8]>::from(start)..=Box::<[u8]>::from(end),
                |k, v| {
                    bytes += k.len() + v.bytes.len();
                    true
                },
            ));
        }
        let n = removed.len();
        if n != 0 {
            idx.extract_if(begin.max(1)..last + 1, |p| {
                p.tree
                    .0
                    .get_mut()
                    .unwrap_or_else(|e| e.into_inner())
                    .is_empty()
            })
            .for_each(drop);
            if idx.len() <= 256 && idx.capacity() > 1024 {
                idx.shrink_to_fit();
            }
            let mut u = self.usage();
            u.rows -= n;
            u.bytes -= bytes;
        }
        drop(idx);
        drop(removed);
        n
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn b(s: &[u8]) -> Box<[u8]> {
        s.into()
    }

    #[test]
    fn ordered_partitions_preserve_snapshots_cas_and_range_boundaries() {
        let count = SPLIT_ROWS * 4 + 3;
        let table = OrderedSetTable::new(count, count * 16);
        let key = |i: usize| (i as u64).to_be_bytes();
        std::thread::scope(|scope| {
            for worker in 0..8 {
                let table = &table;
                scope.spawn(move || {
                    for i in (worker..count).step_by(8) {
                        table
                            .put(Box::new(key(i)), Box::new(key(i)), Condition::Absent)
                            .unwrap();
                    }
                });
            }
        });
        assert_eq!((table.len(), table.used_bytes()), (count, count * 16));
        let pivot = read(&table.index.0)[1].lower.clone();
        let middle = u64::from_be_bytes((&*pivot).try_into().unwrap()) as usize;
        assert_eq!(table.prev(&pivot).unwrap().0.as_ref(), &key(middle - 1));
        assert_eq!(table.next(&key(middle - 1)).unwrap().0, pivot);
        let pinned = table.get(&pivot).unwrap();
        let from = key(middle - 1);
        let to = key(middle + 1);
        assert_eq!(
            table.range(&from, &to, 3, 47).unwrap_err(),
            Error::ByteLimit
        );
        let window = table.range(&from, &to, 3, 48).unwrap();
        assert_eq!(
            window.iter().map(|(k, _)| k.as_ref()).collect::<Vec<_>>(),
            [&from[..], &pivot[..], &to[..]]
        );
        assert_eq!(table.prefix(&[], count, count * 16).unwrap().len(), count);
        assert_eq!(table.remove_range(&from, &to), 3);
        assert_eq!(table.clear(), count - 3);
        table
            .put(pivot.clone(), Box::new([1; 8]), Condition::Absent)
            .unwrap();
        assert!(!table
            .put(pivot, Box::new([2; 8]), Condition::Version(pinned.version))
            .unwrap());
        assert_eq!(&*pinned.bytes, &key(middle));
    }

    #[test]
    fn concurrent_ordered_growth_never_overbooks_bytes() {
        let n = SPLIT_ROWS * 2;
        let table = OrderedSetTable::new(n + 1, n * 16 + 4);
        for i in 0..n {
            let key = (i as u64).to_be_bytes();
            table
                .put(Box::new(key), Box::new(key), Condition::Absent)
                .unwrap();
        }
        let barrier = std::sync::Barrier::new(8);
        std::thread::scope(|s| {
            let mut writers = Vec::new();
            for i in 0..8 {
                let (t, gate) = (&table, &barrier);
                writers.push(s.spawn(move || {
                    gate.wait();
                    t.put(
                        Box::new(((i * n / 8) as u64).to_be_bytes()),
                        Box::new([0; 12]),
                        Condition::Any,
                    )
                }));
            }
            let results: Vec<_> = writers.into_iter().map(|w| w.join().unwrap()).collect();
            assert_eq!(results.iter().filter(|r| **r == Ok(true)).count(), 1);
            assert_eq!(
                results
                    .iter()
                    .filter(|r| **r == Err(Error::ByteLimit))
                    .count(),
                7
            );
        });
        assert_eq!((table.len(), table.used_bytes()), (n, n * 16 + 4));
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
        assert_eq!(
            keys,
            vec![&b"user:01"[..], &b"user:02"[..], &b"user:03"[..]]
        );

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
        assert!(!t
            .put(b(b"k"), b(b"v2"), Condition::Version(r1.version + 1))
            .unwrap());
        assert!(t
            .put(b(b"k"), b(b"v2"), Condition::Version(r1.version))
            .unwrap());
        assert_eq!(&*r1.bytes, b"v1");

        assert!(t
            .put(b(b"c"), Box::new(10i64.to_be_bytes()), Condition::Absent)
            .unwrap());
        assert_eq!(t.update_counter(b"c", 5).unwrap(), 15);
        assert_eq!(t.get(b"c").unwrap().counter().unwrap(), 15);
    }
}
