//! Segmented Actor directory. IDs remain opaque monotonic identities; pages
//! do not change wire representation or allow an old ID to name a new Actor.
//! Sparse pages allocate only occupied entries. Dense pages use direct slots.
use std::collections::HashMap;
use std::sync::{Arc,RwLock};

const SHARDS:usize=64;
const PAGE_SLOTS:usize=64;
const PROMOTE:usize=24;
const DEMOTE:usize=8;

enum Page<T>{
    One(u8,Arc<T>),
    Sparse(Vec<(u8,Arc<T>)>),
    Dense{slots:Box<[Option<Arc<T>>;PAGE_SLOTS]>,live:usize},
}
impl<T> Page<T>{
    fn get(&self,slot:u8)->Option<&Arc<T>>{
        match self{
            Self::One(index,value)=>(*index==slot).then_some(value),
            Self::Sparse(entries)=>entries.binary_search_by_key(&slot,|e|e.0).ok().map(|i|&entries[i].1),
            Self::Dense{slots,..}=>slots[slot as usize].as_ref(),
        }
    }
    fn insert(&mut self,slot:u8,value:Arc<T>)->Option<Arc<T>>{
        match self{
            Self::One(index,old) if *index==slot=>Some(std::mem::replace(old,value)),
            Self::One(index,old)=>{
                let mut entries=vec![(*index,Arc::clone(old)),(slot,value)];
                entries.sort_unstable_by_key(|e|e.0);
                *self=Self::Sparse(entries);
                None
            }
            Self::Sparse(entries)=>match entries.binary_search_by_key(&slot,|e|e.0){
                Ok(i)=>Some(std::mem::replace(&mut entries[i].1,value)),
                Err(i)=>{
                    entries.insert(i,(slot,value));
                    if entries.len()>=PROMOTE{
                        let live=entries.len();
                        let mut slots=Box::new(std::array::from_fn(|_|None));
                        for (i,value) in std::mem::take(entries){slots[i as usize]=Some(value);}
                        *self=Self::Dense{slots,live};
                    }
                    None
                }
            },
            Self::Dense{slots,live}=>{
                let old=slots[slot as usize].replace(value);
                if old.is_none(){*live+=1;}
                old
            }
        }
    }
    // Return (removed, page_empty). Shrink sparse pages after occupancy drops.
    fn remove(&mut self,slot:u8)->(Option<Arc<T>>,bool){
        match self{
            Self::One(index,value)=>{
                if *index!=slot{return (None,false);}
                (Some(Arc::clone(value)),true)
            }
            Self::Sparse(entries)=>{
                let Ok(i)=entries.binary_search_by_key(&slot,|e|e.0) else{return (None,false)};
                let removed=entries.remove(i).1;
                if entries.len()==1{
                    let (index,value)=entries.pop().unwrap();
                    *self=Self::One(index,value);
                }
                (Some(removed),false)
            }
            Self::Dense{slots,live}=>{
                let old=slots[slot as usize].take();
                if old.is_none(){return (None,false);}
                *live-=1;
                if *live<=DEMOTE{
                    let mut entries=Vec::with_capacity(*live);
                    for (index,value) in slots.iter_mut().enumerate(){
                        if let Some(value)=value.take(){entries.push((index as u8,value));}
                    }
                    if entries.len()==1{
                        let (index,value)=entries.pop().unwrap();
                        *self=Self::One(index,value);
                    }else{
                        *self=Self::Sparse(entries);
                    }
                }
                (old,false)
            }
        }
    }
}
type Shard<T>=RwLock<HashMap<u64,Page<T>>>;

