//! `EtsOrderedSet`: unbounded, partitioned sorted B-tree-leaf table storing complete `RowEntry`
//! objects in native key order (supports scalar, bytes, Term, and composite tuple keys).
//!
//! - Leaf partitions store contiguous sorted `Vec<RowEntry>` (cache-friendly binary search,
//!   zero key duplication, zero reassembly on `lookup`).
//! - Single-partition fast path (`has_split == false`) avoids the partition-directory lock on
//!   small/medium tables; large tables split into bounded leaves (`PARTITION_MAX = 256`) with
//!   independent per-partition `RwLock`s for concurrent writes and range scans.

use crate::ets::filter::{project_cols, RowFilter};
use crate::ets::row::{CellValue, ColSlot, CounterOp, KeyKind, KeyRef, RowEntry, RowPayload, RowSchema, StoredRow};
use crate::StripedRwLock;
use crate::ets::{EtsError, EtsInfo, EtsTableKind};
use std::cmp::Ordering;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering as AtomicOrdering};
use std::sync::{Arc, RwLock};

const PARTITION_MAX: usize = 256;

static NEXT_ETS_ORDERED_ID: AtomicU64 = AtomicU64::new(1);

struct EtsWalkCache {
    table_id: u64,
    epoch: u64,
    pos: usize,
    entries: Vec<RowPayload>,
}

impl EtsWalkCache {
    const fn new() -> Self {
        Self { table_id: 0, epoch: 0, pos: 0, entries: Vec::new() }
    }
}

thread_local! {
    static ETS_WALK_CACHE: std::cell::RefCell<EtsWalkCache> = const { std::cell::RefCell::new(EtsWalkCache::new()) };
}

struct Partition {
    /// Minimum key sentinel (copied from the first entry when split; `None` for the root partition).
    min_row: Option<RowPayload>,
    entries: RwLock<Vec<RowEntry>>,
}

impl Partition {
    fn new(min_row: Option<RowPayload>, entries: Vec<RowEntry>) -> Self {
        Self { min_row, entries: RwLock::new(entries) }
    }
}

pub struct EtsOrderedSet {
    table_id: u64,
    mutation_epoch: AtomicU64,
    schema: Arc<RowSchema>,
    root: Arc<Partition>,
    has_split: AtomicBool,
    partitions: StripedRwLock<Vec<Arc<Partition>>>,
    next_version: AtomicU64,
    total_len: AtomicU64,
    total_approx_bytes: AtomicU64,
    fix_count: AtomicU32,
}

impl EtsOrderedSet {
    pub fn new(schema: Arc<RowSchema>) -> Self {
        let root = Arc::new(Partition::new(None, Vec::new()));
        Self {
            table_id: NEXT_ETS_ORDERED_ID.fetch_add(1, AtomicOrdering::Relaxed),
            mutation_epoch: AtomicU64::new(0),
            schema,
            partitions: StripedRwLock::new(vec![Arc::clone(&root)]),
            root,
            has_split: AtomicBool::new(false),
            next_version: AtomicU64::new(1),
            total_len: AtomicU64::new(0),
            total_approx_bytes: AtomicU64::new(0),
            fix_count: AtomicU32::new(0),
        }
    }

    #[inline(always)]
    pub fn schema(&self) -> &RowSchema {
        &self.schema
    }

    #[inline(always)]
    fn alloc_version(&self) -> u64 {
        self.mutation_epoch.fetch_add(1, AtomicOrdering::Release);
        self.next_version.fetch_add(1, AtomicOrdering::Relaxed).max(1)
    }

    #[inline]
    fn locate_partition_for_ref(&self, key: KeyRef<'_>) -> Arc<Partition> {
        if !self.has_split.load(AtomicOrdering::Acquire) {
            return Arc::clone(&self.root);
        }
        let dir = self.partitions.read();
        let idx = find_partition_idx_ref(&dir, &self.schema, key);
        Arc::clone(&dir[idx])
    }

