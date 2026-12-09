//! Insertion-ordered map storage. The hash slots point into the entry array;
//! they are private runtime state and never appear in a value encoding.
//!
//! Entries are stored in a 4-way persistent radix tree (`EntryTree`) with inline
//! fixed-size node arrays and the hash/order index held behind `Arc<Index>`.
//! Unique owners mutate in place without copying; updating an existing key on a
//! shared (snapshot-retained) map path-copies only O(log_4 N) small inline nodes
//! and shares the index untouched.
use crate::sum_layout::{map_key, Value};
use std::collections::hash_map::RandomState;
use std::hash::BuildHasher;
use std::sync::{Arc, OnceLock};

pub const SMALL_MAP_LIMIT: usize = 8;
const EMPTY: u32 = 0;
const DELETED: u32 = u32::MAX;
const RADIX_BITS: u32 = 2;
const RADIX_SIZE: usize = 1 << RADIX_BITS;
const RADIX_MASK: usize = RADIX_SIZE - 1;
type Entry = (Value, Value);

#[derive(Clone)]
enum EntryNode {
    Small(Vec<Option<Entry>>),
    Leaf([Option<Entry>; RADIX_SIZE]),
    Branch([Option<Arc<EntryNode>>; RADIX_SIZE]),
}

impl EntryNode {
    #[inline]
    fn empty_leaf() -> Self {
        EntryNode::Leaf([const { None }; RADIX_SIZE])
    }

    #[inline]
    fn empty_branch() -> Self {
        EntryNode::Branch([const { None }; RADIX_SIZE])
    }

    fn storage_bytes(&self) -> usize {
        match self {
            EntryNode::Small(items) => {
                std::mem::size_of::<EntryNode>()
                    + items.capacity() * std::mem::size_of::<Option<Entry>>()
            }
            EntryNode::Leaf(_) => std::mem::size_of::<EntryNode>(),
            EntryNode::Branch(children) => {
                std::mem::size_of::<EntryNode>()
                    + children
                        .iter()
                        .flatten()
                        .map(|c| c.storage_bytes())
                        .sum::<usize>()
            }
        }
    }

    fn push_at(&mut self, index: usize, shift: u32, value: Option<Entry>) {
        match self {
            EntryNode::Small(items) => {
                debug_assert_eq!(shift, 0);
                items.push(value);
            }
            EntryNode::Leaf(items) => {
                debug_assert_eq!(shift, 0);
                items[index & RADIX_MASK] = value;
            }
            EntryNode::Branch(children) => {
                let sub = (index >> shift) & RADIX_MASK;
                let next_shift = shift - RADIX_BITS;
                if let Some(child) = children[sub].as_mut() {
                    Arc::make_mut(child).push_at(index, next_shift, value);
                } else {
                    let mut child = if next_shift == 0 {
                        Self::empty_leaf()
                    } else {
                        Self::empty_branch()
                    };
                    child.push_at(index, next_shift, value);
                    children[sub] = Some(Arc::new(child));
                }
            }
        }
    }

    fn collect_values_mut<'a>(&'a mut self, out: &mut Vec<&'a mut Value>) {
        match self {
            EntryNode::Small(items) => {
                for entry in items.iter_mut() {
                    if let Some((_, value)) = entry.as_mut() {
                        out.push(value);
                    }
                }
            }
            EntryNode::Leaf(items) => {
                for entry in items.iter_mut() {
                    if let Some((_, value)) = entry.as_mut() {
                        out.push(value);
                    }
                }
            }
            EntryNode::Branch(children) => {
                for child in children.iter_mut().flatten() {
                    Arc::make_mut(child).collect_values_mut(out);
                }
            }
        }
    }

    fn collect_some(&self, out: &mut Vec<Entry>) {
        match self {
            EntryNode::Small(items) => {
                for entry in items {
                    if let Some(pair) = entry {
                        out.push(pair.clone());
                    }
                }
            }
            EntryNode::Leaf(items) => {
                for entry in items {
                    if let Some(pair) = entry {
                        out.push(pair.clone());
                    }
                }
            }
            EntryNode::Branch(children) => {
                for child in children.iter().flatten() {
                    child.collect_some(out);
                }
            }
        }
    }
}

