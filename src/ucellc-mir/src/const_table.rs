//! Read-only O(1) constant lookup tables for large Erlang-style config-as-code
//! `case` / multi-clause functions (e.g. 100,000–1,000,000+ entries).
//!
//! Dense integer key ranges use direct array indexing (`table[key - min]`);
//! sparse integer keys (`1, 100, 200, ... 1_000_000`) and atom keys use a
//! read-only hash map. The compiled function contains only 1 basic block and
//! 1 lookup call, eliminating CFG/Phi blowup and block-count limits.
use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};
use std::sync::{Arc, OnceLock, RwLock};

use crate::nested::Signature;
use crate::sum_layout::{Value, ValueShape};

pub const PREFIX: &str = "__ucell_const_table_";

/// Fast non-cryptographic FxHash for read-only compile-time integer/atom tables.
#[derive(Default)]
pub struct FastHasher(u64);

impl Hasher for FastHasher {
    #[inline]
    fn finish(&self) -> u64 {
        self.0
    }
    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        let mut h = self.0;
        for &b in bytes {
            h = (h.rotate_left(5) ^ u64::from(b)).wrapping_mul(0x517c_c1b7_2722_0a95);
        }
        self.0 = h;
    }
    #[inline]
    fn write_u64(&mut self, i: u64) {
        self.0 = (self.0.rotate_left(5) ^ i).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
    #[inline]
    fn write_i64(&mut self, i: i64) {
        self.write_u64(i as u64);
    }
    #[inline]
    fn write_i128(&mut self, i: i128) {
        self.write_u64(i as u64);
        self.write_u64((i >> 64) as u64);
    }
}

pub type FastBuildHasher = BuildHasherDefault<FastHasher>;

#[derive(Clone, Debug)]
pub enum Storage {
    /// O(1) direct array indexing for dense integer ranges.
    Dense { min: i128, entries: Vec<Option<Value>> },
    /// O(1) fast-hash lookup for sparse integer keys (e.g. 1, 100, 200, ... 1_000_000).
    SparseInt(HashMap<i128, Value, FastBuildHasher>),
    /// O(1) fast-hash lookup for atom keys.
    Atoms(HashMap<String, Value, FastBuildHasher>),
}

#[derive(Clone, Debug)]
pub struct ConstTable {
    pub key_shape: ValueShape,
    pub result_shape: ValueShape,
    pub storage: Storage,
    pub default: Option<Value>,
}

impl ConstTable {
    pub fn from_int_entries(
        key_shape: ValueShape,
        result_shape: ValueShape,
        entries: Vec<(i128, Value)>,
        default: Option<Value>,
    ) -> Self {
        let storage = if !entries.is_empty() {
            let mut min = i128::MAX;
            let mut max = i128::MIN;
            for &(k, _) in &entries {
                if k < min { min = k; }
                if k > max { max = k; }
            }
            let span = max.saturating_sub(min).saturating_add(1);
            let n = entries.len() as i128;
            // Use direct O(1) array when density >= 50% and span <= 4,000,000.
            if span > 0 && span <= 4_000_000 && span <= n.saturating_mul(2) {
                let mut vec = vec![None; span as usize];
                for (k, v) in entries {
                    vec[(k - min) as usize] = Some(v);
                }
                Storage::Dense { min, entries: vec }
            } else {
                let mut map = HashMap::with_capacity_and_hasher(entries.len(), FastBuildHasher::default());
                for (k, v) in entries {
                    map.insert(k, v);
                }
                Storage::SparseInt(map)
            }
        } else {
            Storage::SparseInt(HashMap::with_hasher(FastBuildHasher::default()))
        };
        Self { key_shape, result_shape, storage, default }
    }

    pub fn from_atom_entries(
        result_shape: ValueShape,
        entries: Vec<(String, Value)>,
        default: Option<Value>,
    ) -> Self {
        let mut map = HashMap::with_capacity_and_hasher(entries.len(), FastBuildHasher::default());
        for (k, v) in entries {
            map.insert(k, v);
        }
        Self {
            key_shape: ValueShape::Atom,
            result_shape,
            storage: Storage::Atoms(map),
            default,
        }
    }

    pub fn signature(&self) -> Signature {
        Signature {
            parameters: vec![self.key_shape.clone()],
            result: Some(self.result_shape.clone()),
        }
    }

    #[inline]
    pub fn lookup_i128(&self, key: i128) -> Option<&Value> {
        let found = match &self.storage {
            Storage::Dense { min, entries } => {
                let idx = key.checked_sub(*min)?;
                if idx < 0 {
                    None
                } else {
                    entries.get(idx as usize).and_then(|v| v.as_ref())
                }
            }
            Storage::SparseInt(map) => map.get(&key),
            Storage::Atoms(_) => None,
        };
        found.or(self.default.as_ref())
    }

    #[inline]
    pub fn lookup_atom(&self, key: &str) -> Option<&Value> {
        let found = match &self.storage {
            Storage::Atoms(map) => map.get(key),
            _ => None,
        };
        found.or(self.default.as_ref())
    }

    pub fn lookup_value(&self, key: &Value) -> Option<&Value> {
        match key {
            Value::I64(n) => self.lookup_i128(i128::from(*n)),
            Value::U64(n) => self.lookup_i128(i128::from(*n)),
            Value::Atom(name) => self.lookup_atom(name),
            _ => None,
        }
    }
}

static REGISTRY: OnceLock<RwLock<Vec<Arc<ConstTable>>>> = OnceLock::new();

fn registry() -> &'static RwLock<Vec<Arc<ConstTable>>> {
    REGISTRY.get_or_init(|| RwLock::new(Vec::new()))
}

pub fn register(table: ConstTable) -> String {
    let mut guard = registry().write().unwrap_or_else(|e| e.into_inner());
    let id = guard.len();
    guard.push(Arc::new(table));
    format!("{PREFIX}{id}")
}

pub fn is_const_table(name: &str) -> bool {
    name.starts_with(PREFIX)
}

pub fn get(name: &str) -> Option<Arc<ConstTable>> {
    let id: usize = name.strip_prefix(PREFIX)?.parse().ok()?;
    let guard = registry().read().unwrap_or_else(|e| e.into_inner());
    guard.get(id).cloned()
}

pub fn signature(name: &str) -> Option<Signature> {
    get(name).map(|t| t.signature())
}