    #[inline]
    fn locate_partition_for_row(&self, row: &RowPayload) -> Arc<Partition> {
        if !self.has_split.load(AtomicOrdering::Acquire) {
            return Arc::clone(&self.root);
        }
        let dir = self.partitions.read();
        let idx = find_partition_idx_row(&dir, &self.schema, row);
        Arc::clone(&dir[idx])
    }

    #[inline]
    fn bsearch_ref(&self, entries: &[RowEntry], key: KeyRef<'_>) -> Result<usize, usize> {
        match (&self.schema.key_kind, key) {
            (KeyKind::SingleU64 { slot }, KeyRef::U64(k)) => {
                let s = *slot as usize;
                entries.binary_search_by(|e| e.row.fixed_at(s).cmp(&k))
            }
            (KeyKind::SingleI64 { slot }, KeyRef::I64(k)) => {
                let s = *slot as usize;
                entries.binary_search_by(|e| (e.row.fixed_at(s) as i64).cmp(&k))
            }
            _ => entries.binary_search_by(|e| e.row.key_cmp_ref(&self.schema, key)),
        }
    }

    #[inline]
    fn bsearch_row(&self, entries: &[RowEntry], row: &RowPayload) -> Result<usize, usize> {
        match self.schema.key_kind {
            KeyKind::SingleU64 { slot } => {
                let s = slot as usize;
                let k = row.fixed_at(s);
                entries.binary_search_by(|e| e.row.fixed_at(s).cmp(&k))
            }
            KeyKind::SingleI64 { slot } => {
                let s = slot as usize;
                let k = row.fixed_at(s) as i64;
                entries.binary_search_by(|e| (e.row.fixed_at(s) as i64).cmp(&k))
            }
            _ => entries.binary_search_by(|e| e.row.key_cmp_row(&self.schema, row)),
        }
    }

    fn maybe_split(&self, target: &Arc<Partition>) {
        let mut dir = self.partitions.write();
        let Some(pos) = dir.iter().position(|p| Arc::ptr_eq(p, target)) else {
            return;
        };
        let mut guard = target.entries.write().unwrap_or_else(|p| p.into_inner());
        if guard.len() <= PARTITION_MAX {
            return;
        }
        let mid = guard.len() / 2;
        let right_entries = guard.split_off(mid);
        let right_min = right_entries.first().map(|e| e.row.to_payload());
        drop(guard);
        let right = Arc::new(Partition::new(right_min, right_entries));
        dir.insert(pos + 1, right);
        self.has_split.store(true, AtomicOrdering::Release);
    }

    /// Insert or replace a complete row (`ets:insert/2`).
    pub fn insert(&self, row: RowPayload) -> bool {
        let new_bytes = row.approx_bytes() as u64;
        let part = self.locate_partition_for_row(&row);
        let needs_split = {
            let mut entries = part.entries.write().unwrap_or_else(|p| p.into_inner());
            match self.bsearch_row(&entries, &row) {
                Ok(idx) => {
                    let old_bytes = entries[idx].row.approx_bytes() as u64;
                    entries[idx].row = StoredRow::from_payload(row);
                    entries[idx].set_version(self.alloc_version());
                    drop(entries);
                    self.adjust_bytes(old_bytes, new_bytes);
                    return true;
                }
                Err(idx) => {
                    let version = self.alloc_version();
                    entries.insert(idx, RowEntry::new(0, version, row));
                    entries.len() > PARTITION_MAX
                }
            }
        };
        self.total_len.fetch_add(1, AtomicOrdering::Relaxed);
        self.total_approx_bytes.fetch_add(new_bytes, AtomicOrdering::Relaxed);
        if needs_split {
            self.maybe_split(&part);
        }
        true
    }

