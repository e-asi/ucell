//! Redis-style sorted set table (`ZSetTable`) for leaderboards, priority queues,
//! and score-range queries.
//!
//! Kept strictly separate from the four lean Erlang ETS tables so ETS hot paths
//! pay zero extra metadata or indirection cost.

use crate::fast_hash::FastBuildHasher;
use crate::snapshots::Error;
use std::cmp::Ordering;
use std::collections::{BTreeSet, HashMap};
use std::ops::Bound;
use std::sync::atomic::{AtomicUsize, Ordering as AtomicOrdering};
use std::sync::{Arc, RwLock};

#[repr(align(64))]
struct CachePadded<T>(T);

#[derive(Clone, Copy, Debug)]
struct OrderedScore(f64);

impl OrderedScore {
    fn new(v: f64) -> Result<Self, String> {
        if v.is_nan() {
            return Err("zset score cannot be NaN".into());
        }
        // Normalize -0.0 to +0.0 so -0.0 and 0.0 compare identically.
        let norm = if v == 0.0 { 0.0 } else { v };
        Ok(Self(norm))
    }
}

impl PartialEq for OrderedScore {
    fn eq(&self, other: &Self) -> bool {
        self.0.to_bits() == other.0.to_bits()
    }
}
impl Eq for OrderedScore {}

impl PartialOrd for OrderedScore {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for OrderedScore {
    fn cmp(&self, other: &Self) -> Ordering {
        self.0.total_cmp(&other.0)
    }
}

struct ZSetInner {
    scores: HashMap<Arc<[u8]>, f64, FastBuildHasher>,
    ordered: BTreeSet<(OrderedScore, Arc<[u8]>)>,
}

pub type ZSetEntry = (Arc<[u8]>, f64);

pub struct ZSetTable {
    inner: RwLock<ZSetInner>,
    max_entries: usize,
    max_bytes: usize,
    used_bytes: CachePadded<AtomicUsize>,
    entry_count: CachePadded<AtomicUsize>,
}

impl ZSetTable {
    pub fn new(max_entries: usize, max_bytes: usize) -> Self {
        Self {
            inner: RwLock::new(ZSetInner {
                scores: HashMap::with_hasher(FastBuildHasher::new()),
                ordered: BTreeSet::new(),
            }),
            max_entries: max_entries.max(1),
            max_bytes: max_bytes.max(1),
            used_bytes: CachePadded(AtomicUsize::new(0)),
            entry_count: CachePadded(AtomicUsize::new(0)),
        }
    }

    pub fn len(&self) -> usize {
        self.entry_count.0.load(AtomicOrdering::Relaxed)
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
        self.used_bytes.0.load(AtomicOrdering::Relaxed)
    }

    /// Add or update a member's score. Returns `Ok(true)` if newly inserted,
    /// `Ok(false)` if an existing member's score was updated.
    pub fn zadd(&self, member: &[u8], score: f64) -> Result<bool, String> {
        let ord = OrderedScore::new(score)?;
        let mut guard = self.inner.write().unwrap_or_else(|e| e.into_inner());
        if let Some(&old_score) = guard.scores.get(member) {
            let old_ord = OrderedScore::new(old_score)?;
            if old_ord != ord {
                if let Some((key_arc, _)) = guard.scores.get_key_value(member) {
                    let key_arc = Arc::clone(key_arc);
                    guard.ordered.remove(&(old_ord, Arc::clone(&key_arc)));
                    guard.ordered.insert((ord, Arc::clone(&key_arc)));
                    guard.scores.insert(key_arc, ord.0);
                }
            }
            return Ok(false);
        }

        if guard.scores.len() >= self.max_entries {
            return Err(error_msg(Error::Full));
        }
        let delta = member.len().saturating_add(8);
        let cur_bytes = self.used_bytes.0.load(AtomicOrdering::Relaxed);
        if cur_bytes.saturating_add(delta) > self.max_bytes {
            return Err(error_msg(Error::ByteLimit));
        }
        let key_arc: Arc<[u8]> = Arc::from(member);
        guard.scores.insert(Arc::clone(&key_arc), ord.0);
        guard.ordered.insert((ord, key_arc));
        self.used_bytes.0.fetch_add(delta, AtomicOrdering::Relaxed);
        self.entry_count.0.fetch_add(1, AtomicOrdering::Relaxed);
        Ok(true)
    }

