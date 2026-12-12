//! Redis-style sorted set table (`ZSetTable`) with O(1) `zscore` and
//! **O(log N)** `zadd`/`zincrby`/`zrem`/`zrank`/`zrevrank`/`zrange`/`zrevrange`/`zrange_by_score`
//! backed by a safe Order-Statistic Treap + `FastBuildHasher` score map.
//!
//! Kept strictly separate from the four lean Erlang ETS tables so ETS hot paths
//! pay zero extra metadata or indirection cost.

use crate::fast_hash::FastBuildHasher;
use crate::small_bytes::SmallBytes;
use crate::snapshots::Error;
use std::cmp::Ordering;
use std::collections::{hash_map::RandomState, HashMap};
use std::hash::BuildHasher;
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
    member: SmallBytes,
    priority: u64,
    size: usize,
    left: Option<Box<TreapNode>>,
    right: Option<Box<TreapNode>>,
}

impl Drop for TreapNode {
    fn drop(&mut self) {
        let mut stack = Vec::new();
        if let Some(l) = self.left.take() {
            stack.push(l);
        }
        if let Some(r) = self.right.take() {
            stack.push(r);
        }
        while let Some(mut node) = stack.pop() {
            if let Some(l) = node.left.take() {
                stack.push(l);
            }
            if let Some(r) = node.right.take() {
                stack.push(r);
            }
        }
    }
}

impl TreapNode {
    fn new(score: OrderedScore, member: SmallBytes, priority: u64) -> Box<Self> {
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
        self.score
            .cmp(&score)
            .then_with(|| self.member.as_ref().cmp(member))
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
        let Some(mut node) = root else {
            return Some(new_node);
        };
        if new_node.priority >= node.priority {
            let mut new_node = new_node;
            (new_node.left, new_node.right) =
                Self::split(Some(node), new_node.score, &new_node.member);
            new_node.update();
            return Some(new_node);
        }
        if node.cmp_key(new_node.score, &new_node.member) == Ordering::Less {
            node.right = Self::insert(node.right.take(), new_node);
        } else {
            node.left = Self::insert(node.left.take(), new_node);
        }
        node.update();
        Some(node)
    }

    // Keep the allocation and the random priority when changing a member's score.
    fn take(root: &mut Option<Box<Self>>, score: OrderedScore, member: &[u8]) -> Option<Box<Self>> {
        let node = root.as_mut()?;
        let taken = match node.cmp_key(score, member) {
            Ordering::Equal => {
                let mut found = root.take().unwrap();
                *root = Self::merge(found.left.take(), found.right.take());
                found.size = 1;
                return Some(found);
            }
            Ordering::Greater => Self::take(&mut node.left, score, member),
            Ordering::Less => Self::take(&mut node.right, score, member),
        };
        node.update();
        taken
    }

    /// Fast path for `move_score`: if `(new, member)` remains strictly between
    /// the node's BST predecessor and successor, update `node.score` in place
    /// in a single iterative O(log N) walk without `take`/`merge`/`split`/`insert`.
    fn try_update_score_in_place(
        root: &mut Option<Box<Self>>,
        member: &[u8],
        old: OrderedScore,
        new: OrderedScore,
    ) -> bool {
        let increasing = match new.cmp(&old) {
            Ordering::Greater => true,
            Ordering::Less => false,
            Ordering::Equal => return true,
        };
        let mut cur = root.as_deref_mut();
        while let Some(node) = cur {
            match node.cmp_key(old, member) {
                Ordering::Equal => {
                    if increasing {
                        if let Some(mut succ) = node.right.as_deref() {
                            while let Some(left) = succ.left.as_deref() {
                                succ = left;
                            }
                            if succ.cmp_key(new, member) != Ordering::Greater {
                                return false;
                            }
                        }
                    } else if let Some(mut pred) = node.left.as_deref() {
                        while let Some(right) = pred.right.as_deref() {
                            pred = right;
                        }
                        if pred.cmp_key(new, member) != Ordering::Less {
                            return false;
                        }
                    }
                    node.score = new;
                    return true;
                }
                Ordering::Greater => {
                    if increasing && node.cmp_key(new, member) != Ordering::Greater {
                        return false;
                    }
                    cur = node.left.as_deref_mut();
                }
                Ordering::Less => {
                    if !increasing && node.cmp_key(new, member) != Ordering::Less {
                        return false;
                    }
                    cur = node.right.as_deref_mut();
                }
            }
        }
        false
    }