    /// Insert only if key is absent (`ets:insert_new/2`).
    pub fn insert_new(&self, row: RowPayload) -> bool {
        let new_bytes = row.approx_bytes() as u64;
        let part = self.locate_partition_for_row(&row);
        let needs_split = {
            let mut entries = part.entries.write().unwrap_or_else(|p| p.into_inner());
            match self.bsearch_row(&entries, &row) {
                Ok(_) => return false,
                Err(idx) => {
                    let version = self.alloc_version();
                    entries.insert(idx, RowEntry::new(0, version, row));
                    entries.len() > PARTITION_MAX
                }
            }
        };
        self.total_len.fetch_add(1, AtomicOrdering::Relaxed);
        self.total_approx_bytes.fetch_add(new_bytes, AtomicOrdering::Relaxed);
        if needs_split {
            self.maybe_split(&part);
        }
        true
    }

    pub fn insert_many(&self, rows: Vec<RowPayload>) -> usize {
        let n = rows.len();
        for row in rows {
            self.insert(row);
        }
        n
    }

    /// Point lookup (`ets:lookup/2`).
    #[inline]
    pub fn lookup(&self, key: KeyRef<'_>) -> Option<RowPayload> {
        let part = self.locate_partition_for_ref(key);
        let entries = part.entries.read().unwrap_or_else(|p| p.into_inner());
        self.bsearch_ref(&entries, key).ok().map(|i| entries[i].row.to_payload())
    }

    #[inline]
    pub fn lookup_versioned(&self, key: KeyRef<'_>) -> Option<(u64, RowPayload)> {
        let part = self.locate_partition_for_ref(key);
        let entries = part.entries.read().unwrap_or_else(|p| p.into_inner());
        self.bsearch_ref(&entries, key)
            .ok()
            .map(|i| (entries[i].version(), entries[i].row.to_payload()))
    }

    pub fn compare_exchange(&self, expected_version: u64, row: RowPayload) -> bool {
        if expected_version == 0 {
            return false;
        }
        let new_bytes = row.approx_bytes() as u64;
        let part = self.locate_partition_for_row(&row);
        let mut entries = part.entries.write().unwrap_or_else(|p| p.into_inner());
        let Ok(idx) = self.bsearch_row(&entries, &row) else {
            return false;
        };
        if entries[idx].version() != expected_version {
            return false;
        }
        let old_bytes = entries[idx].row.approx_bytes() as u64;
        entries[idx].row = StoredRow::from_payload(row);
        entries[idx].set_version(self.alloc_version());
        drop(entries);
        self.adjust_bytes(old_bytes, new_bytes);
        true
    }

    /// Zero-copy existence check (`ets:member/2`).
    #[inline]
    pub fn member(&self, key: KeyRef<'_>) -> bool {
        let part = self.locate_partition_for_ref(key);
        let entries = part.entries.read().unwrap_or_else(|p| p.into_inner());
        self.bsearch_ref(&entries, key).is_ok()
    }

    /// Single-column read (`ets:lookup_element/3`).
    #[inline]
    pub fn lookup_element(&self, key: KeyRef<'_>, col: usize) -> Result<Option<CellValue>, EtsError> {
        let _ = self.schema.col_desc(col)?;
        let part = self.locate_partition_for_ref(key);
        let entries = part.entries.read().unwrap_or_else(|p| p.into_inner());
        match self.bsearch_ref(&entries, key) {
            Ok(i) => Ok(Some(entries[i].row.get_col(&self.schema, col)?)),
            Err(_) => Ok(None),
        }
    }