    /// Increment (or create with `delta`) a member's score, returning the new score.
    pub fn zincrby(&self, member: &[u8], delta: f64) -> Result<f64, String> {
        if delta.is_nan() {
            return Err("zset delta cannot be NaN".into());
        }
        let mut guard = self.inner.write().unwrap_or_else(|e| e.into_inner());
        if let Some(&old_score) = guard.scores.get(member) {
            let new_score = old_score + delta;
            let new_ord = OrderedScore::new(new_score)?;
            let old_ord = OrderedScore::new(old_score)?;
            if old_ord != new_ord {
                if let Some((key_arc, _)) = guard.scores.get_key_value(member) {
                    let key_arc = Arc::clone(key_arc);
                    guard.ordered.remove(&(old_ord, Arc::clone(&key_arc)));
                    guard.ordered.insert((new_ord, Arc::clone(&key_arc)));
                    guard.scores.insert(key_arc, new_ord.0);
                }
            }
            return Ok(new_ord.0);
        }

        let new_ord = OrderedScore::new(delta)?;
        if guard.scores.len() >= self.max_entries {
            return Err(error_msg(Error::Full));
        }
        let bytes_delta = member.len().saturating_add(8);
        let cur_bytes = self.used_bytes.0.load(AtomicOrdering::Relaxed);
        if cur_bytes.saturating_add(bytes_delta) > self.max_bytes {
            return Err(error_msg(Error::ByteLimit));
        }
        let key_arc: Arc<[u8]> = Arc::from(member);
        guard.scores.insert(Arc::clone(&key_arc), new_ord.0);
        guard.ordered.insert((new_ord, key_arc));
        self.used_bytes.0.fetch_add(bytes_delta, AtomicOrdering::Relaxed);
        self.entry_count.0.fetch_add(1, AtomicOrdering::Relaxed);
        Ok(new_ord.0)
    }

    pub fn zscore(&self, member: &[u8]) -> Option<f64> {
        let guard = self.inner.read().unwrap_or_else(|e| e.into_inner());
        guard.scores.get(member).copied()
    }

    pub fn zrem(&self, member: &[u8]) -> bool {
        let mut guard = self.inner.write().unwrap_or_else(|e| e.into_inner());
        let Some((key_arc, old_score)) = guard.scores.remove_entry(member) else {
            return false;
        };
        if let Ok(old_ord) = OrderedScore::new(old_score) {
            guard.ordered.remove(&(old_ord, Arc::clone(&key_arc)));
        }
        let bytes_delta = key_arc.len().saturating_add(8);
        self.used_bytes.0.fetch_sub(bytes_delta, AtomicOrdering::Relaxed);
        self.entry_count.0.fetch_sub(1, AtomicOrdering::Relaxed);
        true
    }

    /// 0-based ascending rank.
    pub fn zrank(&self, member: &[u8]) -> Option<usize> {
        let guard = self.inner.read().unwrap_or_else(|e| e.into_inner());
        let &score = guard.scores.get(member)?;
        let ord = OrderedScore::new(score).ok()?;
        let (key_arc, _) = guard.scores.get_key_value(member)?;
        let target = (ord, Arc::clone(key_arc));
        let rank = guard
            .ordered
            .range((Bound::Unbounded, Bound::Excluded(target)))
            .count();
        Some(rank)
    }

    /// 0-based descending rank.
    pub fn zrevrank(&self, member: &[u8]) -> Option<usize> {
        let guard = self.inner.read().unwrap_or_else(|e| e.into_inner());
        let &score = guard.scores.get(member)?;
        let ord = OrderedScore::new(score).ok()?;
        let (key_arc, _) = guard.scores.get_key_value(member)?;
        let target = (ord, Arc::clone(key_arc));
        let rev_rank = guard
            .ordered
            .range((Bound::Excluded(target), Bound::Unbounded))
            .count();
        Some(rev_rank)
    }

