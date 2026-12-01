//! Read-only O(1) constant lookup tables for large Erlang-style config-as-code
//! `case` / multi-clause functions (e.g. 100,000–1,000,000+ entries).
//!
//! Dense integer key ranges use direct array indexing (`table[key - min]`);
//! sparse integer keys (`1, 100, 200, ... 1_000_000`) and atom keys use a
//! read-only hash map. The compiled function contains only 1 basic block and
//! 1 lookup call, eliminating CFG/Phi blowup and block-count limits.
use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};
use std::sync::{Arc, OnceLock, RwLock, Weak, atomic::{AtomicU64, Ordering}};

use crate::nested::Signature;
use crate::sum_layout::{Value, ValueShape, AtomId};
use crate::atom::AtomError;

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
    Atoms(HashMap<AtomId, Value, FastBuildHasher>),
}

#[derive(Debug)]
pub struct ConstTable {
    registry_id: Option<u64>,
    jit_encoding: OnceLock<Option<Arc<dyn std::any::Any+Send+Sync>>>,
    pub key_shape: ValueShape,
    pub result_shape: ValueShape,
    pub storage: Storage,
    pub default: Option<Value>,
}

/// Native images materialize inline values and heap text/atoms directly.
/// Other heap aggregates keep ordinary typed MIR.
pub fn portable_result(shape:&ValueShape)->bool{!shape.contains_heap()||matches!(shape,ValueShape::HeapText|ValueShape::Atom)}

impl ConstTable {
    /// One lazy machine-word encoding per immutable table. The encoding
    /// is reclaimed with its table and shared by all compiled call sites.
    pub fn jit_encoding<T:std::any::Any+Send+Sync>(&self,encode:impl FnOnce(&Self)->Option<T>)->Option<Arc<T>>{
        self.jit_encoding.get_or_init(||encode(self).map(|v|Arc::new(v) as Arc<dyn std::any::Any+Send+Sync>)).as_ref()?.clone().downcast::<T>().ok()
    }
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
        Self { registry_id:None,jit_encoding:OnceLock::new(),key_shape, result_shape, storage, default }
    }

    /// Fallible construction from compiler source names.
    pub fn try_from_atom_entries(
        result_shape:ValueShape,entries:Vec<(String,Value)>,default:Option<Value>,
    )->Result<Self,AtomError>{
        let mut map=HashMap::with_capacity_and_hasher(entries.len(),FastBuildHasher::default());
        for (name,value) in entries{map.insert(AtomId::try_intern(&name)?,value);}
        Ok(Self{registry_id:None,jit_encoding:OnceLock::new(),key_shape:ValueShape::Atom,
            result_shape,storage:Storage::Atoms(map),default})
    }
    /// Host convenience for trusted, bounded names. Compiler paths use the
    /// fallible constructor so quota exhaustion becomes a diagnostic.
    pub fn from_atom_entries(result_shape:ValueShape,entries:Vec<(String,Value)>,default:Option<Value>)->Self{
        Self::try_from_atom_entries(result_shape,entries,default).expect("trusted Atom table")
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
                key.checked_sub(*min)
                    .and_then(|idx| usize::try_from(idx).ok())
                    .and_then(|idx| entries.get(idx))
                    .and_then(Option::as_ref)
            }
            Storage::SparseInt(map) => map.get(&key),
            Storage::Atoms(_) => None,
        };
        found.or(self.default.as_ref())
    }

    #[inline]
    pub fn lookup_atom(&self, key: &str) -> Option<&Value> {
        // Textual host lookup never interns a miss.
        AtomId::existing(key).and_then(|id|self.lookup_atom_id(id)).or(self.default.as_ref())
    }

    #[inline]
    pub fn lookup_atom_id(&self,key:AtomId)->Option<&Value>{
        let found=match &self.storage{Storage::Atoms(map)=>map.get(&key),_=>None};
        found.or(self.default.as_ref())
    }

    pub fn lookup_value(&self, key: &Value) -> Option<&Value> {
        match key {
            Value::I64(n) => self.lookup_i128(i128::from(*n)),
            Value::U64(n) => self.lookup_i128(i128::from(*n)),
            Value::Atom(id) => self.lookup_atom_id(*id),
            _ => None,
        }
    }
}

