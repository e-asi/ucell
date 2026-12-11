//! `EtsBag`: unbounded, sharded multi-value table with whole-row deduplication (aligned with
//! Erlang ETS `bag`).
//!
//! - Multiple distinct rows sharing the same primary key coexist in one `BagBucket`.
//! - Inserting an exact duplicate row is a no-op (`<= 8` rows use cache-friendly linear scan,
//!   `> 8` rows automatically promote to an intrusive `HashTable<usize>` dedup index).
//! - No `allow_duplicates` runtime branching anywhere in the hot path.

use crate::ets::filter::{project_cols, RowFilter};
use crate::ets::row::{CellValue, KeyRef, RowPayload, RowSchema};
use crate::ets::{EtsError, EtsInfo, EtsTableKind};
use crate::fast_hash::FastBuildHasher;
use crate::StripedRwLock;
use hashbrown::HashTable;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

const DEFAULT_SHARDS: usize = 64;
const DEDUP_PROMOTE_LEN: usize = 8;

struct BagBucket {
    hash: u64,
    rows: Vec<RowPayload>,
    /// Optional whole-row hash index storing `(whole_row_hash, row_idx)` once `rows.len() > 8`.
    dedup: Option<HashTable<(u64, usize)>>,
}

impl BagBucket {
    #[inline]
    fn with_first(hash: u64, row: RowPayload) -> Self {
        Self { hash, rows: vec![row], dedup: None }
    }

    #[inline(always)]
    fn is_tombstone(&self) -> bool {
        self.rows.is_empty()
    }

    #[inline(always)]
    fn key_eq_ref(&self, schema: &RowSchema, key: KeyRef<'_>) -> bool {
        self.rows.first().is_some_and(|r| r.key_eq_ref(schema, key))
    }

    #[inline(always)]
    fn key_eq_row(&self, schema: &RowSchema, row: &RowPayload) -> bool {
        self.rows.first().is_some_and(|r| r.key_eq_row(schema, row))
    }

    fn insert_dedup(&mut self, schema: &RowSchema, hasher: &FastBuildHasher, row: RowPayload) -> bool {
        if let Some(dedup) = self.dedup.as_mut() {
            let rh = row.hash_whole_row(schema, hasher);
            let rows = &self.rows;
            if dedup.find(rh, |&(eh, idx)| eh == rh && rows[idx].row_eq(schema, &row)).is_some() {
                return false;
            }
            let idx = self.rows.len();
            self.rows.push(row);
            dedup.insert_unique(rh, (rh, idx), |&(eh, _)| eh);
            return true;
        }
        if self.rows.iter().any(|r| r.row_eq(schema, &row)) {
            return false;
        }
        self.rows.push(row);
        if self.rows.len() > DEDUP_PROMOTE_LEN {
            let mut dedup = HashTable::with_capacity(self.rows.len() * 2);
            for (idx, r) in self.rows.iter().enumerate() {
                let rh = r.hash_whole_row(schema, hasher);
                dedup.insert_unique(rh, (rh, idx), |&(eh, _)| eh);
            }
            self.dedup = Some(dedup);
        }
        true
    }

    fn rebuild_dedup(&mut self, schema: &RowSchema, hasher: &FastBuildHasher) {
        if self.rows.len() <= DEDUP_PROMOTE_LEN {
            self.dedup = None;
            return;
        }
        let mut dedup = HashTable::with_capacity(self.rows.len() * 2);
        for (idx, r) in self.rows.iter().enumerate() {
            let rh = r.hash_whole_row(schema, hasher);
            dedup.insert_unique(rh, (rh, idx), |&(eh, _)| eh);
        }
        self.dedup = Some(dedup);
    }

    fn delete_object(
        &mut self,
        schema: &RowSchema,
        hasher: &FastBuildHasher,
        target: &RowPayload,
    ) -> Option<u64> {
        let idx = if let Some(dedup) = self.dedup.as_ref() {
            let rh = target.hash_whole_row(schema, hasher);
            let rows = &self.rows;
            dedup
                .find(rh, |&(eh, idx)| eh == rh && rows[idx].row_eq(schema, target))
                .map(|&(_, idx)| idx)
        } else {
            self.rows.iter().position(|r| r.row_eq(schema, target))
        }?;

        let removed = self.rows.swap_remove(idx);
        let freed = removed.approx_bytes() as u64;
        if self.dedup.is_some() {
            self.rebuild_dedup(schema, hasher);
        }
        Some(freed)
    }
}

