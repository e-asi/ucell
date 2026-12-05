//! Ordered byte snapshots with lexicographic range partitions.
use super::{
    read, write, AlignedShard, ChunkedQuota, ShardLease, ShardLive, BYTE_LEASE_CHUNK,
    ROW_LEASE_CHUNK,
};
use crate::small_bytes::SmallBytes;
use crate::snapshots::{Condition, Error, KeyedRow, Row};
use std::collections::BTreeMap;
use std::ops::Bound;
use std::sync::{
    atomic::{AtomicU64, Ordering},
    RwLock,
};

type Tree = BTreeMap<SmallBytes, Row>;
// A split is structural, and infrequent. Small tables keep a single tree.
const SPLIT_ROWS: usize = 2048;

struct PartitionTree {
    tree: Tree,
    payload_bytes: usize,
    row_lease: ShardLease,
    byte_lease: ShardLease,
}

impl PartitionTree {
    fn new(tree: Tree, payload_bytes: usize) -> Self {
        Self {
            tree,
            payload_bytes,
            row_lease: ShardLease::default(),
            byte_lease: ShardLease::default(),
        }
    }
}

struct Partition {
    // Inclusive lower bound. The first partition starts at the empty key.
    lower: SmallBytes,
    state: AlignedShard<PartitionTree>,
    live: ShardLive,
}

impl Partition {
    fn new(lower: SmallBytes, tree: Tree, payload_bytes: usize) -> Self {
        let mut live = ShardLive::new();
        *live.rows.get_mut() = tree.len();
        *live.bytes.get_mut() = payload_bytes;
        Self {
            lower,
            state: AlignedShard(RwLock::new(PartitionTree::new(tree, payload_bytes))),
            live,
        }
    }
}

fn empty_index() -> Vec<Partition> {
    vec![Partition::new(SmallBytes::new(), Tree::new(), 0)]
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
        if index.get(i).is_some_and(|p| p.lower.as_slice() <= key)
            && index.get(i + 1).is_none_or(|p| key < p.lower.as_slice())
        {
            return i;
        }
        let i = index.partition_point(|p| p.lower.as_slice() <= key) - 1;
        last.set(i);
        i
    })
}

/// Ordered snapshots with lock-free table-wide quotas and monotonic CAS revisions.
/// Point operations hold the directory read lock and one partition lock.
/// Structural changes take the directory write lock, then adjust accounting.
pub struct OrderedSetTable {
    index: AlignedShard<Vec<Partition>>,
    row_quota: ChunkedQuota,
    byte_quota: ChunkedQuota,
    max_entries: usize,
    max_bytes: usize,
    revision: AtomicU64,
}