pub(super) struct Directory<T>{shards:[Shard<T>;SHARDS]}
impl<T> Default for Directory<T>{
    fn default()->Self{Self{shards:std::array::from_fn(|_|RwLock::new(HashMap::new()))}}
}
impl<T> Directory<T>{
    #[inline]
    fn address(id:u64)->(usize,u64,u8){
        // Stripe consecutive IDs over the shards, then group 64 local IDs
        // per page. No page allocation scales with the maximum ID.
        let local=id/SHARDS as u64;
        ((id as usize)&(SHARDS-1),local/PAGE_SLOTS as u64,(local%PAGE_SLOTS as u64) as u8)
    }
    pub(super) fn insert(&self,id:u64,actor:Arc<T>){
        use std::collections::hash_map::Entry;
        let (shard,page,slot)=Self::address(id);
        let old={
            let mut pages=self.shards[shard].write().unwrap_or_else(|e|e.into_inner());
            match pages.entry(page){
                Entry::Vacant(entry)=>{entry.insert(Page::One(slot,actor));None}
                Entry::Occupied(mut entry)=>entry.get_mut().insert(slot,actor),
            }
        };
        drop(old);
    }
    #[inline]
    pub(crate) fn get(&self,id:u64)->Option<Arc<T>>{
        let (shard,page,slot)=Self::address(id);
        let pages=self.shards[shard].read().unwrap_or_else(|e|e.into_inner());
        pages.get(&page)?.get(slot).cloned()
    }
    pub(super) fn remove(&self,id:u64){
        let (shard,page,slot)=Self::address(id);
        let removed={
            let mut pages=self.shards[shard].write().unwrap_or_else(|e|e.into_inner());
            let Some(entry)=pages.get_mut(&page) else{return};
            let (removed,empty)=entry.remove(slot);
            if empty{pages.remove(&page);}
            removed
        };
        // Destruction can call back into VM code. Never do it under a shard lock.
        drop(removed);
    }
    pub(super) fn clear(&self){
        for shard in &self.shards{
            let old=std::mem::take(&mut *shard.write().unwrap_or_else(|e|e.into_inner()));
            drop(old);
        }
    }
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]
    fn segmented_actor_directory_promotes_demotes_and_rejects_stale_ids(){
        let directory=Directory::<u64>::default();
        let base=SHARDS as u64*PAGE_SLOTS as u64*3+7;
        for slot in 0..PAGE_SLOTS{
            let id=base+slot as u64*SHARDS as u64;
            directory.insert(id,Arc::new(id));
        }
        let (shard,page,_)=Directory::<u64>::address(base);
        assert!(matches!(directory.shards[shard].read().unwrap().get(&page),Some(Page::Dense{live,..}) if *live==PAGE_SLOTS));
        for slot in 0..PAGE_SLOTS{
            let id=base+slot as u64*SHARDS as u64;
            assert_eq!(directory.get(id).as_deref(),Some(&id));
        }
        let far=u64::MAX;
        directory.insert(far,Arc::new(far));
        directory.insert(base,Arc::new(11));
        assert_eq!(directory.get(base).as_deref(),Some(&11));
        for slot in 1..PAGE_SLOTS{
            let id=base+slot as u64*SHARDS as u64;
            directory.remove(id);
            assert!(directory.get(id).is_none());
        }
        assert!(matches!(directory.shards[shard].read().unwrap().get(&page),Some(Page::One(..))));
        directory.remove(base);
        assert!(directory.shards[shard].read().unwrap().get(&page).is_none());
        assert_eq!(directory.get(far).as_deref(),Some(&far));
        directory.clear();
        assert!(directory.get(far).is_none());
    }
    #[test]
    fn segmented_actor_directory_concurrent_reads_survive_page_mutation(){
        let directory=Arc::new(Directory::<u64>::default());
        directory.insert(1,Arc::new(9));
        std::thread::scope(|scope|{
            for _ in 0..4{
                let directory=Arc::clone(&directory);
                scope.spawn(move||{
                    for _ in 0..10_000{assert_eq!(directory.get(1).as_deref(),Some(&9));}
                });
            }
            for _ in 0..100{
                for i in 1..PAGE_SLOTS{
                    let id=1+i as u64*SHARDS as u64;
                    directory.insert(id,Arc::new(id));
                }
                for i in 1..PAGE_SLOTS{directory.remove(1+i as u64*SHARDS as u64);}
            }
        });
        assert_eq!(directory.get(1).as_deref(),Some(&9));
    }
}
