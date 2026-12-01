//! Redis-style sorted set table (`ZSetTable`) with O(1) `zscore` and
//! **O(log N)** `zadd`/`zincrby`/`zrem`/`zrank`/`zrevrank`/`zrange`/`zrevrange`/`zrange_by_score`
//! backed by a safe Order-Statistic Treap + `FastBuildHasher` score map.
//!
//! Kept strictly separate from the four lean Erlang ETS tables so ETS hot paths
//! pay zero extra metadata or indirection cost.

use crate::fast_hash::FastBuildHasher;
use crate::snapshots::Error;
use std::cmp::Ordering;
use std::collections::HashMap;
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

/// Safe Order-Statistic Treap node maintaining exact subtree `size` for O(log N)
/// rank queries (`zrank`/`zrevrank`) and rank-slice queries (`zrange`/`zrevrange`).
struct TreapNode {
    score: OrderedScore,
    member: Arc<[u8]>,
    priority: u64,
    size: usize,
    left: Option<Box<TreapNode>>,
    right: Option<Box<TreapNode>>,
}

impl TreapNode {
    fn new(score: OrderedScore, member: Arc<[u8]>, priority: u64) -> Box<Self> {
        Box::new(Self {
            score,
            member,
            priority,
            size: 1,
            left: None,
            right: None,
        })
    }

    #[inline]
    fn subtree_size(node: &Option<Box<Self>>) -> usize {
        node.as_ref().map_or(0, |n| n.size)
    }

    #[inline]
    fn update(&mut self) {
        self.size = 1 + Self::subtree_size(&self.left) + Self::subtree_size(&self.right);
    }

    #[inline]
    fn cmp_key(&self, score: OrderedScore, member: &[u8]) -> Ordering {
        self.score.cmp(&score).then_with(|| self.member.as_ref().cmp(member))
    }

    fn split(
        root: Option<Box<Self>>,
        score: OrderedScore,
        member: &[u8],
    ) -> (Option<Box<Self>>, Option<Box<Self>>) {
        let Some(mut node) = root else {
            return (None, None);
        };
        if node.cmp_key(score, member) == Ordering::Less {
            let (rl, rr) = Self::split(node.right.take(), score, member);
            node.right = rl;
            node.update();
            (Some(node), rr)
        } else {
            let (ll, lr) = Self::split(node.left.take(), score, member);
            node.left = lr;
            node.update();
            (ll, Some(node))
        }
    }

    fn merge(a: Option<Box<Self>>, b: Option<Box<Self>>) -> Option<Box<Self>> {
        match (a, b) {
            (None, r) => r,
            (l, None) => l,
            (Some(mut l), Some(mut r)) => {
                if l.priority >= r.priority {
                    l.right = Self::merge(l.right.take(), Some(r));
                    l.update();
                    Some(l)
                } else {
                    r.left = Self::merge(Some(l), r.left.take());
                    r.update();
                    Some(r)
                }
            }
        }
    }

    fn insert(root: Option<Box<Self>>, new_node: Box<Self>) -> Option<Box<Self>> {
        let (left, right) = Self::split(root, new_node.score, &new_node.member);
        Self::merge(Self::merge(left, Some(new_node)), right)
    }

    fn remove(root: Option<Box<Self>>, score: OrderedScore, member: &[u8]) -> Option<Box<Self>> {
        let mut node = root?;
        match node.cmp_key(score, member) {
            Ordering::Equal => Self::merge(node.left.take(), node.right.take()),
            Ordering::Greater => {
                node.left = Self::remove(node.left.take(), score, member);
                node.update();
                Some(node)
            }
            Ordering::Less => {
                node.right = Self::remove(node.right.take(), score, member);
                node.update();
                Some(node)
            }
        }
    }

