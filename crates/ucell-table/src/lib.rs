//! Bounded sharded shared table (ETS-inspired), without transactions/indexes.
use std::collections::{HashMap,hash_map::RandomState};
use std::hash::{Hash,Hasher,BuildHasher};
use std::sync::atomic::{AtomicUsize,Ordering};
use std::sync::{RwLock,RwLockReadGuard,RwLockWriteGuard};
fn read<T>(m:&RwLock<T>)->RwLockReadGuard<'_,T>{
 m.read().unwrap_or_else(|p|p.into_inner())
}
fn write<T>(m:&RwLock<T>)->RwLockWriteGuard<'_,T>{
 m.write().unwrap_or_else(|p|p.into_inner())
}
#[derive(Debug,PartialEq,Eq)]
pub enum TableError<V>{Full(V)}
pub struct ShardedTable<K,V>{
 shards:Vec<RwLock<HashMap<K,V>>>,
 // Per-table randomized sharding prevents user-chosen keys from
 // consistently concentrating in one worker shard.
 shard_hash:RandomState,
 size:AtomicUsize,max_entries:usize,
}
impl<K:Hash+Eq,V> ShardedTable<K,V>{
 pub fn new(shards:usize,max_entries:usize)->Self{
  assert!(shards>0);
  Self{shards:(0..shards).map(|_|RwLock::new(HashMap::new())).collect(),
   shard_hash:RandomState::new(),
   size:AtomicUsize::new(0),max_entries}
 }
 fn shard<Q:Hash+?Sized>(&self,key:&Q)->usize{
  let mut hasher=self.shard_hash.build_hasher();
  key.hash(&mut hasher);(hasher.finish() as usize)%self.shards.len()
 }
 pub fn len(&self)->usize{self.size.load(Ordering::Acquire)}
 pub fn insert(&self,key:K,value:V)->Result<Option<V>,TableError<V>>{
  let mut map=write(&self.shards[self.shard(&key)]);
  if map.contains_key(&key){return Ok(map.insert(key,value));}
  loop{
   let count=self.size.load(Ordering::Acquire);
   if count>=self.max_entries{return Err(TableError::Full(value));}
   if self.size.compare_exchange_weak(count,count+1,
    Ordering::AcqRel,Ordering::Acquire).is_ok(){break;}
  }
  map.insert(key,value);Ok(None)
 }
 pub fn remove(&self,key:&K)->Option<V>{
  let mut map=write(&self.shards[self.shard(key)]);
  let result=map.remove(key);
  if result.is_some(){self.size.fetch_sub(1,Ordering::AcqRel);}
  result
 }
 pub fn with<R>(&self,key:&K,f:impl FnOnce(Option<&V>)->R)->R{
  let map=read(&self.shards[self.shard(key)]);
  f(map.get(key))
 }
 /// Returns an owned copy without keeping a shard lock during
 /// user processing. Prefer this to re-entering the table from with().
 pub fn get_cloned(&self,key:&K)->Option<V> where V:Clone{
  let map=read(&self.shards[self.shard(key)]);
  map.get(key).cloned()
 }
 /// Callback executes under a shard WRITE lock. Never re-enter this
 /// table from inside the callback or block on another Actor.
 pub fn update<R>(&self,key:&K,f:impl FnOnce(Option<&mut V>)->R)->R{
  let mut map=write(&self.shards[self.shard(key)]);
  f(map.get_mut(key))
 }
}
#[cfg(test)]
mod tests{
 use super::*;
 #[test]
 fn cloned_reads_do_not_borrow_shards_across_user_operations(){
  let table=ShardedTable::new(8,4);
  table.insert("key",String::from("original")).unwrap();
  let owned=table.get_cloned(&"key").unwrap();
  table.update(&"key",|current|current.unwrap().push_str("-new"));
  assert_eq!(owned,"original");
  assert_eq!(table.get_cloned(&"key").as_deref(),Some("original-new"));
  assert_eq!(table.get_cloned(&"absent"),None);
 }
 #[test]
 fn bounds_and_replace(){
  let table=ShardedTable::new(4,2);
  assert_eq!(table.insert(1,10),Ok(None));
  assert_eq!(table.insert(2,20),Ok(None));
  assert_eq!(table.insert(3,30),Err(TableError::Full(30)));
  assert_eq!(table.insert(1,11),Ok(Some(10)));
  assert_eq!(table.remove(&2),Some(20));
  assert_eq!(table.len(),1);
 }
}