    /// Expected O(log N) ascending 0-based rank.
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

    /// Expected O(log N + K) iterative ascending range `[start, stop]` (inclusive, 0-based).
    fn collect_range_asc(
        node: &Option<Box<Self>>,
        base_rank: usize,
        start: usize,
        stop: usize,
        limit: usize,
        out: &mut Vec<ZSetEntry>,
    ) {
        let Some(root) = node.as_deref() else {
            return;
        };
        if limit == 0 || start > stop {
            return;
        }
        // Stack items: (node, base_rank, emit_self_only)
        let mut stack: Vec<(&Self, usize, bool)> = Vec::with_capacity(64);
        stack.push((root, base_rank, false));
        while let Some((n, base, emit_only)) = stack.pop() {
            if out.len() >= limit {
                break;
            }
            if emit_only {
                out.push((n.member.to_arc(), n.score.0));
                continue;
            }
            let end_rank = base + n.size - 1;
            if end_rank < start || base > stop {
                continue;
            }
            let left_size = Self::subtree_size(&n.left);
            let my_rank = base + left_size;
            // Push in reverse order (right, self, left) so LIFO visits left -> self -> right.
            if stop > my_rank {
                if let Some(r) = n.right.as_deref() {
                    stack.push((r, my_rank + 1, false));
                }
            }
            if my_rank >= start && my_rank <= stop {
                stack.push((n, my_rank, true));
            }
            if start < my_rank {
                if let Some(l) = n.left.as_deref() {
                    stack.push((l, base, false));
                }
            }
        }
    }

    /// Expected O(log N + K) iterative descending range `[start, stop]` (inclusive, 0-based).
    fn collect_range_desc(
        node: &Option<Box<Self>>,
        base_rank: usize,
        start: usize,
        stop: usize,
        limit: usize,
        out: &mut Vec<ZSetEntry>,
    ) {
        let Some(root) = node.as_deref() else {
            return;
        };
        if limit == 0 || start > stop {
            return;
        }
        let mut stack: Vec<(&Self, usize, bool)> = Vec::with_capacity(64);
        stack.push((root, base_rank, false));
        while let Some((n, base, emit_only)) = stack.pop() {
            if out.len() >= limit {
                break;
            }
            if emit_only {
                out.push((n.member.to_arc(), n.score.0));
                continue;
            }
            let end_rank = base + n.size - 1;
            if end_rank < start || base > stop {
                continue;
            }
            let right_size = Self::subtree_size(&n.right);
            let my_rank = base + right_size;
            if stop > my_rank {
                if let Some(l) = n.left.as_deref() {
                    stack.push((l, my_rank + 1, false));
                }
            }
            if my_rank >= start && my_rank <= stop {
                stack.push((n, my_rank, true));
            }
            if start < my_rank {
                if let Some(r) = n.right.as_deref() {
                    stack.push((r, base, false));
                }
            }
        }
    }