    /// In-place single-column update (`ets:update_element/3`).
    pub fn update_element(
        &self,
        key: KeyRef<'_>,
        col: usize,
        val: CellValue,
    ) -> Result<bool, EtsError> {
        if self.schema.is_key_col(col) {
            return Err(EtsError::ImmutableKeyColumn(col));
        }
        let desc = self.schema.col_desc(col)?;
        let part = self.locate_partition_for_ref(key);
        if let (ColSlot::Fixed { slot, .. }, CellValue::Scalar(v)) = (desc.slot, &val) {
            let entries = part.entries.read().unwrap_or_else(|p| p.into_inner());
            let Ok(idx) = self.bsearch_ref(&entries, key) else {
                return Ok(false);
            };
            entries[idx].row.fixed_atomic(slot as usize).store(*v, AtomicOrdering::Release);
            entries[idx].bump_version_atomic();
            self.mutation_epoch.fetch_add(1, AtomicOrdering::Release);
            return Ok(true);
        }
        let mut entries = part.entries.write().unwrap_or_else(|p| p.into_inner());
        let Ok(idx) = self.bsearch_ref(&entries, key) else {
            return Ok(false);
        };
        let old_bytes = entries[idx].row.approx_bytes() as u64;
        entries[idx].row.set_col(&self.schema, col, val)?;
        let new_bytes = entries[idx].row.approx_bytes() as u64;
        entries[idx].set_version(self.alloc_version());
        drop(entries);
        self.adjust_bytes(old_bytes, new_bytes);
        Ok(true)
    }

    pub fn update_elements(
        &self,
        key: KeyRef<'_>,
        updates: &[(usize, CellValue)],
    ) -> Result<bool, EtsError> {
        for &(col, _) in updates {
            if self.schema.is_key_col(col) {
                return Err(EtsError::ImmutableKeyColumn(col));
            }
            let _ = self.schema.col_desc(col)?;
        }
        let part = self.locate_partition_for_ref(key);
        let mut entries = part.entries.write().unwrap_or_else(|p| p.into_inner());
        let Ok(idx) = self.bsearch_ref(&entries, key) else {
            return Ok(false);
        };
        let old_bytes = entries[idx].row.approx_bytes() as u64;
        for (col, val) in updates {
            entries[idx].row.set_col(&self.schema, *col, val.clone())?;
        }
        let new_bytes = entries[idx].row.approx_bytes() as u64;
        entries[idx].set_version(self.alloc_version());
        drop(entries);
        self.adjust_bytes(old_bytes, new_bytes);
        Ok(true)
    }

    /// Atomic in-place counter update (`ets:update_counter/3`).
    pub fn update_counter(&self, key: KeyRef<'_>, op: CounterOp) -> Result<i64, EtsError> {
        let part = self.locate_partition_for_ref(key);
        let entries = part.entries.read().unwrap_or_else(|p| p.into_inner());
        let Ok(idx) = self.bsearch_ref(&entries, key) else {
            return Err(EtsError::KeyNotFound);
        };
        let next = entries[idx].row.apply_counter_atomic(&self.schema, op)?;
        entries[idx].bump_version_atomic();
        self.mutation_epoch.fetch_add(1, AtomicOrdering::Release);
        Ok(next)
    }

    /// Atomic multi-column counter update with optional default row (`ets:update_counter/4`).
    pub fn update_counters_default(
        &self,
        key: KeyRef<'_>,
        ops: &[CounterOp],
        default_row: Option<RowPayload>,
    ) -> Result<Vec<i64>, EtsError> {
        let part = self.locate_partition_for_ref(key);
        let (results, needs_split, added_bytes) = {
            let mut entries = part.entries.write().unwrap_or_else(|p| p.into_inner());
            match self.bsearch_ref(&entries, key) {
                Ok(idx) => {
                    let mut out = Vec::with_capacity(ops.len());
                    for &op in ops {
                        out.push(entries[idx].row.apply_counter_atomic(&self.schema, op)?);
                    }
                    entries[idx].set_version(self.alloc_version());
                    return Ok(out);
                }
                Err(idx) => {
                    let Some(mut row) = default_row else {
                        return Err(EtsError::KeyNotFound);
                    };
                    let mut out = Vec::with_capacity(ops.len());
                    for &op in ops {
                        out.push(row.apply_counter(&self.schema, op)?);
                    }
                    let b = row.approx_bytes() as u64;
                    let version = self.alloc_version();
                    entries.insert(idx, RowEntry::new(0, version, row));
                    (out, entries.len() > PARTITION_MAX, b)
                }
            }
        };
        self.total_len.fetch_add(1, AtomicOrdering::Relaxed);
        self.total_approx_bytes.fetch_add(added_bytes, AtomicOrdering::Relaxed);
        if needs_split {
            self.maybe_split(&part);
        }
        Ok(results)
    }