#[derive(Clone)]
struct EntryTree {
    root: Arc<EntryNode>,
    len: usize,
    shift: u32,
}

impl Default for EntryTree {
    fn default() -> Self {
        Self {
            root: Arc::new(EntryNode::Small(Vec::new())),
            len: 0,
            shift: 0,
        }
    }
}

impl EntryTree {
    #[inline]
    fn len(&self) -> usize {
        self.len
    }

    #[inline]
    fn is_empty(&self) -> bool {
        self.len == 0
    }

    #[inline]
    fn get(&self, index: usize) -> Option<&Option<Entry>> {
        if index >= self.len {
            return None;
        }
        let mut node: &EntryNode = &self.root;
        let mut shift = self.shift;
        loop {
            match node {
                EntryNode::Small(items) => return items.get(index),
                EntryNode::Leaf(items) => return items.get(index & RADIX_MASK),
                EntryNode::Branch(children) => {
                    let sub = (index >> shift) & RADIX_MASK;
                    node = children[sub].as_deref()?;
                    shift -= RADIX_BITS;
                }
            }
        }
    }

    #[inline]
    fn get_mut(&mut self, index: usize) -> Option<&mut Option<Entry>> {
        if index >= self.len {
            return None;
        }
        let mut node: &mut EntryNode = Arc::make_mut(&mut self.root);
        let mut shift = self.shift;
        loop {
            match node {
                EntryNode::Small(items) => return items.get_mut(index),
                EntryNode::Leaf(items) => return items.get_mut(index & RADIX_MASK),
                EntryNode::Branch(children) => {
                    let sub = (index >> shift) & RADIX_MASK;
                    node = Arc::make_mut(children[sub].as_mut()?);
                    shift -= RADIX_BITS;
                }
            }
        }
    }

    fn push(&mut self, value: Option<Entry>) {
        if matches!(self.root.as_ref(), EntryNode::Small(_)) {
            Arc::make_mut(&mut self.root).push_at(self.len, 0, value);
            self.len += 1;
            return;
        }
        let index = self.len;
        let capacity = RADIX_SIZE << self.shift;
        if index == capacity {
            let old_root = Arc::clone(&self.root);
            let mut branch = [const { None }; RADIX_SIZE];
            branch[0] = Some(old_root);
            self.root = Arc::new(EntryNode::Branch(branch));
            self.shift += RADIX_BITS;
        }
        let shift = self.shift;
        Arc::make_mut(&mut self.root).push_at(index, shift, value);
        self.len += 1;
    }

    fn remove_small(&mut self, index: usize) -> Option<Entry> {
        debug_assert_eq!(self.shift, 0);
        let EntryNode::Small(items) = Arc::make_mut(&mut self.root) else {
            unreachable!("small map is always a Small node");
        };
        let removed = items.remove(index);
        self.len = items.len();
        removed
    }

    fn from_entries(entries: Vec<Entry>) -> Self {
        let len = entries.len();
        if len <= SMALL_MAP_LIMIT {
            return Self {
                root: Arc::new(EntryNode::Small(entries.into_iter().map(Some).collect())),
                len,
                shift: 0,
            };
        }
        let mut level: Vec<Arc<EntryNode>> = Vec::with_capacity(len.div_ceil(RADIX_SIZE));
        let mut iter = entries.into_iter();
        loop {
            let mut arr = [const { None }; RADIX_SIZE];
            let mut count = 0;
            for slot in arr.iter_mut() {
                if let Some(entry) = iter.next() {
                    *slot = Some(entry);
                    count += 1;
                } else {
                    break;
                }
            }
            if count == 0 {
                break;
            }
            level.push(Arc::new(EntryNode::Leaf(arr)));
        }
        let mut shift = 0u32;
        while level.len() > 1 {
            shift += RADIX_BITS;
            let mut next = Vec::with_capacity(level.len().div_ceil(RADIX_SIZE));
            let mut liter = level.into_iter();
            loop {
                let mut arr = [const { None }; RADIX_SIZE];
                let mut count = 0;
                for slot in arr.iter_mut() {
                    if let Some(child) = liter.next() {
                        *slot = Some(child);
                        count += 1;
                    } else {
                        break;
                    }
                }
                if count == 0 {
                    break;
                }
                next.push(Arc::new(EntryNode::Branch(arr)));
            }
            level = next;
        }
        Self {
            root: level.into_iter().next().unwrap(),
            len,
            shift,
        }
    }