#[repr(align(64))]
struct AlignedBagShard(StripedRwLock<BagShard>);

struct BagShard {
    approx_bytes: u64,
    table: HashTable<BagBucket>,
    live_rows: usize,
    has_tombstones: bool,
}

impl BagShard {
    fn new() -> Self {
        Self { approx_bytes: 0, table: HashTable::new(), live_rows: 0, has_tombstones: false }
    }

    fn sweep_tombstones(&mut self) {
        if !self.has_tombstones {
            return;
        }
        self.table.retain(|b| !b.is_tombstone());
        self.has_tombstones = false;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BagCursor {
    pub shard: usize,
    pub bucket: usize,
}

pub struct EtsBag {
    schema: Arc<RowSchema>,
    shards: Box<[AlignedBagShard]>,
    shard_mask: usize,
    hasher: FastBuildHasher,
    seed: u64,
    fix_count: AtomicU32,
}

impl EtsBag {
    pub fn new(schema: Arc<RowSchema>) -> Self {
        Self::with_shards(schema, DEFAULT_SHARDS)
    }

    pub fn with_shards(schema: Arc<RowSchema>, shards: usize) -> Self {
        let count = shards.max(1).next_power_of_two();
        let hasher = FastBuildHasher::new();
        let seed = {
            use std::hash::{BuildHasher, Hasher};
            let mut h = hasher.build_hasher();
            h.write_u64(0x9e37_79b9_7f4a_7c15);
            h.finish()
        };
        let shard_vec: Vec<_> = (0..count)
            .map(|_| AlignedBagShard(StripedRwLock::new(BagShard::new())))
            .collect();
        Self {
            schema,
            shards: shard_vec.into_boxed_slice(),
            shard_mask: count - 1,
            hasher,
            seed,
            fix_count: AtomicU32::new(0),
        }
    }

    #[inline(always)]
    pub fn schema(&self) -> &RowSchema {
        &self.schema
    }

    #[inline(always)]
    fn shard_idx(&self, hash: u64) -> usize {
        ((hash >> 32) as usize) & self.shard_mask
    }

    #[inline(always)]
    fn hash_row(&self, row: &RowPayload) -> u64 {
        row.hash_key(&self.schema, &self.hasher, self.seed)
    }

    #[inline(always)]
    fn hash_key_ref(&self, key: KeyRef<'_>) -> Result<u64, EtsError> {
        key.hash(&self.schema, &self.hasher, self.seed)
    }

    /// Insert a row with whole-row deduplication (`ets:insert/2` on `bag`).
    /// Returns `true` if inserted, `false` if an identical row was already present.
    pub fn insert(&self, row: RowPayload) -> bool {
        let h = self.hash_row(&row);
        let new_bytes = row.approx_bytes() as u64;
        let mut shard = self.shards[self.shard_idx(h)].0.write();
        let schema = &self.schema;
        if let Some(bucket) = shard
            .table
            .find_mut(h, |b| b.hash == h && !b.is_tombstone() && b.key_eq_row(schema, &row))
        {
            if !bucket.insert_dedup(schema, &self.hasher, row) {
                return false;
            }
            shard.live_rows += 1;
            shard.approx_bytes = shard.approx_bytes.saturating_add(new_bytes);
            return true;
        }
        shard
            .table
            .insert_unique(h, BagBucket::with_first(h, row), |b| b.hash);
        shard.live_rows += 1;
        shard.approx_bytes = shard.approx_bytes.saturating_add(new_bytes);
        true
    }

    /// Insert only if no row with the same key currently exists (`ets:insert_new/2` on `bag`).
    pub fn insert_new(&self, row: RowPayload) -> bool {
        let h = self.hash_row(&row);
        let new_bytes = row.approx_bytes() as u64;
        let mut shard = self.shards[self.shard_idx(h)].0.write();
        let schema = &self.schema;
        if shard
            .table
            .find(h, |b| b.hash == h && !b.is_tombstone() && b.key_eq_row(schema, &row))
            .is_some()
        {
            return false;
        }
        shard
            .table
            .insert_unique(h, BagBucket::with_first(h, row), |b| b.hash);
        shard.live_rows += 1;
        shard.approx_bytes = shard.approx_bytes.saturating_add(new_bytes);
        true
    }

    pub fn insert_many(&self, rows: Vec<RowPayload>) -> usize {
        let mut inserted = 0usize;
        for row in rows {
            if self.insert(row) {
                inserted += 1;
            }
        }
        inserted
    }

    /// Return all rows stored under `key` (`ets:lookup/2`).
    pub fn lookup(&self, key: KeyRef<'_>) -> Result<Vec<RowPayload>, EtsError> {
        let h = self.hash_key_ref(key)?;
        let shard = self.shards[self.shard_idx(h)].0.read();
        let schema = &self.schema;
        Ok(shard
            .table
            .find(h, |b| b.hash == h && !b.is_tombstone() && b.key_eq_ref(schema, key))
            .map(|b| b.rows.clone())
            .unwrap_or_default())
    }

    /// Return a single column for all rows under `key` (`ets:lookup_element/3` on `bag`).
    pub fn lookup_element(
        &self,
        key: KeyRef<'_>,
        col: usize,
    ) -> Result<Vec<CellValue>, EtsError> {
        let _ = self.schema.col_desc(col)?;
        let h = self.hash_key_ref(key)?;
        let shard = self.shards[self.shard_idx(h)].0.read();
        let schema = &self.schema;
        let Some(bucket) = shard
            .table
            .find(h, |b| b.hash == h && !b.is_tombstone() && b.key_eq_ref(schema, key))
        else {
            return Ok(Vec::new());
        };
        let mut out = Vec::with_capacity(bucket.rows.len());
        for r in &bucket.rows {
            out.push(r.get_col(schema, col)?);
        }
        Ok(out)
    }

    #[inline]
    pub fn member(&self, key: KeyRef<'_>) -> Result<bool, EtsError> {
        let h = self.hash_key_ref(key)?;
        let shard = self.shards[self.shard_idx(h)].0.read();
        let schema = &self.schema;
        Ok(shard
            .table
            .find(h, |b| b.hash == h && !b.is_tombstone() && b.key_eq_ref(schema, key))
            .is_some())
    }

    #[inline]
    pub fn count(&self, key: KeyRef<'_>) -> Result<usize, EtsError> {
        let h = self.hash_key_ref(key)?;
        let shard = self.shards[self.shard_idx(h)].0.read();
        let schema = &self.schema;
        Ok(shard
            .table
            .find(h, |b| b.hash == h && !b.is_tombstone() && b.key_eq_ref(schema, key))
            .map_or(0, |b| b.rows.len()))
    }

    /// Atomically remove and return all rows under `key` (`ets:take/2`).
    pub fn take(&self, key: KeyRef<'_>) -> Result<Vec<RowPayload>, EtsError> {
        let h = self.hash_key_ref(key)?;
        let fixed = self.fix_count.load(Ordering::Acquire) > 0;
        let mut shard = self.shards[self.shard_idx(h)].0.write();
        let schema = &self.schema;
        if fixed {
            let Some(bucket) = shard
                .table
                .find_mut(h, |b| b.hash == h && !b.is_tombstone() && b.key_eq_ref(schema, key))
            else {
                return Ok(Vec::new());
            };
            let rows = std::mem::take(&mut bucket.rows);
            bucket.dedup = None;
            let freed: u64 = rows.iter().map(|r| r.approx_bytes() as u64).sum();
            shard.live_rows -= rows.len();
            shard.has_tombstones = true;
            shard.approx_bytes = shard.approx_bytes.saturating_sub(freed);
            return Ok(rows);
        }
        let Ok(entry) = shard
            .table
            .find_entry(h, |b| b.hash == h && !b.is_tombstone() && b.key_eq_ref(schema, key))
        else {
            return Ok(Vec::new());
        };
        let (bucket, _) = entry.remove();
        let freed: u64 = bucket.rows.iter().map(|r| r.approx_bytes() as u64).sum();
        shard.live_rows -= bucket.rows.len();
        shard.approx_bytes = shard.approx_bytes.saturating_sub(freed);
        Ok(bucket.rows)
    }

    /// Delete all rows under `key`, returning count deleted (`ets:delete/2`).
    pub fn delete(&self, key: KeyRef<'_>) -> Result<usize, EtsError> {
        Ok(self.take(key)?.len())
    }

    /// Delete the exact matching row (`ets:delete_object/2`).
    pub fn delete_object(&self, row: &RowPayload) -> bool {
        let h = self.hash_row(row);
        let fixed = self.fix_count.load(Ordering::Acquire) > 0;
        let mut shard = self.shards[self.shard_idx(h)].0.write();
        let schema = &self.schema;
        if fixed {
            let Some(bucket) = shard
                .table
                .find_mut(h, |b| b.hash == h && !b.is_tombstone() && b.key_eq_row(schema, row))
            else {
                return false;
            };
            let Some(freed) = bucket.delete_object(schema, &self.hasher, row) else {
                return false;
            };
            if bucket.is_tombstone() {
                shard.has_tombstones = true;
            }
            shard.live_rows -= 1;
            shard.approx_bytes = shard.approx_bytes.saturating_sub(freed);
            return true;
        }
        let Ok(mut entry) = shard
            .table
            .find_entry(h, |b| b.hash == h && !b.is_tombstone() && b.key_eq_row(schema, row))
        else {
            return false;
        };
        let Some(freed) = entry.get_mut().delete_object(schema, &self.hasher, row) else {
            return false;
        };
        if entry.get().is_tombstone() {
            entry.remove();
        }
        shard.live_rows -= 1;
        shard.approx_bytes = shard.approx_bytes.saturating_sub(freed);
        true
    }

    pub fn delete_all_objects(&self) -> usize {
        let mut total = 0usize;
        for s in self.shards.iter() {
            let mut shard = s.0.write();
            total += shard.live_rows;
            shard.table.clear();
            shard.live_rows = 0;
            shard.approx_bytes = 0;
            shard.has_tombstones = false;
        }
        total
    }

    pub fn safe_fixtable(&self, fix: bool) {
        if fix {
            self.fix_count.fetch_add(1, Ordering::AcqRel);
        } else {
            let prev = self.fix_count.fetch_sub(1, Ordering::AcqRel);
            if prev == 1 {
                for s in self.shards.iter() {
                    let mut shard = s.0.write();
                    shard.sweep_tombstones();
                }
            }
        }
    }

    pub fn first(&self) -> Option<(BagCursor, Vec<RowPayload>)> {
        self.next_from(0, 0)
    }

    pub fn next(&self, cursor: BagCursor) -> Option<(BagCursor, Vec<RowPayload>)> {
        self.next_from(cursor.shard, cursor.bucket + 1)
    }

    fn next_from(&self, start_shard: usize, start_bucket: usize) -> Option<(BagCursor, Vec<RowPayload>)> {
        for shard_idx in start_shard..self.shards.len() {
            let shard = self.shards[shard_idx].0.read();
            let skip = if shard_idx == start_shard { start_bucket } else { 0 };
            for (i, bucket) in shard.table.iter().enumerate().skip(skip) {
                if !bucket.is_tombstone() {
                    return Some((BagCursor { shard: shard_idx, bucket: i }, bucket.rows.clone()));
                }
            }
        }
        None
    }

    pub fn foldl<A, F>(&self, mut acc: A, mut f: F) -> A
    where
        F: FnMut(&RowPayload, A) -> A,
    {
        for s in self.shards.iter() {
            let shard = s.0.read();
            for bucket in shard.table.iter() {
                for row in &bucket.rows {
                    acc = f(row, acc);
                }
            }
        }
        acc
    }

    pub fn tab2list(&self) -> Vec<RowPayload> {
        let mut out = Vec::with_capacity(self.len());
        for s in self.shards.iter() {
            let shard = s.0.read();
            for bucket in shard.table.iter() {
                out.extend(bucket.rows.iter().cloned());
            }
        }
        out
    }

    pub fn select(&self, filter: &RowFilter, limit: usize) -> Vec<RowPayload> {
        let mut out = Vec::new();
        if limit == 0 {
            return out;
        }
        let schema = &self.schema;
        for s in self.shards.iter() {
            let shard = s.0.read();
            for bucket in shard.table.iter() {
                for row in &bucket.rows {
                    if filter.matches(schema, row) {
                        out.push(row.clone());
                        if out.len() >= limit {
                            return out;
                        }
                    }
                }
            }
        }
        out
    }

    /// Pushed-down paginated filter with a stateless continuation cursor (`cursor == 0` starts at shard 0).
    /// Cursor layout: `(shard_idx << 52) | (bucket_idx << 26) | row_in_bucket` for O(1) intra-bucket resume.
    pub fn select_page(&self, filter: &RowFilter, limit: usize, cursor: u64) -> super::SelectPage {
        const BUCKET_MASK: u64 = (1 << 26) - 1;
        let mut out = Vec::new();
        if limit == 0 {
            return super::SelectPage { rows: out, continuation: None };
        }
        let start_shard = (cursor >> 52) as usize;
        let start_bucket = ((cursor >> 26) & BUCKET_MASK) as usize;
        let start_row = (cursor & BUCKET_MASK) as usize;
        let schema = &self.schema;
        let shard_count = self.shards.len();
        for s_idx in start_shard..shard_count {
            let shard = self.shards[s_idx].0.read();
            let b_skip = if s_idx == start_shard { start_bucket } else { 0 };
            let mut b_iter = shard.table.iter().skip(b_skip).enumerate().peekable();
            while let Some((b_rel, bucket)) = b_iter.next() {
                let b_idx = b_skip + b_rel;
                let r_start = if s_idx == start_shard && b_rel == 0 { start_row } else { 0 };
                if r_start >= bucket.rows.len() {
                    continue;
                }
                for (r_rel, row) in bucket.rows[r_start..].iter().enumerate() {
                    let r_idx = r_start + r_rel;
                    if filter.matches(schema, row) {
                        out.push(row.clone());
                        if out.len() >= limit {
                            let next_cursor = if r_idx + 1 < bucket.rows.len() {
                                Some(((s_idx as u64) << 52) | ((b_idx as u64) << 26) | ((r_idx + 1) as u64))
                            } else if b_iter.peek().is_some() {
                                Some(((s_idx as u64) << 52) | (((b_idx + 1) as u64) << 26))
                            } else if s_idx + 1 < shard_count {
                                Some(((s_idx + 1) as u64) << 52)
                            } else {
                                None
                            };
                            return super::SelectPage { rows: out, continuation: next_cursor };
                        }
                    }
                }
            }
        }
        super::SelectPage { rows: out, continuation: None }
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
        let schema = &self.schema;
        for s in self.shards.iter() {
            let shard = s.0.read();
            for bucket in shard.table.iter() {
                for row in &bucket.rows {
                    if filter.matches(schema, row) {
                        out.push(project_cols(schema, row, cols)?);
                        if out.len() >= limit {
                            return Ok(out);
                        }
                    }
                }
            }
        }
        Ok(out)
    }

    pub fn select_count(&self, filter: &RowFilter) -> usize {
        let mut count = 0usize;
        let schema = &self.schema;
        for s in self.shards.iter() {
            let shard = s.0.read();
            for bucket in shard.table.iter() {
                for row in &bucket.rows {
                    if filter.matches(schema, row) {
                        count += 1;
                    }
                }
            }
        }
        count
    }

    pub fn select_delete(&self, filter: &RowFilter) -> usize {
        let mut deleted = 0usize;
        let fixed = self.fix_count.load(Ordering::Acquire) > 0;
        let schema = &self.schema;
        for s in self.shards.iter() {
            let mut shard = s.0.write();
            let mut local_freed = 0u64;
            let mut local_del = 0usize;
            for bucket in shard.table.iter_mut() {
                let before = bucket.rows.len();
                bucket.rows.retain(|row| {
                    if filter.matches(schema, row) {
                        local_freed += row.approx_bytes() as u64;
                        false
                    } else {
                        true
                    }
                });
                let diff = before - bucket.rows.len();
                if diff > 0 {
                    local_del += diff;
                    if bucket.dedup.is_some() {
                        bucket.rebuild_dedup(schema, &self.hasher);
                    }
                }
            }
            if local_del > 0 {
                shard.live_rows -= local_del;
                shard.approx_bytes = shard.approx_bytes.saturating_sub(local_freed);
                deleted += local_del;
                if fixed {
                    shard.has_tombstones = true;
                } else {
                    shard.table.retain(|b| !b.is_tombstone());
                }
            }
        }
        deleted
    }

    pub fn len(&self) -> usize {
        self.shards.iter().map(|s| s.0.read().live_rows).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn approx_bytes(&self) -> usize {
        self.shards.iter().map(|s| s.0.read().approx_bytes as usize).sum()
    }

    pub fn info(&self) -> EtsInfo {
        EtsInfo {
            kind: EtsTableKind::Bag,
            len: self.len(),
            approx_bytes: self.approx_bytes(),
            shards: self.shards.len(),
            key_cols: self.schema.key_cols.len(),
            col_count: self.schema.cols.len(),
            fixed: self.fix_count.load(Ordering::Acquire) > 0,
        }
    }

}