impl OrderedSetTable {
    pub fn new(max_entries: usize, max_bytes: usize) -> Self {
        Self {
            index: AlignedShard(RwLock::new(empty_index())),
            row_quota: ChunkedQuota::new(max_entries, 16, ROW_LEASE_CHUNK),
            byte_quota: ChunkedQuota::new(max_bytes, 16, BYTE_LEASE_CHUNK),
            max_entries,
            max_bytes,
            revision: AtomicU64::new(0),
        }
    }
    pub fn limits(&self) -> (usize, usize) {
        (self.max_entries, self.max_bytes)
    }
    pub fn len(&self) -> usize {
        read(&self.index.0)
            .iter()
            .map(|p| p.live.rows.load(Ordering::Acquire))
            .sum()
    }
    /// The cursor addresses a partition and a position in that partition.
    pub fn preview(&self,cursor:u64,limit:usize)->Option<(Option<u64>,Vec<crate::snapshots::RowPreview>)>{
        let index=self.index.0.try_read().ok()?;let start=(cursor>>32) as usize;
        let mut offset=cursor as u32 as usize;let limit=limit.clamp(1,64);let mut rows=Vec::with_capacity(limit);
        for (i,partition) in index.iter().enumerate().skip(start){
            // Empty partitions may survive large delete bursts. Bound work even on an empty page.
            if i-start>=limit*2{return Some((Some((i as u64)<<32),rows));}
            let pt=partition.state.0.try_read().ok()?;
            for (key,row) in pt.tree.iter().skip(offset){
                if rows.len()==limit{return Some((Some(((i as u64)<<32)|offset as u64),rows));}
                rows.push(crate::snapshots::RowPreview::from_slices(key,&row.bytes));offset+=1;
            }
            offset=0;
        }
        Some((None,rows))
    }
    pub fn try_usage(&self) -> Option<(usize,usize)> {
        let index = self.index.0.try_read().ok()?;
        let mut rows = 0usize;
        let mut bytes = 0usize;
        for p in index.iter() {
            rows += p.live.rows.load(Ordering::Acquire);
            bytes += p.live.bytes.load(Ordering::Acquire);
        }
        Some((rows, bytes))
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    pub fn used_bytes(&self) -> usize {
        read(&self.index.0)
            .iter()
            .map(|p| p.live.bytes.load(Ordering::Acquire))
            .sum()
    }
    pub fn reclamation_size(&mut self) -> (usize, usize) {
        let idx = self.index.0.get_mut().unwrap_or_else(|e| e.into_inner());
        let rows = idx.iter_mut().map(|p| *p.live.rows.get_mut()).sum();
        let bytes = idx.iter_mut().map(|p| *p.live.bytes.get_mut()).sum();
        (rows, bytes)
    }

    fn next_version(&self) -> Result<u64, Error> {
        self.revision
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
            .map(|n| n + 1)
            .map_err(|_| Error::VersionExhausted)
    }

    fn reclaim_leases(&self) {
        let idx = read(&self.index.0);
        for p in idx.iter() {
            let mut pt = write(&p.state.0);
            self.row_quota.flush(&mut pt.row_lease);
            self.byte_quota.flush(&mut pt.byte_lease);
        }
    }

    pub fn get(&self, key: &[u8]) -> Option<Row> {
        let idx = read(&self.index.0);
        let pt = read(&idx[partition(&idx, key)].state.0);
        pt.tree.get(key).cloned()
    }
    pub fn put(
        &self,
        key: Box<[u8]>,
        bytes: Box<[u8]>,
        condition: Condition,
    ) -> Result<bool, Error> {
        self.put_bytes(std::borrow::Cow::Owned(key.into_vec()), &bytes, condition)
    }

    pub fn put_bytes(
        &self,
        key: std::borrow::Cow<'_, [u8]>,
        bytes: &[u8],
        condition: Condition,
    ) -> Result<bool, Error> {
        if bytes.len() > self.max_bytes {
            return Err(Error::ByteLimit);
        }
        let mut owned_key = Some(key);
        for attempt in 0..3 {
            let greedy = attempt == 0;
            let idx = read(&self.index.0);
            let page = &idx[partition(&idx, owned_key.as_deref().unwrap())];
            let mut pt_guard = write(&page.state.0);
            let PartitionTree {
                tree,
                payload_bytes,
                row_lease,
                byte_lease,
            } = &mut *pt_guard;
            let key_ref = owned_key.as_deref().unwrap();
            if let Some(row) = tree.get_mut(key_ref) {
                match condition {
                    Condition::Absent => return Ok(false),
                    Condition::Version(v) if row.version != v => return Ok(false),
                    _ => {}
                }
                let old_len = row.bytes.len();
                let new_len = bytes.len();
                if new_len > old_len {
                    let delta = new_len - old_len;
                    if delta > self.max_bytes {
                        return Err(Error::ByteLimit);
                    }
                    let version = self.next_version()?;
                    if self.byte_quota.try_take(byte_lease, delta, greedy).is_err() {
                        drop(pt_guard);
                        drop(idx);
                        if attempt < 2 {
                            self.reclaim_leases();
                            continue;
                        }
                        return Err(Error::ByteLimit);
                    }
                    row.version = version;
                    let retired = Some(std::mem::replace(&mut row.bytes, SmallBytes::from_slice(bytes)));
                    *payload_bytes += delta;
                    page.live.bytes.store(*payload_bytes, Ordering::Release);
                    drop(pt_guard);
                    drop(idx);
                    drop(retired);
                    return Ok(true);
                } else {
                    let version = self.next_version()?;
                    self.byte_quota.release(byte_lease, old_len - new_len);
                    row.version = version;
                    let retired = if old_len == new_len && row.bytes.try_overwrite_in_place(bytes) {
                        None
                    } else {
                        Some(std::mem::replace(&mut row.bytes, SmallBytes::from_slice(bytes)))
                    };
                    *payload_bytes -= old_len - new_len;
                    page.live.bytes.store(*payload_bytes, Ordering::Release);
                    drop(pt_guard);
                    drop(idx);
                    drop(retired);
                    return Ok(true);
                }
            }
            if matches!(condition, Condition::Version(_)) {
                return Ok(false);
            }
            let added = bytes
                .len()
                .checked_add(key_ref.len())
                .ok_or(Error::ByteLimit)?;
            if added > self.max_bytes {
                return Err(Error::ByteLimit);
            }
            let version = self.next_version()?;
            if self.row_quota.try_take(row_lease, 1, greedy).is_err() {
                drop(pt_guard);
                drop(idx);
                if attempt < 2 {
                    self.reclaim_leases();
                    continue;
                }
                return Err(Error::Full);
            }
            if self.byte_quota.try_take(byte_lease, added, greedy).is_err() {
                self.row_quota.release(row_lease, 1);
                drop(pt_guard);
                drop(idx);
                if attempt < 2 {
                    self.reclaim_leases();
                    continue;
                }
                return Err(Error::ByteLimit);
            }
            let row = Row {
                version,
                bytes: SmallBytes::from_slice(bytes),
            };
            tree.insert(SmallBytes::from_cow(owned_key.take().unwrap()), row);
            *payload_bytes += added;
            page.live.rows.store(tree.len(), Ordering::Release);
            page.live.bytes.store(*payload_bytes, Ordering::Release);
            let split = (tree.len() > SPLIT_ROWS).then(|| page.lower.clone());
            drop(pt_guard);
            drop(idx);
            if let Some(lower) = split {
                self.split(&lower);
            }
            return Ok(true);
        }
        unreachable!()
    }
    fn split(&self, lower: &[u8]) {
        let mut idx = write(&self.index.0);
        let i = partition(&idx, lower);
        let pt = idx[i].state.0.get_mut().unwrap_or_else(|e| e.into_inner());
        if pt.tree.len() <= SPLIT_ROWS {
            return;
        }
        let pivot = pt.tree.keys().nth(pt.tree.len() / 2).unwrap().clone();
        let right = pt.tree.split_off(pivot.as_slice());
        let right_bytes: usize = right.iter().map(|(k, v)| k.len() + v.bytes.len()).sum();
        pt.payload_bytes -= right_bytes;
        let left_rows = pt.tree.len();
        let left_bytes = pt.payload_bytes;
        idx[i].live.rows.store(left_rows, Ordering::Release);
        idx[i].live.bytes.store(left_bytes, Ordering::Release);
        idx.insert(i + 1, Partition::new(pivot, right, right_bytes));
    }

    pub fn remove(&self, key: &[u8], version: Option<u64>) -> bool {
        let idx = read(&self.index.0);
        let i = partition(&idx, key);
        let page = &idx[i];
        let mut pt = write(&page.state.0);
        if version.is_some_and(|v| pt.tree.get(key).is_none_or(|r| r.version != v)) {
            return false;
        }
        let Some(removed) = pt.tree.remove_entry(key) else {
            return false;
        };
        let bytes = removed.0.len() + removed.1.bytes.len();
        pt.payload_bytes -= bytes;
        let live_rows = pt.tree.len();
        let live_bytes = pt.payload_bytes;
        self.row_quota.release(&mut pt.row_lease, 1);
        self.byte_quota.release(&mut pt.byte_lease, bytes);
        page.live.rows.store(live_rows, Ordering::Release);
        page.live.bytes.store(live_bytes, Ordering::Release);
        let prune = i != 0 && pt.tree.is_empty();
        drop(pt);
        drop(idx);
        drop(removed);
        if prune {
            let mut idx = write(&self.index.0);
            let i = partition(&idx, key);
            if i != 0
                && idx[i]
                    .state
                    .0
                    .get_mut()
                    .unwrap_or_else(|e| e.into_inner())
                    .tree
                    .is_empty()
            {
                let mut dead = idx.remove(i);
                let pt = dead.state.0.get_mut().unwrap_or_else(|e| e.into_inner());
                self.row_quota.flush(&mut pt.row_lease);
                self.byte_quota.flush(&mut pt.byte_lease);
                if idx.len() <= 256 && idx.capacity() > 1024 {
                    idx.shrink_to_fit();
                }
            }
        }
        true
    }
    pub fn update_counter(&self, key: &[u8], delta: i64) -> Result<i64, Error> {
        let idx = read(&self.index.0);
        let mut pt = write(&idx[partition(&idx, key)].state.0);
        let row = pt.tree.get_mut(key).ok_or(Error::InvalidCounter)?;
        let next = row.counter()?.checked_add(delta).ok_or(Error::Overflow)?;
        row.version = self.next_version()?;
        let encoded = next.to_be_bytes();
        if !row.bytes.try_overwrite_in_place(&encoded) {
            row.bytes = SmallBytes::from_slice(&encoded);
        }
        Ok(next)
    }
    pub fn clear(&self) -> usize {
        self.clear_detached().0
    }
    pub fn clear_detached(&self) -> (usize, Vec<Box<dyn std::any::Any + Send>>) {
        let mut idx = write(&self.index.0);
        let mut old = std::mem::replace(&mut *idx, empty_index());
        let mut rows = 0usize;
        for p in &mut old {
            let pt = p.state.0.get_mut().unwrap_or_else(|e| e.into_inner());
            rows += pt.tree.len();
        }
        self.row_quota.reset();
        self.byte_quota.reset();
        if rows == 0 {
            return (0, Vec::new());
        }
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
            pair.map(|(k, v)| (k.to_boxed(), v.clone()))
        }
        let start = |idx: &[Partition]| {
            key.map_or(if reverse { idx.len() - 1 } else { 0 }, |k| {
                partition(idx, k)
            })
        };
        {
            let idx = read(&self.index.0);
            let i = start(&idx);
            let found = candidate(&read(&idx[i].state.0).tree, key, reverse);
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
            let tree = &idx[i].state.0.get_mut().unwrap_or_else(|e| e.into_inner()).tree;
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
            let pt = read(&p.state.0);
            for (k, v) in pt.tree.range::<[u8], _>((
                Bound::Included(start),
                end.map_or(Bound::Unbounded, Bound::Included),
            )) {
                if prefix.is_some_and(|pre| !k.starts_with(pre)) {
                    return Ok(out);
                }
                remaining = remaining
                    .checked_sub(k.len() + v.bytes.len())
                    .ok_or(Error::ByteLimit)?;
                out.push((k.to_boxed(), v.clone()));
                if out.len() == limit {
                    return Ok(out);
                }
            }
            held.push(pt);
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
        for p in &mut idx[begin..=last] {
            let pt = p.state.0.get_mut().unwrap_or_else(|e| e.into_inner());
            let prev_len = pt.tree.len();
            let mut p_bytes = 0usize;
            removed.extend(pt.tree.extract_if(
                SmallBytes::from_slice(start)..=SmallBytes::from_slice(end),
                |k, v| {
                    p_bytes += k.len() + v.bytes.len();
                    true
                },
            ));
            let p_removed = prev_len - pt.tree.len();
            if p_removed != 0 {
                pt.payload_bytes -= p_bytes;
                self.row_quota.release(&mut pt.row_lease, p_removed);
                self.byte_quota.release(&mut pt.byte_lease, p_bytes);
                p.live.rows.store(pt.tree.len(), Ordering::Release);
                p.live.bytes.store(pt.payload_bytes, Ordering::Release);
            }
        }
        let n = removed.len();
        if n != 0 {
            for mut dead in idx.extract_if(begin.max(1)..last + 1, |p| {
                p.state
                    .0
                    .get_mut()
                    .unwrap_or_else(|e| e.into_inner())
                    .tree
                    .is_empty()
            }) {
                let pt = dead.state.0.get_mut().unwrap_or_else(|e| e.into_inner());
                self.row_quota.flush(&mut pt.row_lease);
                self.byte_quota.flush(&mut pt.byte_lease);
            }
            if idx.len() <= 256 && idx.capacity() > 1024 {
                idx.shrink_to_fit();
            }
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
                            .put_bytes(std::borrow::Cow::Borrowed(&key(i)), &key(i), Condition::Absent)
                            .unwrap();
                    }
                });
            }
        });
        assert_eq!((table.len(), table.used_bytes()), (count, count * 16));
        let pivot = read(&table.index.0)[1].lower.to_boxed();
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