    fn compact_from(&self) -> Vec<Entry> {
        let mut out = Vec::with_capacity(self.len);
        self.root.collect_some(&mut out);
        out
    }

    fn storage_bytes(&self) -> usize {
        self.root.storage_bytes()
    }

    fn will_allocate_on_push(&self) -> bool {
        if let EntryNode::Small(items) = self.root.as_ref() {
            return items.len() == items.capacity();
        }
        if self.len == (RADIX_SIZE << self.shift) {
            return true;
        }
        if (self.len & RADIX_MASK) == 0 && self.len > 0 {
            return true;
        }
        false
    }
}

#[derive(Clone)]
struct OrderedMapInner {
    entries: EntryTree,
    index: Option<Arc<Index>>,
    unique_keys: bool,
}

impl Default for OrderedMapInner {
    fn default() -> Self {
        Self {
            entries: EntryTree::default(),
            index: None,
            unique_keys: true,
        }
    }
}

#[derive(Clone, Default)]
pub struct OrderedMap {
    inner: Option<Arc<OrderedMapInner>>,
}

#[derive(Clone)]
struct Index {
    slots: Vec<u32>,
    // Fenwick tree of occupied entries, used only for ordinal access after
    // deletion. Ordered iteration itself walks the entry tree directly.
    order: Vec<u32>,
    len: usize,
}

pub struct UpdateWork<'a> {
    pub value: Option<&'a Value>,
    pub position: Option<usize>,
    pub slot: usize,
    pub probes: usize,
    pub rebuild: bool,
    pub allocates: bool,
}

impl OrderedMap {
    #[inline]
    fn inner_ref(&self) -> Option<&OrderedMapInner> {
        self.inner.as_deref()
    }

    #[inline]
    fn inner_mut(&mut self) -> &mut OrderedMapInner {
        let arc = self
            .inner
            .get_or_insert_with(|| Arc::new(OrderedMapInner::default()));
        Arc::make_mut(arc)
    }

    /// True when this map is empty or uniquely owned (in-place mutation avoids CoW clone).
    #[inline]
    pub fn is_unique(&self) -> bool {
        self.inner
            .as_ref()
            .is_none_or(|arc| Arc::strong_count(arc) == 1)
    }

    #[inline]
    pub fn has_unique_keys(&self) -> bool {
        self.inner_ref().is_none_or(|inner| inner.unique_keys)
    }

    pub fn len(&self) -> usize {
        self.inner_ref().map_or(0, |inner| {
            inner
                .index
                .as_ref()
                .map_or(inner.entries.len(), |index| index.len)
        })
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn storage_bytes(&self) -> usize {
        let Some(inner) = self.inner_ref() else {
            return 0;
        };
        inner.entries.storage_bytes()
            + inner.index.as_ref().map_or(0, |index| {
                std::mem::size_of::<Index>()
                    + (index.slots.capacity() + index.order.capacity()) * std::mem::size_of::<u32>()
            })
    }

    pub fn iter(&self) -> MapIter<'_> {
        self.into_iter()
    }

    pub fn values_mut(&mut self) -> impl Iterator<Item = &mut Value> {
        let mut out = Vec::new();
        if let Some(arc) = self.inner.as_mut() {
            let inner = Arc::make_mut(arc);
            out.reserve(inner.entries.len());
            Arc::make_mut(&mut inner.entries.root).collect_values_mut(&mut out);
        }
        out.into_iter()
    }

    pub fn at(&self, ordinal: usize) -> Option<&Entry> {
        let inner = self.inner_ref()?;
        if ordinal >= self.len() {
            return None;
        }
        let pos = match &inner.index {
            Some(index) if index.len != inner.entries.len() => index.position(ordinal),
            _ => ordinal,
        };
        inner.entries.get(pos)?.as_ref()
    }

    pub fn get(&self, key: &Value) -> Option<&Value> {
        let inner = self.inner_ref()?;
        inner
            .probe(key)
            .0
            .map(|position| &inner.entries.get(position).unwrap().as_ref().unwrap().1)
    }

