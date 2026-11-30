//! Crash-consistent (per process) append-only release counter journal.
//! This detects accidental truncation/corruption; it is NOT an adversarially
//! secure monotonic counter against rollback of an entire filesystem snapshot.
//! Production requires a hardware-sealed or external consensus-backed minimum.
use sha2::{Digest,Sha256};
use std::fs::{File,OpenOptions};
use std::io::{Read,Seek,SeekFrom,Write};
use std::path::Path;
use std::sync::{Mutex,MutexGuard};
const MAGIC:&[u8;8]=b"UCELLCNT";
const DOMAIN:&[u8]=b"UCELL-COUNTER-JOURNAL-v1\0";
const RECORD:usize=8+8+8+32;
const MAX_LOG:usize=8*1024*1024;
#[derive(Debug)]
pub enum Error{Io(std::io::Error),Corrupt,Capacity,Rollback}
impl From<std::io::Error> for Error{fn from(err:std::io::Error)->Self{Self::Io(err)}}
fn lock<T>(m:&Mutex<T>)->MutexGuard<'_,T>{
 m.lock().unwrap_or_else(|p|p.into_inner())
}
fn digest(previous:&[u8;32],sequence:u64,counter:u64)->[u8;32]{
 let mut hash=Sha256::new();
 hash.update(DOMAIN);hash.update(previous);
 hash.update(sequence.to_le_bytes());hash.update(counter.to_le_bytes());
 hash.finalize().into()
}
struct State{
 file:File,
 highest:u64,
 sequence:u64,
 last_digest:[u8;32],
 size:usize,
 poisoned:bool,
}
pub struct CounterJournal{inner:Mutex<State>}
impl CounterJournal{
 /// The journal file must be private to a single Runtime instance.
 /// Multi-process sharing requires external synchronization/fencing.
 pub fn open(path:&Path)->Result<Self,Error>{
  let mut file=OpenOptions::new().read(true).append(true).create(true).open(path)?;
  let meta=file.metadata()?;
  if !meta.is_file(){return Err(Error::Corrupt);}
  if meta.len()>MAX_LOG as u64{return Err(Error::Capacity);}
  // Append handles do not guarantee their initial read cursor is at BOF.
  // Always explicitly replay the full journal before deriving the floor.
  file.seek(SeekFrom::Start(0))?;
  let mut contents=Vec::new();
  file.read_to_end(&mut contents)?;
  if contents.len()%RECORD!=0{return Err(Error::Corrupt);}
  let mut highest=0;
  let mut sequence=0u64;
  let mut previous=[0u8;32];
  for record in contents.as_chunks::<RECORD>().0{
   if &record[..8]!=MAGIC{return Err(Error::Corrupt);}
   let seq=u64::from_le_bytes(record[8..16].try_into().map_err(|_|Error::Corrupt)?);
   let counter=u64::from_le_bytes(record[16..24].try_into().map_err(|_|Error::Corrupt)?);
   let hash:[u8;32]=record[24..56].try_into().map_err(|_|Error::Corrupt)?;
   if seq!=sequence+1||counter<=highest||digest(&previous,seq,counter)!=hash{
    return Err(Error::Corrupt);
   }
   sequence=seq;highest=counter;previous=hash;
  }
  Ok(Self{inner:Mutex::new(State{
   file,highest,sequence,last_digest:previous,size:contents.len(),poisoned:false,
  })})
 }
 pub fn highest(&self)->u64{lock(&self.inner).highest}
 /// Durable watermark is advanced before a release becomes the active default.
 /// If sync_all fails, the current process refuses activation.
 pub fn advance(&self,counter:u64)->Result<(),Error>{
  let mut state=lock(&self.inner);
  if state.poisoned{return Err(Error::Corrupt);}
  if counter<state.highest{return Err(Error::Rollback);}
  if counter==state.highest{return Ok(());}
  if state.size.checked_add(RECORD).is_none_or(|len|len>MAX_LOG){
   return Err(Error::Capacity);
  }
  let sequence=state.sequence.checked_add(1).ok_or(Error::Capacity)?;
  let hash=digest(&state.last_digest,sequence,counter);
  let mut bytes=Vec::with_capacity(RECORD);
  bytes.extend_from_slice(MAGIC);
  bytes.extend_from_slice(&sequence.to_le_bytes());
  bytes.extend_from_slice(&counter.to_le_bytes());
  bytes.extend_from_slice(&hash);
  if let Err(e)=state.file.write_all(&bytes).and_then(|_|state.file.sync_all()){
   // Any partial write/fsync error is terminal for this journal instance.
   // A clean restart must validate the complete on-disk chain.
   state.poisoned=true;return Err(Error::Io(e));
  }
  state.highest=counter;
  state.sequence=sequence;
  state.last_digest=hash;
  state.size+=RECORD;
  Ok(())
 }
}
#[cfg(test)]
mod tests{
 use super::*;
 use std::time::{SystemTime,UNIX_EPOCH};
 #[test]
 fn remembers_watermark_across_open(){
  let nonce=SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
  let path=std::env::temp_dir().join(format!("ucell-counter-{}-{nonce}",std::process::id()));
  {
   let journal=CounterJournal::open(&path).unwrap();
   journal.advance(2).unwrap();
   journal.advance(4).unwrap();
   assert!(matches!(journal.advance(3),Err(Error::Rollback)));
  }
  assert_eq!(CounterJournal::open(&path).unwrap().highest(),4);
  std::fs::remove_file(path).unwrap();
 }
}