    /// Atomic lookup-and-delete (`ets:take/2`).
    pub fn take(&self, key: KeyRef<'_>) -> Option<RowPayload> {
        let part = self.locate_partition_for_ref(key);
        let mut entries = part.entries.write().unwrap_or_else(|p| p.into_inner());
        let Ok(idx) = self.bsearch_ref(&entries, key) else {
            return None;
        };
        let removed = entries.remove(idx);
        let old_bytes = removed.row.approx_bytes() as u64;
        drop(entries);
        self.mutation_epoch.fetch_add(1, AtomicOrdering::Release);
        self.total_len.fetch_sub(1, AtomicOrdering::Relaxed);
        self.sub_bytes(old_bytes);
        Some(removed.row.to_payload())
    }

    pub fn delete(&self, key: KeyRef<'_>) -> bool {
        self.take(key).is_some()
    }

    pub fn delete_object(&self, row: &RowPayload) -> bool {
        let part = self.locate_partition_for_row(row);
        let mut entries = part.entries.write().unwrap_or_else(|p| p.into_inner());
        let Ok(idx) = self.bsearch_row(&entries, row) else {
            return false;
        };
        if !entries[idx].row.row_eq_payload(&self.schema, row) {
            return false;
        }
        let removed = entries.remove(idx);
        let old_bytes = removed.row.approx_bytes() as u64;
        drop(entries);
        self.mutation_epoch.fetch_add(1, AtomicOrdering::Release);
        self.total_len.fetch_sub(1, AtomicOrdering::Relaxed);
        self.sub_bytes(old_bytes);
        true
    }

    pub fn delete_all_objects(&self) -> usize {
        let mut dir = self.partitions.write();
        let mut count = 0usize;
        for part in dir.iter() {
            let mut entries = part.entries.write().unwrap_or_else(|p| p.into_inner());
            count += entries.len();
            entries.clear();
        }
        dir.truncate(1);
        self.has_split.store(false, AtomicOrdering::Release);
        self.mutation_epoch.fetch_add(1, AtomicOrdering::Release);
        self.total_len.store(0, AtomicOrdering::Relaxed);
        self.total_approx_bytes.store(0, AtomicOrdering::Relaxed);
        count
    }

    pub fn safe_fixtable(&self, fix: bool) {
        if fix {
            self.fix_count.fetch_add(1, AtomicOrdering::AcqRel);
        } else {
            self.fix_count.fetch_sub(1, AtomicOrdering::AcqRel);
        }
    }

    /// Smallest row in key order (`ets:first/1`).
    pub fn first(&self) -> Option<RowPayload> {
        let dir = self.partitions.read();
        for part in dir.iter() {
            let entries = part.entries.read().unwrap_or_else(|p| p.into_inner());
            if let Some(first) = entries.first() {
                return Some(first.row.to_payload());
            }
        }
        None
    }

    /// Largest row in key order (`ets:last/1`).
    pub fn last(&self) -> Option<RowPayload> {
        let dir = self.partitions.read();
        for part in dir.iter().rev() {
            let entries = part.entries.read().unwrap_or_else(|p| p.into_inner());
            if let Some(last) = entries.last() {
                return Some(last.row.to_payload());
            }
        }
        None
    }