    /// Preflight cost for the actual lookup.
    pub fn get_text(&self, key: &str) -> Option<&Value> {
        let inner = self.inner_ref()?;
        let position = inner.probe_text(key)?;
        Some(&inner.entries.get(position).unwrap().as_ref().unwrap().1)
    }

    pub fn lookup_work(&self, key: &Value) -> (Option<&Value>, usize) {
        let Some(inner) = self.inner_ref() else {
            return (None, 0);
        };
        let (position, _, probes) = inner.probe(key);
        (
            position.map(|position| &inner.entries.get(position).unwrap().as_ref().unwrap().1),
            probes,
        )
    }

    pub fn update_work(&self, key: &Value, inserting: bool) -> UpdateWork<'_> {
        let Some(inner) = self.inner_ref() else {
            return UpdateWork {
                value: None,
                position: None,
                slot: 0,
                probes: 0,
                rebuild: false,
                allocates: inserting,
            };
        };
        let shared = !self.is_unique();
        let (position, slot, probes) = inner.probe(key);
        let rebuild = match (&inner.index, inserting, position) {
            (Some(index), true, None) => inner.entries.len() * 2 >= index.slots.len(),
            (None, true, None) => inner.entries.len() == SMALL_MAP_LIMIT,
            (Some(index), false, Some(_)) => (index.len - 1) * 2 <= inner.entries.len(),
            _ => false,
        };
        let allocates = shared
            || (inserting
                && position.is_none()
                && (inner.entries.will_allocate_on_push()
                    || inner
                        .index
                        .as_ref()
                        .is_some_and(|index| index.order.len() == index.order.capacity())))
            || rebuild;
        UpdateWork {
            value: position.map(|position| &inner.entries.get(position).unwrap().as_ref().unwrap().1),
            position,
            slot,
            probes,
            rebuild,
            allocates,
        }
    }

    pub fn ordinal_work(&self) -> usize {
        let Some(inner) = self.inner_ref() else {
            return 1;
        };
        if self.len() == inner.entries.len() {
            1
        } else {
            inner.entries.len().ilog2() as usize + 1
        }
    }

    pub fn put(&mut self, key: Value, value: Value) {
        let inner = self.inner_mut();
        let (position, slot, _) = inner.probe(&key);
        inner.put_probed(key, value, position, slot);
    }

    /// Insert or overwrite using a `(position, slot)` previously returned by
    /// `update_work` on this unmodified map, avoiding a second hash probe.
    pub fn put_probed(&mut self, key: Value, value: Value, position: Option<usize>, slot: usize) {
        self.inner_mut().put_probed(key, value, position, slot);
    }

    pub fn remove(&mut self, key: &Value) -> Option<Value> {
        let (position, slot, _) = self.inner_ref()?.probe(key);
        position?;
        self.inner_mut().remove_probed(position, slot)
    }

    /// Remove using a `(position, slot)` previously returned by `update_work`
    /// on this unmodified map, avoiding a second hash probe.
    pub fn remove_probed(&mut self, position: Option<usize>, slot: usize) -> Option<Value> {
        position?;
        self.inner_mut().remove_probed(position, slot)
    }
}

impl OrderedMapInner {
    fn put_probed(&mut self, key: Value, value: Value, position: Option<usize>, mut slot: usize) {
        if let Some(position) = position {
            self.entries.get_mut(position).unwrap().as_mut().unwrap().1 = value;
            return;
        }
        if self.index.as_ref().is_some_and(|index| self.entries.len() * 2 >= index.slots.len()) {
            self.rebuild();
            slot = self.probe(&key).1;
        }
        let position = self.entries.len();
        self.entries.push(Some((key, value)));
        if let Some(index) = &mut self.index {
            let idx = Arc::make_mut(index);
            idx.slots[slot] = position as u32 + 1;
            idx.append();
        } else if self.entries.len() > SMALL_MAP_LIMIT {
            self.rebuild();
        }
    }