    /// Strict O(log N) ascending 0-based rank.
    fn rank(root: &Option<Box<Self>>, score: OrderedScore, member: &[u8]) -> Option<usize> {
        let mut cur = root.as_ref();
        let mut acc = 0usize;
        while let Some(node) = cur {
            match node.cmp_key(score, member) {
                Ordering::Equal => return Some(acc + Self::subtree_size(&node.left)),
                Ordering::Greater => cur = node.left.as_ref(),
                Ordering::Less => {
                    acc += Self::subtree_size(&node.left) + 1;
                    cur = node.right.as_ref();
                }
            }
        }
        None
    }

    /// Strict O(log N + K) ascending range `[start, stop]` (inclusive, 0-based).
    fn collect_range_asc(
        node: &Option<Box<Self>>,
        base_rank: usize,
        start: usize,
        stop: usize,
        limit: usize,
        out: &mut Vec<ZSetEntry>,
    ) {
        let Some(n) = node.as_ref() else {
            return;
        };
        if out.len() >= limit {
            return;
        }
        let end_rank = base_rank + n.size - 1;
        if end_rank < start || base_rank > stop {
            return;
        }
        let left_size = Self::subtree_size(&n.left);
        let my_rank = base_rank + left_size;
        if start < my_rank {
            Self::collect_range_asc(&n.left, base_rank, start, stop, limit, out);
        }
        if out.len() < limit && my_rank >= start && my_rank <= stop {
            out.push((Arc::clone(&n.member), n.score.0));
        }
        if out.len() < limit && stop > my_rank {
            Self::collect_range_asc(&n.right, my_rank + 1, start, stop, limit, out);
        }
    }

    /// Strict O(log N + K) descending range `[start, stop]` (inclusive, 0-based from highest).
    fn collect_range_desc(
        node: &Option<Box<Self>>,
        base_rank: usize,
        start: usize,
        stop: usize,
        limit: usize,
        out: &mut Vec<ZSetEntry>,
    ) {
        let Some(n) = node.as_ref() else {
            return;
        };
        if out.len() >= limit {
            return;
        }
        let end_rank = base_rank + n.size - 1;
        if end_rank < start || base_rank > stop {
            return;
        }
        let right_size = Self::subtree_size(&n.right);
        let my_rank = base_rank + right_size;
        if start < my_rank {
            Self::collect_range_desc(&n.right, base_rank, start, stop, limit, out);
        }
        if out.len() < limit && my_rank >= start && my_rank <= stop {
            out.push((Arc::clone(&n.member), n.score.0));
        }
        if out.len() < limit && stop > my_rank {
            Self::collect_range_desc(&n.left, my_rank + 1, start, stop, limit, out);
        }
    }

    /// Strict O(log N + K) score-bounded ascending range `[min_ord, max_ord]`.
    fn collect_by_score(
        node: &Option<Box<Self>>,
        min_ord: OrderedScore,
        max_ord: OrderedScore,
        limit: usize,
        out: &mut Vec<ZSetEntry>,
    ) {
        let Some(n) = node.as_ref() else {
            return;
        };
        if out.len() >= limit {
            return;
        }
        if n.score >= min_ord {
            Self::collect_by_score(&n.left, min_ord, max_ord, limit, out);
        }
        if out.len() < limit && n.score >= min_ord && n.score <= max_ord {
            out.push((Arc::clone(&n.member), n.score.0));
        }
        if out.len() < limit && n.score <= max_ord {
            Self::collect_by_score(&n.right, min_ord, max_ord, limit, out);
        }
    }
}

struct ZSetInner {
    scores: HashMap<Arc<[u8]>, f64, FastBuildHasher>,
    root: Option<Box<TreapNode>>,
    rng_state: u64,
}