    /// Inclusive 0-based ascending range `[start, stop]` capped at `max_items`.
    pub fn zrange(&self, start: usize, stop: usize, max_items: usize) -> Vec<ZSetEntry> {
        if start > stop || max_items == 0 {
            return Vec::new();
        }
        let count = (stop - start).saturating_add(1).min(max_items);
        let guard = self.inner.read().unwrap_or_else(|e| e.into_inner());
        guard
            .ordered
            .iter()
            .skip(start)
            .take(count)
            .map(|(s, k)| (Arc::clone(k), s.0))
            .collect()
    }

    /// Inclusive 0-based descending range `[start, stop]` capped at `max_items`.
    pub fn zrevrange(&self, start: usize, stop: usize, max_items: usize) -> Vec<ZSetEntry> {
        if start > stop || max_items == 0 {
            return Vec::new();
        }
        let count = (stop - start).saturating_add(1).min(max_items);
        let guard = self.inner.read().unwrap_or_else(|e| e.into_inner());
        guard
            .ordered
            .iter()
            .rev()
            .skip(start)
            .take(count)
            .map(|(s, k)| (Arc::clone(k), s.0))
            .collect()
    }

    /// Score-bounded ascending scan `[min_score, max_score]` capped at `limit`.
    pub fn zrange_by_score(
        &self,
        min_score: f64,
        max_score: f64,
        limit: usize,
    ) -> Result<Vec<ZSetEntry>, String> {
        let min_ord = OrderedScore::new(min_score)?;
        let max_ord = OrderedScore::new(max_score)?;
        if min_ord > max_ord || limit == 0 {
            return Ok(Vec::new());
        }
        let guard = self.inner.read().unwrap_or_else(|e| e.into_inner());
        let lo: (OrderedScore, Arc<[u8]>) = (min_ord, Arc::from(&[][..]));
        let out = guard
            .ordered
            .range((Bound::Included(lo), Bound::Unbounded))
            .take_while(|(s, _)| *s <= max_ord)
            .take(limit)
            .map(|(s, k)| (Arc::clone(k), s.0))
            .collect();
        Ok(out)
    }

    pub fn clear(&self) -> usize {
        let mut guard = self.inner.write().unwrap_or_else(|e| e.into_inner());
        let removed = guard.scores.len();
        guard.scores.clear();
        guard.ordered.clear();
        self.used_bytes.0.store(0, AtomicOrdering::Relaxed);
        self.entry_count.0.store(0, AtomicOrdering::Relaxed);
        removed
    }
}

fn error_msg(e: Error) -> String {
    match e {
        Error::Full => "table entry limit reached",
        Error::ByteLimit => "table byte limit reached",
        Error::VersionExhausted => "table revisions exhausted",
        Error::Overflow => "table counter overflow",
        Error::InvalidCounter => "invalid counter",
    }
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zset_leaderboard_ops_and_quotas() {
        let z = ZSetTable::new(16, 1024);
        assert!(z.zadd(b"alice", 100.0).unwrap());
        assert!(z.zadd(b"bob", 250.5).unwrap());
        assert!(z.zadd(b"carol", 180.0).unwrap());
        assert!(!z.zadd(b"alice", 200.0).unwrap());
        assert_eq!(z.len(), 3);
        assert_eq!(z.zscore(b"alice"), Some(200.0));
        assert_eq!(z.zincrby(b"carol", 100.0).unwrap(), 280.0);
        // Descending order: carol(280), bob(250.5), alice(200)
        assert_eq!(z.zrevrank(b"carol"), Some(0));
        assert_eq!(z.zrevrank(b"bob"), Some(1));
        assert_eq!(z.zrevrank(b"alice"), Some(2));
        assert_eq!(z.zrank(b"alice"), Some(0));

        let top2 = z.zrevrange(0, 1, 10);
        assert_eq!(top2.len(), 2);
        assert_eq!(&*top2[0].0, b"carol");
        assert_eq!(&*top2[1].0, b"bob");

        let mid = z.zrange_by_score(190.0, 260.0, 10).unwrap();
        assert_eq!(mid.len(), 2);
        assert_eq!(&*mid[0].0, b"alice");
        assert_eq!(&*mid[1].0, b"bob");

        assert!(z.zrem(b"bob"));
        assert_eq!(z.len(), 2);
        assert!(z.zadd(b"nan_test", f64::NAN).is_err());
        assert_eq!(z.clear(), 2);
        assert_eq!(z.used_bytes(), 0);
    }
}