    /// Strictly greater row after `key` (`ets:next/2`), accelerated by an epoch-validated
    /// thread-local partition walk cache for O(1) sequential scans.
    pub fn next(&self, key: KeyRef<'_>) -> Option<RowPayload> {
        let epoch = self.mutation_epoch.load(AtomicOrdering::Acquire);
        let fast = ETS_WALK_CACHE.with(|cell| {
            let mut c = cell.borrow_mut();
            if c.table_id == self.table_id && c.epoch == epoch && c.pos < c.entries.len() {
                if c.entries[c.pos].key_eq_ref(&self.schema, key) {
                    c.pos += 1;
                    if c.pos < c.entries.len() {
                        return Some(Some(c.entries[c.pos].clone()));
                    }
                }
            }
            None
        });
        if let Some(hit) = fast {
            return hit;
        }

        let dir = self.partitions.read();
        let start = find_partition_idx_ref(&dir, &self.schema, key);
        for (offset, part) in dir[start..].iter().enumerate() {
            let entries = part.entries.read().unwrap_or_else(|p| p.into_inner());
            let idx = if offset == 0 {
                match self.bsearch_ref(&entries, key) {
                    Ok(i) => i + 1,
                    Err(i) => i,
                }
            } else {
                0
            };
            if idx < entries.len() {
                let result = entries[idx].row.to_payload();
                if idx + 1 < entries.len() {
                    let tail: Vec<RowPayload> =
                        entries[idx..].iter().map(|e| e.row.to_payload()).collect();
                    ETS_WALK_CACHE.with(|cell| {
                        let mut c = cell.borrow_mut();
                        c.table_id = self.table_id;
                        c.epoch = epoch;
                        c.pos = 0;
                        c.entries = tail;
                    });
                }
                return Some(result);
            }
        }
        None
    }

    /// Strictly smaller row before `key` (`ets:prev/2`).
    pub fn prev(&self, key: KeyRef<'_>) -> Option<RowPayload> {
        let dir = self.partitions.read();
        let start = find_partition_idx_ref(&dir, &self.schema, key);
        for idx in (0..=start).rev() {
            let entries = dir[idx].entries.read().unwrap_or_else(|p| p.into_inner());
            if idx == start {
                let pos = match self.bsearch_ref(&entries, key) {
                    Ok(i) | Err(i) => i,
                };
                if pos > 0 {
                    return Some(entries[pos - 1].row.to_payload());
                }
            } else if let Some(last) = entries.last() {
                return Some(last.row.to_payload());
            }
        }
        None
    }

    /// Inclusive-start, inclusive-end ordered range query `[start_key, end_key]` with limit.
    pub fn range(&self, start_key: KeyRef<'_>, end_key: KeyRef<'_>, limit: usize) -> Vec<RowPayload> {
        let mut out = Vec::new();
        if limit == 0 {
            return out;
        }
        let dir = self.partitions.read();
        let start_part = find_partition_idx_ref(&dir, &self.schema, start_key);
        for (offset, part) in dir[start_part..].iter().enumerate() {
            let entries = part.entries.read().unwrap_or_else(|p| p.into_inner());
            let begin = if offset == 0 {
                match self.bsearch_ref(&entries, start_key) {
                    Ok(i) | Err(i) => i,
                }
            } else {
                0
            };
            for e in &entries[begin..] {
                if e.row.key_cmp_ref(&self.schema, end_key) == Ordering::Greater {
                    return out;
                }
                out.push(e.row.to_payload());
                if out.len() >= limit {
                    return out;
                }
            }
        }
        out
    }

    /// Delete all rows in `[start_key, end_key]` inclusive.
    pub fn remove_range(&self, start_key: KeyRef<'_>, end_key: KeyRef<'_>) -> usize {
        let dir = self.partitions.read();
        let start_part = find_partition_idx_ref(&dir, &self.schema, start_key);
        let mut removed = 0usize;
        let mut freed = 0u64;
        for part in &dir[start_part..] {
            let mut entries = part.entries.write().unwrap_or_else(|p| p.into_inner());
            if let Some(first) = entries.first() {
                if first.row.key_cmp_ref(&self.schema, end_key) == Ordering::Greater {
                    break;
                }
            }
            let begin = match self.bsearch_ref(&entries, start_key) {
                Ok(i) | Err(i) => i,
            };
            let end = match self.bsearch_ref(&entries, end_key) {
                Ok(i) => i + 1,
                Err(i) => i,
            };
            if begin < end {
                for e in entries.drain(begin..end) {
                    freed += e.row.approx_bytes() as u64;
                    removed += 1;
                }
            }
        }
        if removed > 0 {
            self.mutation_epoch.fetch_add(1, AtomicOrdering::Release);
        self.total_len.fetch_sub(removed as u64, AtomicOrdering::Relaxed);
            self.sub_bytes(freed);
        }
        removed
    }