    fn remove_probed(&mut self, position: Option<usize>, slot: usize) -> Option<Value> {
        let position = position?;
        let removed = if let Some(index) = &mut self.index {
            let idx = Arc::make_mut(index);
            idx.slots[slot] = DELETED;
            idx.remove(position);
            self.entries.get_mut(position).unwrap().take()
        } else {
            self.entries.remove_small(position)
        };
        if self.index.is_some() && self.index.as_ref().unwrap().len * 2 <= self.entries.len() {
            self.rebuild();
        }
        removed.map(|(_, value)| value)
    }

    /// Return a matching position, the matching or reusable hash slot,
    /// and the number of slots visited.
    fn probe(&self, key: &Value) -> (Option<usize>, usize, usize) {
        let Some(index) = &self.index else {
            let EntryNode::Small(items) = self.entries.root.as_ref() else {
                unreachable!("unindexed small map is always a Small node");
            };
            let position = items
                .iter()
                .filter_map(Option::as_ref)
                .position(|(candidate, _)| candidate == key);
            return (position, 0, position.map_or(items.len(), |position| position + 1));
        };
        let mask = index.slots.len() - 1;
        let mut slot = hash(key) as usize & mask;
        let mut deleted = None;
        for probes in 1..=index.slots.len() {
            match index.slots[slot] {
                EMPTY => return (None, deleted.unwrap_or(slot), probes),
                DELETED => {
                    deleted.get_or_insert(slot);
                }
                entry => {
                    let position = entry as usize - 1;
                    if &self.entries.get(position).unwrap().as_ref().unwrap().0 == key {
                        return (Some(position), slot, probes);
                    }
                }
            }
            slot = (slot + 1) & mask;
        }
        unreachable!("map index has an empty slot")
    }

    fn probe_text(&self, key: &str) -> Option<usize> {
        let Some(index) = &self.index else {
            let EntryNode::Small(items) = self.entries.root.as_ref() else {
                unreachable!("unindexed small map is always a Small node");
            };
            return items
                .iter()
                .filter_map(Option::as_ref)
                .position(|(candidate, _)| matches!(candidate, Value::Text(t) if t == key));
        };
        let mask = index.slots.len() - 1;
        let mut slot = hash_map_key(crate::sum_layout::MapKey::Text(key)) as usize & mask;
        for _ in 0..index.slots.len() {
            match index.slots[slot] {
                EMPTY => return None,
                DELETED => {}
                entry => {
                    let position = entry as usize - 1;
                    if matches!(&self.entries.get(position).unwrap().as_ref().unwrap().0, Value::Text(t) if t == key) {
                        return Some(position);
                    }
                }
            }
            slot = (slot + 1) & mask;
        }
        None
    }

    fn rebuild(&mut self) {
        let compacted = self.entries.compact_from();
        let len = compacted.len();
        self.entries = EntryTree::from_entries(compacted);
        if len <= SMALL_MAP_LIMIT {
            self.index = None;
            return;
        }
        let mut slots = vec![EMPTY; (len * 4).next_power_of_two()];
        let mask = slots.len() - 1;
        for position in 0..len {
            let (key, _) = self.entries.get(position).unwrap().as_ref().unwrap();
            let mut slot = hash(key) as usize & mask;
            while slots[slot] != EMPTY {
                slot = (slot + 1) & mask;
            }
            slots[slot] = position as u32 + 1;
        }
        let order = (1..=len).map(|position| low_bit(position) as u32).collect();
        self.index = Some(Arc::new(Index { slots, order, len }));
    }
}

impl Index {
    fn prefix(&self, mut end: usize) -> u32 {
        let mut total = 0;
        while end != 0 {
            total += self.order[end - 1];
            end -= low_bit(end);
        }
        total
    }

    fn append(&mut self) {
        let end = self.order.len() + 1;
        let prior = self.prefix(end - 1) - self.prefix(end - low_bit(end));
        self.order.push(prior + 1);
        self.len += 1;
    }

    fn remove(&mut self, position: usize) {
        let mut end = position + 1;
        while let Some(count) = self.order.get_mut(end - 1) {
            *count -= 1;
            end += low_bit(end);
        }
        self.len -= 1;
    }

    fn position(&self, ordinal: usize) -> usize {
        let mut within = ordinal as u32;
        let mut prefix = 0;
        let mut step = self.order.len().next_power_of_two();
        while step != 0 {
            let end = prefix + step;
            if let Some(&count) = self.order.get(end - 1) {
                if count <= within {
                    within -= count;
                    prefix = end;
                }
            }
            step /= 2;
        }
        prefix
    }
}

