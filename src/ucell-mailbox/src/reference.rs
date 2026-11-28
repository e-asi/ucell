//! Opaque correlation references, independent of message-kind tags.
//! One random 128-bit process incarnation plus a unique checked serial.
//! Serials are opaque identities, not a cross-thread arrival/time ordering.
use std::cell::Cell;
use std::sync::{OnceLock,atomic::{AtomicU64,Ordering}};

const SERIAL_BLOCK:u64=256;
static NEXT:AtomicU64=AtomicU64::new(1);
thread_local!{
    // Only identity space is reserved; no messages, quotas or memory live here.
    static SERIALS:Cell<(u64,u64)>=const{Cell::new((0,0))};
}
fn reserve_serials(next:&AtomicU64,amount:u64)->Result<(u64,u64),RefError>{
    let start=next.fetch_update(Ordering::Relaxed,Ordering::Relaxed,|n|{
        if n==u64::MAX{None}else{Some(n.saturating_add(amount))}
    }).map_err(|_|RefError::Exhausted)?;
    Ok((start,start.saturating_add(amount)))
}
fn fresh_serial()->Result<u64,RefError>{
    // A TLS destructor may create a reference after the TLS cache has
    // been destroyed. Reserve a single globally unique ID in that case.
    SERIALS.try_with(|cache|{
        let (mut start,mut end)=cache.get();
        if start==end{(start,end)=reserve_serials(&NEXT,SERIAL_BLOCK)?;}
        cache.set((start+1,end));
        Ok(start)
    }).unwrap_or_else(|_|reserve_serials(&NEXT,1).map(|(start,_)|start))
}

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum RefError { Entropy, Exhausted, Invalid }
#[derive(Clone,Copy,Debug,PartialEq,Eq,Hash,PartialOrd,Ord)]
pub struct Reference { incarnation:[u64;2], serial:u64 }
impl Reference {
    pub fn fresh()->Result<Self,RefError>{
        static INCARNATION:OnceLock<Result<[u64;2],RefError>>=OnceLock::new();
        let incarnation=*INCARNATION.get_or_init(||{
            let mut bytes=[0u8;16];getrandom::fill(&mut bytes).map_err(|_|RefError::Entropy)?;
            let value=[u64::from_le_bytes(bytes[..8].try_into().unwrap()),u64::from_le_bytes(bytes[8..].try_into().unwrap())];
            if value==[0,0]{return Err(RefError::Entropy);}Ok(value)
        }).as_ref().map_err(|error|*error)?;
        let serial=fresh_serial()?;
        Ok(Self{incarnation,serial})
    }
    pub fn parts(self)->[u64;3]{[self.incarnation[0],self.incarnation[1],self.serial]}
    /// Host wire boundary; references identify requests, not authentication.
    pub fn from_parts(parts:[u64;3])->Result<Self,RefError>{
        if parts[..2]==[0,0]||parts[2]==0{return Err(RefError::Invalid);}
        Ok(Self{incarnation:[parts[0],parts[1]],serial:parts[2]})
    }
}


#[cfg(test)]
mod tests{
    use super::*;
    #[test]
    fn reference_serial_blocks_never_wrap_or_reuse_at_exhaustion(){
        let next=AtomicU64::new(u64::MAX-257);
        assert_eq!(reserve_serials(&next,256),Ok((u64::MAX-257,u64::MAX-1)));
        assert_eq!(reserve_serials(&next,256),Ok((u64::MAX-1,u64::MAX)));
        assert_eq!(reserve_serials(&next,1),Err(RefError::Exhausted));
        assert_eq!(next.load(Ordering::Relaxed),u64::MAX);
    }
}
