//! Process-local, bounded Atom identity shared by logical MIR/VM and JIT.
//! Atom IDs never move or get recycled during the registry's lifetime.
//! Only the UTF-8 name may cross serialized or separately linked image ABIs.
use std::collections::{HashMap,hash_map::RandomState};
use std::fmt;
use std::hash::BuildHasher;
use std::num::NonZeroU64;
use std::sync::{OnceLock,RwLock};

const SHARD_BITS:u32=6;
const SHARDS:usize=1<<SHARD_BITS;
const INDEX_BITS:u32=32;
const LEN_SHIFT:u32=SHARD_BITS+INDEX_BITS;
const INDEX_MASK:u64=(1u64<<INDEX_BITS)-1;
const SHARD_MASK:u64=(SHARDS-1) as u64;
/// Independent quotas bound the permanently resident names, including across
/// successful/failed hot reloads. Allocation metadata is additionally bounded
/// by the name-count quota. A saturated shard fails without evicting names.
pub const MAX_ATOMS:usize=1_048_576;
pub const MAX_NAME_BYTES:usize=64*1024*1024;
const PER_SHARD_ATOMS:usize=MAX_ATOMS/SHARDS;
const PER_SHARD_BYTES:usize=MAX_NAME_BYTES/SHARDS;

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum AtomError{TooLong,Quota,Allocation}
impl fmt::Display for AtomError{
    fn fmt(&self,f:&mut fmt::Formatter<'_>)->fmt::Result{
        f.write_str(match self{
            Self::TooLong=>"atom exceeds 255 UTF-8 bytes",
            Self::Quota=>"atom registry quota exceeded",
            Self::Allocation=>"atom registry allocation failed",
        })
    }
}
impl std::error::Error for AtomError{}

/// Opaque, nonzero machine word. Low bits select a shard, the next bits
/// select a never-reused entry, and the high byte caches the name length.
/// Caching the length lets metering/validation avoid a name-table lookup.
#[repr(transparent)]
#[derive(Clone,Copy,PartialEq,Eq,Hash)]
pub struct AtomId(NonZeroU64);