    pub fn foldl<A, F>(&self, mut acc: A, mut f: F) -> A
    where
        F: FnMut(&RowPayload, A) -> A,
    {
        let dir = self.partitions.read();
        for part in dir.iter() {
            let entries = part.entries.read().unwrap_or_else(|p| p.into_inner());
            for e in entries.iter() {
                let p = e.row.to_payload();
                acc = f(&p, acc);
            }
        }
        acc
    }

    pub fn foldr<A, F>(&self, mut acc: A, mut f: F) -> A
    where
        F: FnMut(&RowPayload, A) -> A,
    {
        let dir = self.partitions.read();
        for part in dir.iter().rev() {
            let entries = part.entries.read().unwrap_or_else(|p| p.into_inner());
            for e in entries.iter().rev() {
                let p = e.row.to_payload();
                acc = f(&p, acc);
            }
        }
        acc
    }

    pub fn tab2list(&self) -> Vec<RowPayload> {
        let mut out = Vec::with_capacity(self.len());
        let dir = self.partitions.read();
        for part in dir.iter() {
            let entries = part.entries.read().unwrap_or_else(|p| p.into_inner());
            for e in entries.iter() {
                out.push(e.row.to_payload());
            }
        }
        out
    }

    pub fn select(&self, filter: &RowFilter, limit: usize) -> Vec<RowPayload> {
        let mut out = Vec::new();
        if limit == 0 {
            return out;
        }
        let dir = self.partitions.read();
        for part in dir.iter() {
            let entries = part.entries.read().unwrap_or_else(|p| p.into_inner());
            for e in entries.iter() {
                if filter.matches(&self.schema, &e.row) {
                    out.push(e.row.to_payload());
                    if out.len() >= limit {
                        return out;
                    }
                }
            }
        }
        out
    }

    pub fn select_cols(
        &self,
        filter: &RowFilter,
        cols: &[usize],
        limit: usize,
    ) -> Result<Vec<Vec<CellValue>>, EtsError> {
        for &c in cols {
            let _ = self.schema.col_desc(c)?;
        }
        let mut out = Vec::new();
        if limit == 0 {
            return Ok(out);
        }
        let dir = self.partitions.read();
        for part in dir.iter() {
            let entries = part.entries.read().unwrap_or_else(|p| p.into_inner());
            for e in entries.iter() {
                if filter.matches(&self.schema, &e.row) {
                    out.push(project_cols(&self.schema, &e.row, cols)?);
                    if out.len() >= limit {
                        return Ok(out);
                    }
                }
            }
        }
        Ok(out)
    }

    pub fn select_count(&self, filter: &RowFilter) -> usize {
        let mut count = 0usize;
        let dir = self.partitions.read();
        for part in dir.iter() {
            let entries = part.entries.read().unwrap_or_else(|p| p.into_inner());
            for e in entries.iter() {
                if filter.matches(&self.schema, &e.row) {
                    count += 1;
                }
            }
        }
        count
    }