fn low_bit(position: usize) -> usize {
    position.isolate_lowest_one()
}

fn hash_map_key(key: crate::sum_layout::MapKey<'_>) -> u64 {
    static HASHER: OnceLock<RandomState> = OnceLock::new();
    HASHER.get_or_init(RandomState::new).hash_one(key)
}

fn hash(key: &Value) -> u64 {
    let key = map_key(key).expect("indexed Map key has been validated");
    hash_map_key(key)
}

impl FromIterator<Entry> for OrderedMap {
    fn from_iter<T: IntoIterator<Item = Entry>>(entries: T) -> Self {
        // Decoders validate duplicates and types after constructing the
        // logical value. Keep malformed entries available for that check.
        let collected: Vec<Entry> = entries.into_iter().collect();
        if collected.is_empty() {
            return Self { inner: None };
        }
        let can_index = collected.len() > SMALL_MAP_LIMIT
            && collected.iter().all(|(key, _)| map_key(key).is_ok());
        let mut inner = OrderedMapInner {
            entries: EntryTree::from_entries(collected),
            index: None,
            unique_keys: false,
        };
        if can_index {
            inner.rebuild();
        }
        Self {
            inner: Some(Arc::new(inner)),
        }
    }
}

impl From<Vec<Entry>> for OrderedMap {
    fn from(entries: Vec<Entry>) -> Self {
        entries.into_iter().collect()
    }
}

impl PartialEq for OrderedMap {
    fn eq(&self, other: &Self) -> bool {
        match (&self.inner, &other.inner) {
            (None, None) => true,
            (Some(a), Some(b)) if Arc::ptr_eq(a, b) => true,
            _ => self.len() == other.len() && self.iter().eq(other.iter()),
        }
    }
}

impl Eq for OrderedMap {}

impl std::fmt::Debug for OrderedMap {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_list().entries(self).finish()
    }
}

