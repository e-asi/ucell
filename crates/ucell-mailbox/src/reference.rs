//! Opaque correlation references, independent of message-kind tags.
//! One random 128-bit process incarnation plus a checked global serial.
use std::sync::{OnceLock,atomic::{AtomicU64,Ordering}};

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum RefError { Entropy, Exhausted, Invalid }
#[derive(Clone,Copy,Debug,PartialEq,Eq,Hash,PartialOrd,Ord)]
pub struct Reference { incarnation:[u64;2], serial:u64 }
impl Reference {
    pub fn fresh()->Result<Self,RefError>{
        static INCARNATION:OnceLock<Result<[u64;2],RefError>>=OnceLock::new();
        static NEXT:AtomicU64=AtomicU64::new(1);
        let incarnation=*INCARNATION.get_or_init(||{
            let mut bytes=[0u8;16];getrandom::fill(&mut bytes).map_err(|_|RefError::Entropy)?;
            let value=[u64::from_le_bytes(bytes[..8].try_into().unwrap()),u64::from_le_bytes(bytes[8..].try_into().unwrap())];
            if value==[0,0]{return Err(RefError::Entropy);}Ok(value)
        }).as_ref().map_err(|error|*error)?;
        let serial=NEXT.fetch_update(Ordering::Relaxed,Ordering::Relaxed,|serial|serial.checked_add(1)).map_err(|_|RefError::Exhausted)?;
        Ok(Self{incarnation,serial})
    }
    pub fn parts(self)->[u64;3]{[self.incarnation[0],self.incarnation[1],self.serial]}
    /// Host wire boundary; references identify requests, not authentication.
    pub fn from_parts(parts:[u64;3])->Result<Self,RefError>{
        if parts[..2]==[0,0]||parts[2]==0{return Err(RefError::Invalid);}
        Ok(Self{incarnation:[parts[0],parts[1]],serial:parts[2]})
    }
}