    pub fn select_delete(&self, filter: &RowFilter) -> usize {
        let mut deleted = 0usize;
        let mut freed = 0u64;
        let dir = self.partitions.read();
        for part in dir.iter() {
            let mut entries = part.entries.write().unwrap_or_else(|p| p.into_inner());
            entries.retain(|e| {
                if filter.matches(&self.schema, &e.row) {
                    freed += e.row.approx_bytes() as u64;
                    deleted += 1;
                    false
                } else {
                    true
                }
            });
        }
        if deleted > 0 {
            self.mutation_epoch.fetch_add(1, AtomicOrdering::Release);
        self.total_len.fetch_sub(deleted as u64, AtomicOrdering::Relaxed);
            self.sub_bytes(freed);
        }
        deleted
    }

    pub fn select_replace(
        &self,
        filter: &RowFilter,
        updates: &[(usize, CellValue)],
    ) -> Result<usize, EtsError> {
        for &(col, _) in updates {
            if self.schema.is_key_col(col) {
                return Err(EtsError::ImmutableKeyColumn(col));
            }
            let _ = self.schema.col_desc(col)?;
        }
        let mut replaced = 0usize;
        let dir = self.partitions.read();
        for part in dir.iter() {
            let mut entries = part.entries.write().unwrap_or_else(|p| p.into_inner());
            let mut add = 0u64;
            let mut sub = 0u64;
            for e in entries.iter_mut() {
                if filter.matches(&self.schema, &e.row) {
                    let old_b = e.row.approx_bytes() as u64;
                    for (col, val) in updates {
                        e.row.set_col(&self.schema, *col, val.clone())?;
                    }
                    let new_b = e.row.approx_bytes() as u64;
                    if new_b >= old_b {
                        add += new_b - old_b;
                    } else {
                        sub += old_b - new_b;
                    }
                    e.set_version(self.alloc_version());
                    replaced += 1;
                }
            }
            drop(entries);
            self.adjust_bytes(sub, add);
        }
        Ok(replaced)
    }

    pub fn len(&self) -> usize {
        self.total_len.load(AtomicOrdering::Relaxed) as usize
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn approx_bytes(&self) -> usize {
        self.total_approx_bytes.load(AtomicOrdering::Relaxed) as usize
    }

    pub fn info(&self) -> EtsInfo {
        let parts = self.partitions.read().len();
        EtsInfo {
            kind: EtsTableKind::OrderedSet,
            len: self.len(),
            approx_bytes: self.approx_bytes(),
            shards: parts,
            key_cols: self.schema.key_cols.len(),
            col_count: self.schema.cols.len(),
            fixed: self.fix_count.load(AtomicOrdering::Acquire) > 0,
        }
    }

    #[inline(always)]
    fn adjust_bytes(&self, old_bytes: u64, new_bytes: u64) {
        if new_bytes > old_bytes {
            self.total_approx_bytes.fetch_add(new_bytes - old_bytes, AtomicOrdering::Relaxed);
        } else if old_bytes > new_bytes {
            self.sub_bytes(old_bytes - new_bytes);
        }
    }

    #[inline(always)]
    fn sub_bytes(&self, amount: u64) {
        if amount == 0 {
            return;
        }
        let _ = self.total_approx_bytes.try_update(
            AtomicOrdering::Relaxed,
            AtomicOrdering::Relaxed,
            |cur| Some(cur.saturating_sub(amount)),
        );
    }
}

#[inline]
fn find_partition_idx_ref(dir: &[Arc<Partition>], schema: &RowSchema, key: KeyRef<'_>) -> usize {
    if dir.len() <= 1 {
        return 0;
    }
    let idx = dir[1..].partition_point(|p| {
        p.min_row
            .as_ref()
            .is_some_and(|min| min.key_cmp_ref(schema, key) != Ordering::Greater)
    });
    idx
}

#[inline]
fn find_partition_idx_row(dir: &[Arc<Partition>], schema: &RowSchema, row: &RowPayload) -> usize {
    if dir.len() <= 1 {
        return 0;
    }
    dir[1..].partition_point(|p| {
        p.min_row
            .as_ref()
            .is_some_and(|min| min.key_cmp_row(schema, row) != Ordering::Greater)
    })
}