impl ZSetInner {
    #[inline]
    fn next_priority(&mut self) -> u64 {
        let mut x = self.rng_state;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.rng_state = x;
        x
    }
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
                root: None,
                rng_state: 0x9e37_79b9_7f4a_7c15,
            }),
            max_entries: max_entries.max(1),
            max_bytes: max_bytes.max(1),
            used_bytes: CachePadded(AtomicUsize::new(0)),
            entry_count: CachePadded(AtomicUsize::new(0)),
        }
    }

    pub fn len(&self) -> usize {
        self.entry_count.0.load(AtomicOrdering::Acquire)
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
        self.used_bytes.0.load(AtomicOrdering::Acquire)
    }

    pub fn zadd(&self, member: &[u8], score: f64) -> Result<bool, String> {
        let ord = OrderedScore::new(score)?;
        let mut guard = self.inner.write().unwrap_or_else(|e| e.into_inner());
        if let Some(&old_score) = guard.scores.get(member) {
            let old_ord = OrderedScore::new(old_score)?;
            if old_ord != ord {
                if let Some((key_arc, _)) = guard.scores.get_key_value(member) {
                    let key_arc = Arc::clone(key_arc);
                    let root = guard.root.take();
                    let removed = TreapNode::remove(root, old_ord, &key_arc);
                    let prio = guard.next_priority();
                    guard.root = TreapNode::insert(
                        removed,
                        TreapNode::new(ord, Arc::clone(&key_arc), prio),
                    );
                    guard.scores.insert(key_arc, ord.0);
                }
            }
            return Ok(false);
        }

        if guard.scores.len() >= self.max_entries {
            return Err(error_msg(Error::Full));
        }
        let delta = member.len().saturating_add(8);
        let cur_bytes = self.used_bytes.0.load(AtomicOrdering::Acquire);
        if cur_bytes.saturating_add(delta) > self.max_bytes {
            return Err(error_msg(Error::ByteLimit));
        }
        let key_arc: Arc<[u8]> = Arc::from(member);
        let prio = guard.next_priority();
        let root = guard.root.take();
        guard.root = TreapNode::insert(root, TreapNode::new(ord, Arc::clone(&key_arc), prio));
        guard.scores.insert(key_arc, ord.0);
        self.used_bytes.0.fetch_add(delta, AtomicOrdering::Release);
        self.entry_count.0.fetch_add(1, AtomicOrdering::Release);
        Ok(true)
    }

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
                    let root = guard.root.take();
                    let removed = TreapNode::remove(root, old_ord, &key_arc);
                    let prio = guard.next_priority();
                    guard.root = TreapNode::insert(
                        removed,
                        TreapNode::new(new_ord, Arc::clone(&key_arc), prio),
                    );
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
        let cur_bytes = self.used_bytes.0.load(AtomicOrdering::Acquire);
        if cur_bytes.saturating_add(bytes_delta) > self.max_bytes {
            return Err(error_msg(Error::ByteLimit));
        }
        let key_arc: Arc<[u8]> = Arc::from(member);
        let prio = guard.next_priority();
        let root = guard.root.take();
        guard.root = TreapNode::insert(root, TreapNode::new(new_ord, Arc::clone(&key_arc), prio));
        guard.scores.insert(key_arc, new_ord.0);
        self.used_bytes.0.fetch_add(bytes_delta, AtomicOrdering::Release);
        self.entry_count.0.fetch_add(1, AtomicOrdering::Release);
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
            let root = guard.root.take();
            guard.root = TreapNode::remove(root, old_ord, &key_arc);
        }
        let bytes_delta = key_arc.len().saturating_add(8);
        self.used_bytes.0.fetch_sub(bytes_delta, AtomicOrdering::Release);
        self.entry_count.0.fetch_sub(1, AtomicOrdering::Release);
        true
    }

    /// Strict O(log N) 0-based ascending rank.
    pub fn zrank(&self, member: &[u8]) -> Option<usize> {
        let guard = self.inner.read().unwrap_or_else(|e| e.into_inner());
        let &score = guard.scores.get(member)?;
        let ord = OrderedScore::new(score).ok()?;
        TreapNode::rank(&guard.root, ord, member)
    }

    /// Strict O(log N) 0-based descending rank.
    pub fn zrevrank(&self, member: &[u8]) -> Option<usize> {
        let guard = self.inner.read().unwrap_or_else(|e| e.into_inner());
        let &score = guard.scores.get(member)?;
        let ord = OrderedScore::new(score).ok()?;
        let asc = TreapNode::rank(&guard.root, ord, member)?;
        let total = TreapNode::subtree_size(&guard.root);
        total.checked_sub(1)?.checked_sub(asc)
    }

    /// Strict O(log N + K) inclusive 0-based ascending range `[start, stop]`.
    pub fn zrange(&self, start: usize, stop: usize, max_items: usize) -> Vec<ZSetEntry> {
        if start > stop || max_items == 0 {
            return Vec::new();
        }
        let limit = (stop - start).saturating_add(1).min(max_items);
        let guard = self.inner.read().unwrap_or_else(|e| e.into_inner());
        let mut out = Vec::with_capacity(limit.min(256));
        TreapNode::collect_range_asc(&guard.root, 0, start, stop, limit, &mut out);
        out
    }

    /// Strict O(log N + K) inclusive 0-based descending range `[start, stop]`.
    pub fn zrevrange(&self, start: usize, stop: usize, max_items: usize) -> Vec<ZSetEntry> {
        if start > stop || max_items == 0 {
            return Vec::new();
        }
        let limit = (stop - start).saturating_add(1).min(max_items);
        let guard = self.inner.read().unwrap_or_else(|e| e.into_inner());
        let mut out = Vec::with_capacity(limit.min(256));
        TreapNode::collect_range_desc(&guard.root, 0, start, stop, limit, &mut out);
        out
    }

    /// Strict O(log N + K) score-bounded ascending scan `[min_score, max_score]`.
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
        let mut out = Vec::with_capacity(limit.min(256));
        TreapNode::collect_by_score(&guard.root, min_ord, max_ord, limit, &mut out);
        Ok(out)
    }

    pub fn clear(&self) -> usize {
        let (drained_scores, drained_root, removed) = {
            let mut guard = self.inner.write().unwrap_or_else(|e| e.into_inner());
            let removed = guard.scores.len();
            let scores = std::mem::replace(
                &mut guard.scores,
                HashMap::with_hasher(FastBuildHasher::new()),
            );
            let root = guard.root.take();
            self.used_bytes.0.store(0, AtomicOrdering::Release);
            self.entry_count.0.store(0, AtomicOrdering::Release);
            (scores, root, removed)
        };
        // Drop off lock
        drop(drained_root);
        drop(drained_scores);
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
        // Descending: carol(280), bob(250.5), alice(200)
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

    #[test]
    fn zset_order_statistic_treap_large_rank_and_slice_accuracy() {
        let n = 2000usize;
        let z = ZSetTable::new(n * 2, 1024 * 1024);
        for i in 0..n {
            let k = format!("player:{i:05}");
            // Distinct scores in shuffled order
            let score = ((i * 7919) % n) as f64;
            assert!(z.zadd(k.as_bytes(), score).unwrap());
        }
        assert_eq!(z.len(), n);
        for i in 0..n {
            let k = format!("player:{i:05}");
            let expected_asc = (i * 7919) % n;
            assert_eq!(z.zrank(k.as_bytes()), Some(expected_asc));
            assert_eq!(z.zrevrank(k.as_bytes()), Some(n - 1 - expected_asc));
        }
        let slice = z.zrange(500, 509, 20);
        assert_eq!(slice.len(), 10);
        for (offset, (_, score)) in slice.iter().enumerate() {
            assert_eq!(*score, (500 + offset) as f64);
        }
        let rev_slice = z.zrevrange(0, 9, 20);
        assert_eq!(rev_slice.len(), 10);
        for (offset, (_, score)) in rev_slice.iter().enumerate() {
            assert_eq!(*score, (n - 1 - offset) as f64);
        }
    }
}