pub struct MapIter<'a> {
    stack: [(&'a [Option<Arc<EntryNode>>; RADIX_SIZE], usize); 16],
    depth: u8,
    leaf: &'a [Option<Entry>],
    leaf_idx: usize,
}

static EMPTY_BRANCH: [Option<Arc<EntryNode>>; RADIX_SIZE] = [const { None }; RADIX_SIZE];

impl<'a> MapIter<'a> {
    #[inline]
    fn empty() -> Self {
        Self {
            stack: [(&EMPTY_BRANCH, 0); 16],
            depth: 0,
            leaf: &[],
            leaf_idx: 0,
        }
    }

    #[inline]
    fn from_root(mut node: &'a EntryNode) -> Self {
        let mut stack: [(&'a [Option<Arc<EntryNode>>; RADIX_SIZE], usize); 16] =
            [(&EMPTY_BRANCH, 0); 16];
        let mut depth = 0u8;
        loop {
            match node {
                EntryNode::Small(items) => {
                    return Self {
                        stack,
                        depth,
                        leaf: items.as_slice(),
                        leaf_idx: 0,
                    };
                }
                EntryNode::Leaf(items) => {
                    return Self {
                        stack,
                        depth,
                        leaf: items.as_slice(),
                        leaf_idx: 0,
                    };
                }
                EntryNode::Branch(children) => {
                    let Some(first) = children[0].as_deref() else {
                        return Self::empty();
                    };
                    stack[depth as usize] = (children, 1);
                    depth += 1;
                    node = first;
                }
            }
        }
    }
}

impl<'a> Iterator for MapIter<'a> {
    type Item = &'a Entry;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        loop {
            while self.leaf_idx < self.leaf.len() {
                let item = &self.leaf[self.leaf_idx];
                self.leaf_idx += 1;
                if let Some(entry) = item.as_ref() {
                    return Some(entry);
                }
            }
            let next_node = loop {
                if self.depth == 0 {
                    return None;
                }
                let top = (self.depth - 1) as usize;
                let (children, idx) = &mut self.stack[top];
                if *idx < RADIX_SIZE {
                    if let Some(child) = children[*idx].as_deref() {
                        *idx += 1;
                        break child;
                    }
                }
                self.depth -= 1;
            };
            let mut node = next_node;
            loop {
                match node {
                    EntryNode::Small(items) => {
                        self.leaf = items.as_slice();
                        self.leaf_idx = 0;
                        break;
                    }
                    EntryNode::Leaf(items) => {
                        self.leaf = items.as_slice();
                        self.leaf_idx = 0;
                        break;
                    }
                    EntryNode::Branch(children) => {
                        let Some(first) = children[0].as_deref() else {
                            self.leaf = &[];
                            self.leaf_idx = 0;
                            break;
                        };
                        self.stack[self.depth as usize] = (children, 1);
                        self.depth += 1;
                        node = first;
                    }
                }
            }
        }
    }
}

impl<'a> IntoIterator for &'a OrderedMap {
    type Item = &'a Entry;
    type IntoIter = MapIter<'a>;

    fn into_iter(self) -> Self::IntoIter {
        match self.inner_ref() {
            Some(inner) if !inner.entries.is_empty() => MapIter::from_root(&inner.entries.root),
            _ => MapIter::empty(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sum_layout::ValueShape;
    use crate::value_wire;
    use celc_parser::Type;

    #[test]
    fn updates_and_order_match_a_linear_map_through_growth_and_compaction() {
        let mut map = OrderedMap::default();
        let mut expected = Vec::new();
        let mut seed = 37u64;
        for step in 0..4096 {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            let key = Value::U64((seed >> 32) % 101);
            let position = expected.iter().position(|(candidate, _)| candidate == &key);
            if step % 173 < 100 {
                let value = Value::U64(step);
                map.put(key.clone(), value.clone());
                if let Some(position) = position {
                    expected[position].1 = value;
                } else {
                    expected.push((key.clone(), value));
                }
            } else {
                assert_eq!(map.remove(&key), position.map(|position| expected.remove(position).1));
            }
            assert!(map.iter().eq(expected.iter()));
            for (ordinal, entry) in expected.iter().enumerate() {
                assert_eq!(map.at(ordinal), Some(entry));
                assert_eq!(map.get(&entry.0), Some(&entry.1));
            }
            assert_eq!(map.at(expected.len()), None);
        }
    }

    #[test]
    fn wire_payload_is_identical_for_indexed_and_dense_entry_order() {
        let shape = ValueShape::parse(&Type {
            name: "Map".into(),
            arguments: ["u64", "String"].map(|name| Type { name: name.into(), arguments: vec![] }).into(),
        }).unwrap();
        let mut map = OrderedMap::default();
        for key in 0..48 {
            map.put(Value::U64(key), Value::Text(format!("value-{key}")));
        }
        for key in (0..32).step_by(2) {
            map.remove(&Value::U64(key));
        }
        let dense: OrderedMap = map.iter().cloned().collect();
        assert!(map.inner_ref().unwrap().index.is_some());
        let logical = Value::Map(map);
        let encoded = value_wire::encode(&shape, &logical).unwrap();
        assert_eq!(encoded, value_wire::encode(&shape, &Value::Map(dense)).unwrap());
        assert_eq!(value_wire::decode(&shape, &encoded).unwrap(), logical);
    }

    #[test]
    fn cow_clone_is_isolated_and_reuses_unique_storage() {
        let mut map = OrderedMap::default();
        assert!(map.is_unique());
        for key in 0..32u64 {
            map.put(Value::U64(key), Value::U64(key));
        }
        assert!(map.is_unique());
        let ptr_before = Arc::as_ptr(map.inner.as_ref().unwrap());
        map.put(Value::U64(0), Value::U64(999));
        assert_eq!(Arc::as_ptr(map.inner.as_ref().unwrap()), ptr_before);

        let snapshot = map.clone();
        assert!(!map.is_unique());
        assert!(!snapshot.is_unique());
        assert!(Arc::ptr_eq(map.inner.as_ref().unwrap(), snapshot.inner.as_ref().unwrap()));

        map.put(Value::U64(1), Value::U64(777));
        assert!(map.is_unique());
        assert!(snapshot.is_unique());
        assert_eq!(map.get(&Value::U64(1)), Some(&Value::U64(777)));
        assert_eq!(snapshot.get(&Value::U64(1)), Some(&Value::U64(1)));
    }
}