// Weak compatibility index for consumers of intrinsic signatures. A name
// never keeps a table alive. The final MIR/VM/code-version owner removes it.
static REGISTRY: OnceLock<RwLock<HashMap<u64,Weak<ConstTable>>>>=OnceLock::new();
static NEXT_ID:AtomicU64=AtomicU64::new(0);
fn registry()->&'static RwLock<HashMap<u64,Weak<ConstTable>>>{
    REGISTRY.get_or_init(||RwLock::new(HashMap::new()))
}
impl Drop for ConstTable{
    fn drop(&mut self){
        if let Some(id)=self.registry_id{
            registry().write().unwrap_or_else(|e|e.into_inner()).remove(&id);
        }
    }
}
pub fn register(mut table:ConstTable)->(String,Arc<ConstTable>){
    let id=NEXT_ID.fetch_add(1,Ordering::Relaxed);
    table.registry_id=Some(id);
    let table=Arc::new(table);
    registry().write().unwrap_or_else(|e|e.into_inner()).insert(id,Arc::downgrade(&table));
    (format!("{PREFIX}{id}"),table)
}
pub fn is_const_table(name:&str)->bool{name.starts_with(PREFIX)}
pub fn get(name:&str)->Option<Arc<ConstTable>>{
    let id=name.strip_prefix(PREFIX)?.parse::<u64>().ok()?;
    registry().read().unwrap_or_else(|e|e.into_inner()).get(&id).and_then(Weak::upgrade)
}

pub fn signature(name: &str) -> Option<Signature> {
    get(name).map(|t| t.signature())
}

#[cfg(test)]
mod ownership_tests{
    use super::*;
    #[test]
    fn dense_out_of_range_keys_use_default_without_truncation(){
        let table=ConstTable::from_int_entries(ValueShape::I64,ValueShape::I64,
            vec![(i128::MIN,Value::I64(42))],Some(Value::I64(7)));
        assert_eq!(table.lookup_i128(i128::MAX),Some(&Value::I64(7)));
        let table=ConstTable::from_int_entries(ValueShape::I64,ValueShape::I64,
            vec![(0,Value::I64(42))],Some(Value::I64(7)));
        assert_eq!(table.lookup_i128((usize::MAX as i128)+1),Some(&Value::I64(7)));
        assert_eq!(table.lookup_i128(-1),Some(&Value::I64(7)));
        assert_eq!(table.lookup_i128(0),Some(&Value::I64(42)));
    }
    #[test]
    fn table_registry_does_not_pin_old_code(){
        let (name,table)=register(ConstTable::from_int_entries(ValueShape::I64,ValueShape::I64,vec![(1,Value::I64(42))],Some(Value::I64(0))));
        let pin=get(&name).expect("live table");
        drop(table);
        assert_eq!(pin.lookup_i128(1),Some(&Value::I64(42)));
        drop(pin);
        assert!(get(&name).is_none());
    }
}

#[cfg(test)]
mod atom_id_tests{
 use super::*;

#[test]
fn atom_keys_use_ids_and_textual_misses_do_not_allocate(){
    let key=AtomId::try_intern("atom-const-table-present").unwrap();
    let table=ConstTable::try_from_atom_entries(ValueShape::U64,
        vec![(key.as_str().to_owned(),Value::U64(42))],Some(Value::U64(0))).unwrap();
    assert_eq!(table.lookup_atom_id(key),Some(&Value::U64(42)));
    assert_eq!(table.lookup_value(&Value::Atom(key)),Some(&Value::U64(42)));
    assert_eq!(table.lookup_atom("atom-const-table-absent"),Some(&Value::U64(0)));
    assert!(AtomId::existing("atom-const-table-absent").is_none());
}

}