    /// Expected O(log N + K) score-bounded ascending range `[min_ord, max_ord]`.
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
            out.push((n.member.to_arc(), n.score.0));
        }
        if out.len() < limit && n.score <= max_ord {
            Self::collect_by_score(&n.right, min_ord, max_ord, limit, out);
        }
    }

    fn visit_range<E>(
        node: &Option<Box<Self>>,
        base_rank: usize,
        start: usize,
        stop: usize,
        limit: usize,
        reverse: bool,
        f: &mut impl FnMut(&SmallBytes, f64) -> Result<(), E>,
    ) -> Result<usize, E> {
        let Some(root) = node.as_deref() else {
            return Ok(0);
        };
        if limit == 0 || start > stop {
            return Ok(0);
        }
        let mut count = 0usize;
        let mut stack: Vec<(&Self, usize, bool)> = Vec::with_capacity(64);
        stack.push((root, base_rank, false));
        while let Some((n, base, emit_only)) = stack.pop() {
            if count >= limit {
                break;
            }
            if emit_only {
                f(&n.member, n.score.0)?;
                count += 1;
                continue;
            }
            let end_rank = base + n.size - 1;
            if end_rank < start || base > stop {
                continue;
            }
            if reverse {
                let right_size = Self::subtree_size(&n.right);
                let my_rank = base + right_size;
                if stop > my_rank {
                    if let Some(l) = n.left.as_deref() {
                        stack.push((l, my_rank + 1, false));
                    }
                }
                if my_rank >= start && my_rank <= stop {
                    stack.push((n, my_rank, true));
                }
                if start < my_rank {
                    if let Some(r) = n.right.as_deref() {
                        stack.push((r, base, false));
                    }
                }
            } else {
                let left_size = Self::subtree_size(&n.left);
                let my_rank = base + left_size;
                if stop > my_rank {
                    if let Some(r) = n.right.as_deref() {
                        stack.push((r, my_rank + 1, false));
                    }
                }
                if my_rank >= start && my_rank <= stop {
                    stack.push((n, my_rank, true));
                }
                if start < my_rank {
                    if let Some(l) = n.left.as_deref() {
                        stack.push((l, base, false));
                    }
                }
            }
        }
        Ok(count)
    }

    fn visit_by_score<E>(
        node: &Option<Box<Self>>,
        min_ord: OrderedScore,
        max_ord: OrderedScore,
        limit: usize,
        count: &mut usize,
        f: &mut impl FnMut(&SmallBytes, f64) -> Result<(), E>,
    ) -> Result<(), E> {
        let Some(n) = node.as_ref() else {
            return Ok(());
        };
        if *count >= limit {
            return Ok(());
        }
        if n.score >= min_ord {
            Self::visit_by_score(&n.left, min_ord, max_ord, limit, count, f)?;
        }
        if *count < limit && n.score >= min_ord && n.score <= max_ord {
            f(&n.member, n.score.0)?;
            *count += 1;
        }
        if *count < limit && n.score <= max_ord {
            Self::visit_by_score(&n.right, min_ord, max_ord, limit, count, f)?;
        }
        Ok(())
    }
}

struct ZSetInner {
    scores: HashMap<SmallBytes, f64, FastBuildHasher>,
    root: Option<Box<TreapNode>>,
    payload_bytes: usize,
    rng_state: u64,
}