#[derive(Default)]
struct Shard{
    names:Vec<&'static str>,
    ids:HashMap<&'static str,AtomId>,
    bytes:usize,
}
impl Shard{
    fn insert(&mut self,shard:usize,name:&str,max_atoms:usize,max_bytes:usize)->Result<AtomId,AtomError>{
        if let Some(&id)=self.ids.get(name){return Ok(id);}
        let bytes=self.bytes.checked_add(name.len()).ok_or(AtomError::Quota)?;
        if self.names.len()>=max_atoms||bytes>max_bytes{return Err(AtomError::Quota);}
        // Reserve every fallible container before permanently retaining a name.
        self.names.try_reserve(1).map_err(|_|AtomError::Allocation)?;
        self.ids.try_reserve(1).map_err(|_|AtomError::Allocation)?;
        let mut owned=String::new();
        owned.try_reserve_exact(name.len()).map_err(|_|AtomError::Allocation)?;
        owned.push_str(name);
        let index=(self.names.len()+1) as u64;
        let raw=((name.len() as u64)<<LEN_SHIFT)|(index<<SHARD_BITS)|shard as u64;
        let id=AtomId(NonZeroU64::new(raw).expect("nonzero atom index"));
        let name:&'static str=Box::leak(owned.into_boxed_str());
        self.names.push(name);
        self.ids.insert(name,id);
        self.bytes=bytes;
        Ok(id)
    }
}
struct Table{
    hash:RandomState,
    shards:[RwLock<Shard>;SHARDS],
}
fn table()->&'static Table{
    static TABLE:OnceLock<Table>=OnceLock::new();
    TABLE.get_or_init(||Table{hash:RandomState::new(),shards:std::array::from_fn(|_|RwLock::new(Shard::default()))})
}
impl AtomId{
    pub fn try_intern(name:&str)->Result<Self,AtomError>{
        if name.len()>ucellc_parser::MAX_ATOM_BYTES{return Err(AtomError::TooLong);}
        let t=table();
        let index=t.hash.hash_one(name) as usize&(SHARDS-1);
        let shard=&t.shards[index];
        if let Some(&id)=shard.read().unwrap_or_else(|e|e.into_inner()).ids.get(name){return Ok(id);}
        shard.write().unwrap_or_else(|e|e.into_inner()).insert(index,name,PER_SHARD_ATOMS,PER_SHARD_BYTES)
    }
    /// Name lookup without allocating a missing name.
    pub fn existing(name:&str)->Option<Self>{
        if name.len()>ucellc_parser::MAX_ATOM_BYTES{return None;}
        let t=table();
        let index=t.hash.hash_one(name) as usize&(SHARDS-1);
        t.shards[index].read().unwrap_or_else(|e|e.into_inner()).ids.get(name).copied()
    }
    #[inline] pub fn raw(self)->u64{self.0.get()}
    #[inline] pub fn len(self)->usize{((self.raw()>>LEN_SHIFT)&255) as usize}
    #[inline] pub fn is_empty(self)->bool{self.len()==0}
    fn name_at(self)->Option<&'static str>{
        let raw=self.raw();
        if raw>>(LEN_SHIFT+8)!=0{return None;}
        let index=((raw>>SHARD_BITS)&INDEX_MASK).checked_sub(1)? as usize;
        let shard=(raw&SHARD_MASK) as usize;
        let name=table().shards[shard].read().unwrap_or_else(|e|e.into_inner()).names.get(index).copied()?;
        (name.len()==self.len()).then_some(name)
    }
    /// Only the local registry can validate a raw JIT slot. This must not
    /// be used to interpret persisted IDs or IDs from another process.
    pub fn from_raw(raw:u64)->Option<Self>{
        let id=Self(NonZeroU64::new(raw)?);
        id.name_at().map(|_|id)
    }
    pub fn as_str(self)->&'static str{
        self.name_at().expect("AtomId must originate from the live registry")
    }
}
impl fmt::Debug for AtomId{
    fn fmt(&self,f:&mut fmt::Formatter<'_>)->fmt::Result{fmt::Debug::fmt(self.as_str(),f)}
}
impl fmt::Display for AtomId{
    fn fmt(&self,f:&mut fmt::Formatter<'_>)->fmt::Result{f.write_str(self.as_str())}
}
impl AsRef<str> for AtomId{fn as_ref(&self)->&str{self.as_str()}}
impl std::ops::Deref for AtomId{type Target=str;fn deref(&self)->&str{self.as_str()}}
/// Rust host convenience for trusted constant/test names. All compiler,
/// deserialization and dynamic input paths must use try_intern instead.
impl From<&str> for AtomId{fn from(name:&str)->Self{Self::try_intern(name).expect("trusted Atom name")}}
impl From<String> for AtomId{fn from(name:String)->Self{Self::from(name.as_str())}}
impl From<std::sync::Arc<str>> for AtomId{fn from(name:std::sync::Arc<str>)->Self{Self::from(name.as_ref())}}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]
    fn identity_is_a_machine_word_and_does_not_depend_on_name_storage(){
        assert_eq!(std::mem::size_of::<AtomId>(),8);
        let a=AtomId::try_intern("状态").unwrap();
        let owned=String::from("状态");
        let b=AtomId::try_intern(&owned).unwrap();
        assert_eq!(a,b);
        assert_ne!(a,AtomId::try_intern("ready").unwrap());
        assert_eq!(a.len(),6);
        assert_eq!(a.as_str(),"状态");
        assert_eq!(AtomId::from_raw(a.raw()),Some(a));
        assert!(AtomId::from_raw(a.raw()^(1<<LEN_SHIFT)).is_none());
        assert!(AtomId::from_raw(0).is_none());
        assert!(AtomId::from_raw(u64::MAX).is_none());
        assert!(AtomId::try_intern(&"x".repeat(256)).is_err());
        assert!(AtomId::existing("unregistered-test-name-a6e41").is_none());
    }
    #[test]
    fn concurrent_interning_retains_exactly_one_identity(){
        let threads=(0..8).map(|_|std::thread::spawn(||{
            (0..128).map(|n|AtomId::try_intern(&format!("atom-concurrent-{n}")).unwrap()).collect::<Vec<_>>()
        })).collect::<Vec<_>>();
        let results=threads.into_iter().map(|t|t.join().unwrap()).collect::<Vec<_>>();
        assert!(results.windows(2).all(|pair|pair[0]==pair[1]));
    }
    #[test]
    fn quota_rejects_new_names_but_keeps_existing_entries(){
        let mut shard=Shard::default();
        let a=shard.insert(0,"a",1,1).unwrap();
        assert_eq!(shard.insert(0,"a",1,1),Ok(a));
        assert_eq!(shard.insert(0,"b",1,1),Err(AtomError::Quota));
        assert_eq!(shard.bytes,1);
        assert_eq!(shard.names.len(),1);
    }
}
