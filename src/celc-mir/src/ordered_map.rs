//! Insertion-ordered map storage. The hash slots point into the entry array;
//! they are private runtime state and never appear in a value encoding.
use crate::sum_layout::{map_key, Value};
use std::collections::hash_map::RandomState;
use std::hash::BuildHasher;
use std::sync::{Arc, OnceLock};

pub const SMALL_MAP_LIMIT: usize = 8;
const EMPTY: u32 = 0;
const DELETED: u32 = u32::MAX;
type Entry = (Value, Value);

#[derive(Clone, Default)]
struct OrderedMapInner {
    entries: Vec<Option<Entry>>,
    index: Option<Box<Index>>,
}

#[derive(Clone, Default)]
pub struct OrderedMap {
    inner: Option<Arc<OrderedMapInner>>,
}

#[derive(Clone)]
struct Index {
    slots: Vec<u32>,
    // Fenwick tree of occupied entries, used only for ordinal access after
    // deletion. Ordered iteration itself walks the entry array directly.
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
        inner.entries.capacity() * std::mem::size_of::<Option<Entry>>()
            + inner.index.as_ref().map_or(0, |index| {
                std::mem::size_of::<Index>()
                    + (index.slots.capacity() + index.order.capacity()) * std::mem::size_of::<u32>()
            })
    }

    pub fn iter(&self) -> MapIter<'_> {
        self.into_iter()
    }

    pub fn values_mut(&mut self) -> impl Iterator<Item = &mut Value> {
        let slice = match self.inner.as_mut() {
            Some(arc) => Arc::make_mut(arc).entries.as_mut_slice(),
            None => &mut [],
        };
        slice
            .iter_mut()
            .filter_map(|entry| entry.as_mut().map(|(_, value)| value))
    }

    pub fn at(&self, ordinal: usize) -> Option<&Entry> {
        let inner = self.inner_ref()?;
        if ordinal >= self.len() {
            return None;
        }
        match &inner.index {
            Some(index) if index.len != inner.entries.len() => {
                inner.entries[index.position(ordinal)].as_ref()
            }
            _ => inner.entries[ordinal].as_ref(),
        }
    }

    pub fn get(&self, key: &Value) -> Option<&Value> {
        let inner = self.inner_ref()?;
        inner
            .probe(key)
            .0
            .map(|position| &inner.entries[position].as_ref().unwrap().1)
    }

    /// Preflight cost for the actual lookup.
    pub fn lookup_work(&self, key: &Value) -> (Option<&Value>, usize) {
        let Some(inner) = self.inner_ref() else {
            return (None, 0);
        };
        let (position, _, probes) = inner.probe(key);
        (
            position.map(|position| &inner.entries[position].as_ref().unwrap().1),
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
                && (inner.entries.len() == inner.entries.capacity()
                    || inner
                        .index
                        .as_ref()
                        .is_some_and(|index| index.order.len() == index.order.capacity())))
            || rebuild;
        UpdateWork {
            value: position.map(|position| &inner.entries[position].as_ref().unwrap().1),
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
            self.entries[position].as_mut().unwrap().1 = value;
            return;
        }
        if self.index.as_ref().is_some_and(|index| self.entries.len() * 2 >= index.slots.len()) {
            self.rebuild();
            slot = self.probe(&key).1;
        }
        let position = self.entries.len();
        self.entries.push(Some((key, value)));
        if let Some(index) = &mut self.index {
            index.slots[slot] = position as u32 + 1;
            index.append();
        } else if self.entries.len() > SMALL_MAP_LIMIT {
            self.rebuild();
        }
    }

    fn remove_probed(&mut self, position: Option<usize>, slot: usize) -> Option<Value> {
        let position = position?;
        let removed = if let Some(index) = &mut self.index {
            index.slots[slot] = DELETED;
            index.remove(position);
            self.entries[position].take()
        } else {
            self.entries.remove(position)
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
            let position = self
                .entries
                .iter()
                .filter_map(Option::as_ref)
                .position(|(candidate, _)| candidate == key);
            return (position, 0, position.map_or(self.entries.len(), |position| position + 1));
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
                    if &self.entries[position].as_ref().unwrap().0 == key {
                        return (Some(position), slot, probes);
                    }
                }
            }
            slot = (slot + 1) & mask;
        }
        unreachable!("map index has an empty slot")
    }

    fn rebuild(&mut self) {
        self.entries.retain(Option::is_some);
        let len = self.entries.len();
        if len <= SMALL_MAP_LIMIT {
            self.index = None;
            return;
        }
        let mut slots = vec![EMPTY; (len * 4).next_power_of_two()];
        let mask = slots.len() - 1;
        for (position, entry) in self.entries.iter().enumerate() {
            let (key, _) = entry.as_ref().unwrap();
            let mut slot = hash(key) as usize & mask;
            while slots[slot] != EMPTY {
                slot = (slot + 1) & mask;
            }
            slots[slot] = position as u32 + 1;
        }
        let order = (1..=len).map(|position| low_bit(position) as u32).collect();
        self.index = Some(Box::new(Index { slots, order, len }));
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

fn hash(key: &Value) -> u64 {
    static HASHER: OnceLock<RandomState> = OnceLock::new();
    let key = map_key(key).expect("indexed Map key has been validated");
    HASHER.get_or_init(RandomState::new).hash_one(key)
}

impl FromIterator<Entry> for OrderedMap {
    fn from_iter<T: IntoIterator<Item = Entry>>(entries: T) -> Self {
        // Decoders validate duplicates and types after constructing the
        // logical value. Keep malformed entries available for that check.
        let mut inner = OrderedMapInner {
            entries: entries.into_iter().map(Some).collect(),
            index: None,
        };
        if inner.entries.is_empty() {
            return Self { inner: None };
        }
        if inner.entries.len() > SMALL_MAP_LIMIT
            && inner
                .entries
                .iter()
                .filter_map(Option::as_ref)
                .all(|(key, _)| map_key(key).is_ok())
        {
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

pub type MapIter<'a> =
    std::iter::FilterMap<std::slice::Iter<'a, Option<Entry>>, fn(&Option<Entry>) -> Option<&Entry>>;

impl<'a> IntoIterator for &'a OrderedMap {
    type Item = &'a Entry;
    type IntoIter = MapIter<'a>;

    fn into_iter(self) -> Self::IntoIter {
        let slice = self.inner_ref().map_or(&[][..], |inner| inner.entries.as_slice());
        slice.iter().filter_map(Option::as_ref)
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
        let dense = OrderedMap {
            inner: Some(Arc::new(OrderedMapInner {
                entries: map.iter().cloned().map(Some).collect(),
                index: None,
            })),
        };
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