impl ZSetInner {
    fn move_score(&mut self, member: &[u8], old: OrderedScore, new: OrderedScore) {
        if old == new {
            return;
        }
        if TreapNode::try_update_score_in_place(&mut self.root, member, old, new) {
            return;
        }
        let mut node =
            TreapNode::take(&mut self.root, old, member).expect("member has ranking node");
        node.score = new;
        self.root = TreapNode::insert(self.root.take(), node);
    }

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
                payload_bytes: 0,
                rng_state: RandomState::new().hash_one(0x9e37_79b9_7f4a_7c15u64) | 1,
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
        (
            self.inner
                .get_mut()
                .unwrap_or_else(|e| e.into_inner())
                .scores
                .capacity(),
            self.used_bytes(),
        )
    }

    pub fn used_bytes(&self) -> usize {
        self.used_bytes.0.load(AtomicOrdering::Acquire)
    }

    pub fn zadd(&self, member: &[u8], score: f64) -> Result<bool, String> {
        let ord = OrderedScore::new(score)?;
        let mut guard = self.inner.write().unwrap_or_else(|e| e.into_inner());
        if let Some(score) = guard.scores.get_mut(member) {
            let old = OrderedScore(*score);
            *score = ord.0;
            guard.move_score(member, old, ord);
            return Ok(false);
        }

        if guard.scores.len() >= self.max_entries {
            return Err(error_msg(Error::Full));
        }
        let delta = member.len().saturating_add(8);
        let new_bytes = guard.payload_bytes.saturating_add(delta);
        if new_bytes > self.max_bytes {
            return Err(error_msg(Error::ByteLimit));
        }
        let key_small = SmallBytes::from_slice(member);
        let prio = guard.next_priority();
        let root = guard.root.take();
        guard.root = TreapNode::insert(root, TreapNode::new(ord, key_small.clone(), prio));
        guard.scores.insert(key_small, ord.0);
        guard.payload_bytes = new_bytes;
        self.used_bytes.0.store(new_bytes, AtomicOrdering::Release);
        self.entry_count.0.store(guard.scores.len(), AtomicOrdering::Release);
        Ok(true)
    }

    pub fn zincrby(&self, member: &[u8], delta: f64) -> Result<f64, String> {
        if delta.is_nan() {
            return Err("zset delta cannot be NaN".into());
        }
        let mut guard = self.inner.write().unwrap_or_else(|e| e.into_inner());
        if let Some(score) = guard.scores.get_mut(member) {
            let old = OrderedScore(*score);
            let updated = OrderedScore::new(*score + delta)?;
            *score = updated.0;
            guard.move_score(member, old, updated);
            return Ok(updated.0);
        }

        let new_ord = OrderedScore::new(delta)?;
        if guard.scores.len() >= self.max_entries {
            return Err(error_msg(Error::Full));
        }
        let bytes_delta = member.len().saturating_add(8);
        let new_bytes = guard.payload_bytes.saturating_add(bytes_delta);
        if new_bytes > self.max_bytes {
            return Err(error_msg(Error::ByteLimit));
        }
        let key_small = SmallBytes::from_slice(member);
        let prio = guard.next_priority();
        let root = guard.root.take();
        guard.root = TreapNode::insert(root, TreapNode::new(new_ord, key_small.clone(), prio));
        guard.scores.insert(key_small, new_ord.0);
        guard.payload_bytes = new_bytes;
        self.used_bytes.0.store(new_bytes, AtomicOrdering::Release);
        self.entry_count.0.store(guard.scores.len(), AtomicOrdering::Release);
        Ok(new_ord.0)
    }

    pub fn zscore(&self, member: &[u8]) -> Option<f64> {
        let guard = self.inner.read().unwrap_or_else(|e| e.into_inner());
        guard.scores.get(member).copied()
    }

    pub fn zrem(&self, member: &[u8]) -> bool {
        let mut guard = self.inner.write().unwrap_or_else(|e| e.into_inner());
        let Some((key_small, old_score)) = guard.scores.remove_entry(member) else {
            return false;
        };
        TreapNode::take(&mut guard.root, OrderedScore(old_score), &key_small);
        if guard.scores.len() <= 256 && guard.scores.capacity() >= 8192 {
            guard.scores.shrink_to_fit();
        }
        let bytes_delta = key_small.len().saturating_add(8);
        guard.payload_bytes -= bytes_delta;
        self.used_bytes
            .0
            .store(guard.payload_bytes, AtomicOrdering::Release);
        self.entry_count
            .0
            .store(guard.scores.len(), AtomicOrdering::Release);
        true
    }

    /// Expected O(log N) 0-based ascending rank.
    pub fn zrank(&self, member: &[u8]) -> Option<usize> {
        let guard = self.inner.read().unwrap_or_else(|e| e.into_inner());
        let &score = guard.scores.get(member)?;
        let ord = OrderedScore::new(score).ok()?;
        TreapNode::rank(&guard.root, ord, member)
    }

    /// Expected O(log N) 0-based descending rank.
    pub fn zrevrank(&self, member: &[u8]) -> Option<usize> {
        let guard = self.inner.read().unwrap_or_else(|e| e.into_inner());
        let &score = guard.scores.get(member)?;
        let ord = OrderedScore::new(score).ok()?;
        let asc = TreapNode::rank(&guard.root, ord, member)?;
        let total = TreapNode::subtree_size(&guard.root);
        total.checked_sub(1)?.checked_sub(asc)
    }

    /// Page by rank without copying complete member binaries or waiting for a writer.
    pub fn preview(&self,cursor:u64,limit:usize)->Option<(Option<u64>,Vec<crate::snapshots::RowPreview>)>{
        let start=usize::try_from(cursor).ok()?;let limit=limit.clamp(1,64);
        let guard=self.inner.try_read().ok()?;let mut members=Vec::with_capacity(limit);
        TreapNode::collect_range_asc(&guard.root,0,start,start.saturating_add(limit-1),limit,&mut members);
        let end=start.saturating_add(members.len());let next=(end<guard.scores.len()).then_some(end as u64);
        drop(guard);
        let rows=members.into_iter().map(|(member,score)|crate::snapshots::RowPreview::from_slices(&member,score.to_string().as_bytes())).collect();
        Some((next,rows))
    }
    /// Expected O(log N + K) inclusive 0-based ascending range `[start, stop]`.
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

    /// Expected O(log N + K) inclusive 0-based descending range `[start, stop]`.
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

    /// Expected O(log N + K) score-bounded ascending scan `[min_score, max_score]`.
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

    pub fn zrange_for_each<E>(
        &self,
        start: usize,
        stop: usize,
        max_items: usize,
        reverse: bool,
        mut f: impl FnMut(&SmallBytes, f64) -> Result<(), E>,
    ) -> Result<usize, E> {
        if start > stop || max_items == 0 {
            return Ok(0);
        }
        let limit = (stop - start).saturating_add(1).min(max_items);
        let guard = self.inner.read().unwrap_or_else(|e| e.into_inner());
        TreapNode::visit_range(&guard.root, 0, start, stop, limit, reverse, &mut f)
    }

    pub fn zrange_by_score_for_each<E>(
        &self,
        min_score: f64,
        max_score: f64,
        limit: usize,
        mut f: impl FnMut(&SmallBytes, f64) -> Result<(), E>,
    ) -> Result<usize, Result<String, E>> {
        let min_ord = OrderedScore::new(min_score).map_err(Ok)?;
        let max_ord = OrderedScore::new(max_score).map_err(Ok)?;
        if min_ord > max_ord || limit == 0 {
            return Ok(0);
        }
        let guard = self.inner.read().unwrap_or_else(|e| e.into_inner());
        let mut count = 0usize;
        TreapNode::visit_by_score(&guard.root, min_ord, max_ord, limit, &mut count, &mut f)
            .map_err(Err)?;
        Ok(count)
    }

    pub fn clear(&self) -> usize {
        self.clear_detached().0
    }

    pub fn clear_detached(&self) -> (usize, Vec<Box<dyn std::any::Any + Send>>) {
        let (drained_scores, drained_root, removed) = {
            let mut guard = self.inner.write().unwrap_or_else(|e| e.into_inner());
            let removed = guard.scores.len();
            let scores = std::mem::replace(
                &mut guard.scores,
                HashMap::with_hasher(FastBuildHasher::new()),
            );
            let root = guard.root.take();
            guard.payload_bytes = 0;
            self.used_bytes.0.store(0, AtomicOrdering::Release);
            self.entry_count.0.store(0, AtomicOrdering::Release);
            (scores, root, removed)
        };
        if drained_scores.capacity() == 0 {
            return (0, Vec::new());
        }
        (removed, vec![Box::new((drained_root, drained_scores))])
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
    fn invalid_increment_preserves_both_score_indexes() {
        let table = ZSetTable::new(2, 64);
        table.zadd(b"a", f64::INFINITY).unwrap();
        table.zadd(b"b", -0.0).unwrap();
        assert!(table.zincrby(b"a", f64::NEG_INFINITY).is_err());
        assert_eq!(table.zscore(b"a"), Some(f64::INFINITY));
        assert_eq!(table.zrank(b"a"), Some(1));
        assert_eq!(table.zscore(b"b").unwrap().to_bits(), 0);
        assert_eq!(table.zincrby(b"b", 2.0).unwrap(), 2.0);
        assert_eq!(table.zrank(b"b"), Some(0));
    }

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

    #[test]
    fn aud09_per_table_seed_and_randomized_differential_against_btreeset() {
        use std::collections::{BTreeSet, HashMap as StdMap};
        let z = ZSetTable::new(4096, 1024 * 1024);
        let z_other = ZSetTable::new(16, 1024);
        let s1 = z.inner.read().unwrap().rng_state;
        let s2 = z_other.inner.read().unwrap().rng_state;
        assert_ne!(s1, 0);
        assert_ne!(s2, 0);

        let mut ref_scores: StdMap<Vec<u8>, f64> = StdMap::new();
        let mut ref_order: BTreeSet<(OrderedScore, Vec<u8>)> = BTreeSet::new();
        let mut rng: u64 = 0xfeed_face_cafe_beef;
        let mut next_u64 = || {
            rng ^= rng << 13;
            rng ^= rng >> 7;
            rng ^= rng << 17;
            rng
        };

        for step in 0..1500usize {
            let id = (next_u64() % 200) as usize;
            let key = format!("player:{id:03}").into_bytes();
            let op = next_u64() % 10;
            if op < 7 {
                // Include frequent duplicate scores to stress tie-breaking by member bytes.
                let score = ((next_u64() % 40) as f64) - 10.0;
                z.zadd(&key, score).unwrap();
                if let Some(old) = ref_scores.insert(key.clone(), score) {
                    ref_order.remove(&(OrderedScore(old), key.clone()));
                }
                ref_order.insert((OrderedScore(score), key));
            } else {
                let removed_z = z.zrem(&key);
                let removed_ref = if let Some(old) = ref_scores.remove(&key) {
                    ref_order.remove(&(OrderedScore(old), key));
                    true
                } else {
                    false
                };
                assert_eq!(removed_z, removed_ref, "step {step}");
            }
            assert_eq!(z.len(), ref_order.len(), "step {step}");
            if step % 150 == 0 && !ref_order.is_empty() {
                let expected_asc: Vec<(Vec<u8>, f64)> =
                    ref_order.iter().map(|(s, m)| (m.clone(), s.0)).collect();
                let actual_asc: Vec<(Vec<u8>, f64)> = z
                    .zrange(0, expected_asc.len(), usize::MAX)
                    .into_iter()
                    .map(|(m, s)| (m.to_vec(), s))
                    .collect();
                assert_eq!(actual_asc, expected_asc, "zrange mismatch at step {step}");

                let mut expected_desc = expected_asc.clone();
                expected_desc.reverse();
                let actual_desc: Vec<(Vec<u8>, f64)> = z
                    .zrevrange(0, expected_desc.len(), usize::MAX)
                    .into_iter()
                    .map(|(m, s)| (m.to_vec(), s))
                    .collect();
                assert_eq!(
                    actual_desc, expected_desc,
                    "zrevrange mismatch at step {step}"
                );

                for (rank, (m, _)) in expected_asc.iter().enumerate() {
                    assert_eq!(z.zrank(m), Some(rank), "zrank mismatch at step {step}");
                }
            }
        }
    }

    #[test]
    fn zrange_and_by_score_for_each_match_materialized() {
        let t = ZSetTable::new(1024, 1024 * 1024);
        for i in 0..64u64 {
            let member = format!("member-with-long-payload-{i:04}");
            assert!(t.zadd(member.as_bytes(), (i % 17) as f64 * 1.5).unwrap());
        }
        let expected_asc = t.zrange(5, 30, 100);
        let mut got_asc = Vec::new();
        let n_asc = t.zrange_for_each::<()>(5, 30, 100, false, |m, s| {
            got_asc.push((m.to_arc(), s));
            Ok(())
        }).unwrap();
        assert_eq!(n_asc, expected_asc.len());
        assert_eq!(got_asc, expected_asc);

        let expected_desc = t.zrevrange(3, 25, 100);
        let mut got_desc = Vec::new();
        let n_desc = t.zrange_for_each::<()>(3, 25, 100, true, |m, s| {
            got_desc.push((m.to_arc(), s));
            Ok(())
        }).unwrap();
        assert_eq!(n_desc, expected_desc.len());
        assert_eq!(got_desc, expected_desc);

        let expected_score = t.zrange_by_score(3.0, 12.0, 20).unwrap();
        let mut got_score = Vec::new();
        let n_score = t.zrange_by_score_for_each::<()>(3.0, 12.0, 20, |m, s| {
            got_score.push((m.to_arc(), s));
            Ok(())
        }).unwrap();
        assert_eq!(n_score, expected_score.len());
        assert_eq!(got_score, expected_score);
    }

    #[test]
    fn zincrby_in_place_and_cross_neighbor_updates_preserve_order() {
        use std::collections::{BTreeSet, HashMap as StdMap};
        let z = ZSetTable::new(2048, 1024 * 1024);
        let mut ref_scores: StdMap<Vec<u8>, f64> = StdMap::new();
        let mut ref_order: BTreeSet<(OrderedScore, Vec<u8>)> = BTreeSet::new();

        for i in 1..=128u64 {
            let key = i.to_be_bytes().to_vec();
            let score = i as f64;
            assert!(z.zadd(&key, score).unwrap());
            ref_scores.insert(key.clone(), score);
            ref_order.insert((OrderedScore(score), key));
        }

        // Order-preserving +1.0 sweep (tie-broken by big-endian member bytes):
        // hits the in-place fast path on every single member.
        for i in 1..=128u64 {
            let key = i.to_be_bytes().to_vec();
            let old = ref_scores[&key];
            let updated = z.zincrby(&key, 1.0).unwrap();
            assert_eq!(updated, old + 1.0);
            ref_order.remove(&(OrderedScore(old), key.clone()));
            ref_scores.insert(key.clone(), updated);
            ref_order.insert((OrderedScore(updated), key));
        }

        // Order-preserving -0.25 reverse sweep (decreasing in-place path).
        for i in (1..=128u64).rev() {
            let key = i.to_be_bytes().to_vec();
            let old = ref_scores[&key];
            let updated = z.zincrby(&key, -0.25).unwrap();
            assert_eq!(updated, old - 0.25);
            ref_order.remove(&(OrderedScore(old), key.clone()));
            ref_scores.insert(key.clone(), updated);
            ref_order.insert((OrderedScore(updated), key));
        }

        // Mixed small (in-place) and large (cross-neighbor) +/- deltas.
        let deltas = [0.1, -0.1, 15.0, -30.0, 0.0, 0.5, -0.5, 64.0, -64.0];
        for (step, &delta) in deltas.iter().cycle().take(256).enumerate() {
            let i = ((step * 17) % 128 + 1) as u64;
            let key = i.to_be_bytes().to_vec();
            let old = ref_scores[&key];
            let updated = z.zincrby(&key, delta).unwrap();
            assert_eq!(updated, old + delta);
            ref_order.remove(&(OrderedScore(old), key.clone()));
            ref_scores.insert(key.clone(), updated);
            ref_order.insert((OrderedScore(updated), key));
        }

        let expected: Vec<(Vec<u8>, f64)> =
            ref_order.iter().map(|(s, m)| (m.clone(), s.0)).collect();
        let actual: Vec<(Vec<u8>, f64)> = z
            .zrange(0, expected.len(), usize::MAX)
            .into_iter()
            .map(|(m, s)| (m.to_vec(), s))
            .collect();
        assert_eq!(actual, expected);
        for (rank, (m, _)) in expected.iter().enumerate() {
            assert_eq!(z.zrank(m), Some(rank));
        }
    }
}
