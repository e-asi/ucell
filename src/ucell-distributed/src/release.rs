//! Explicit deployment control referring only to preverified installed code.
use crate::rpc::Error;
pub use ucell_mailbox::Reference;
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Action{Prepare,Status,Commit,Release,Abort,Drain}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Phase{Draining,Prepared,Committed,Released,Aborted,Failed,InDoubt,Drained}
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct Command{pub transaction:Reference,pub release:[u8;32],pub action:Action,pub drain_ms:u32}
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct Reply{pub transaction:Reference,pub release:[u8;32],pub phase:Phase,pub actors:u32,pub detail:String}
fn identity(bytes:&[u8])->Result<(Reference,[u8;32]),Error>{
 if bytes.len()<56{return Err(Error::Protocol);}
 let parts=std::array::from_fn(|index|u64::from_le_bytes(bytes[index*8..index*8+8].try_into().unwrap()));
 let transaction=Reference::from_parts(parts).map_err(|_|Error::Protocol)?;let release=bytes[24..56].try_into().unwrap();
 if release==[0;32]{return Err(Error::Protocol);}Ok((transaction,release))
}
fn prefix(transaction:Reference,release:[u8;32],kind:u8)->Vec<u8>{let mut out=b"UCRL1".to_vec();out.push(kind);for part in transaction.parts(){out.extend_from_slice(&part.to_le_bytes());}out.extend_from_slice(&release);out}
impl Command{
 pub fn encode(&self)->Result<Vec<u8>,Error>{let action=match self.action{Action::Prepare=>1,Action::Status=>2,Action::Commit=>3,Action::Release=>4,Action::Abort=>5,Action::Drain=>6};let mut out=prefix(self.transaction,self.release,action);out.extend_from_slice(&self.drain_ms.to_le_bytes());Self::decode(&out)?;Ok(out)}
 pub fn decode(bytes:&[u8])->Result<Self,Error>{
  if bytes.len()!=66||&bytes[..5]!=b"UCRL1"{return Err(Error::Protocol);}
  let(transaction,release)=identity(&bytes[6..])?;
  let action=match bytes[5]{1=>Action::Prepare,2=>Action::Status,3=>Action::Commit,4=>Action::Release,5=>Action::Abort,6=>Action::Drain,_=>return Err(Error::Protocol)};
  let drain_ms=u32::from_le_bytes(bytes[62..].try_into().unwrap());
  let begin=matches!(action,Action::Prepare|Action::Drain);
  if (begin&&!(1..=3_600_000).contains(&drain_ms))||(!begin&&drain_ms!=0){return Err(Error::Protocol);}
  Ok(Self{transaction,release,action,drain_ms})
 }
}
impl Reply{
 pub fn encode(&self)->Result<Vec<u8>,Error>{
  if self.detail.len()>128{return Err(Error::Limit);}
  let kind=match self.phase{Phase::Draining=>1,Phase::Prepared=>2,Phase::Committed=>3,Phase::Released=>4,Phase::Aborted=>5,Phase::Failed=>6,Phase::InDoubt=>7,Phase::Drained=>8};
  let mut out=prefix(self.transaction,self.release,kind);out.extend_from_slice(&self.actors.to_le_bytes());out.push(self.detail.len() as u8);out.extend_from_slice(self.detail.as_bytes());Self::decode(&out)?;Ok(out)
 }
 pub fn decode(bytes:&[u8])->Result<Self,Error>{
  if bytes.len()<67||bytes.len()>195||&bytes[..5]!=b"UCRL1"||bytes.len()!=67+bytes[66] as usize{return Err(Error::Protocol);}
  let(transaction,release)=identity(&bytes[6..])?;let phase=match bytes[5]{1=>Phase::Draining,2=>Phase::Prepared,3=>Phase::Committed,4=>Phase::Released,5=>Phase::Aborted,6=>Phase::Failed,7=>Phase::InDoubt,8=>Phase::Drained,_=>return Err(Error::Protocol)};
  Ok(Self{transaction,release,phase,actors:u32::from_le_bytes(bytes[62..66].try_into().unwrap()),detail:std::str::from_utf8(&bytes[67..]).map_err(|_|Error::Protocol)?.into()})
 }
}
#[path="release_coordinator.rs"] mod coordinator;
pub use coordinator::{Coordinator,CoordinatorPhase};
#[cfg(test)]
mod tests{
 use super::*;
 #[test]
 fn coordinated_release_codec_rejects_malformed_control(){
  let command=Command{transaction:Reference::fresh().unwrap(),release:[3;32],action:Action::Prepare,drain_ms:100};
  let bytes=command.encode().unwrap();assert_eq!(Command::decode(&bytes).unwrap(),command);
  for length in 0..bytes.len(){assert!(Command::decode(&bytes[..length]).is_err());}
  let mut bad=bytes.clone();bad.push(0);assert!(Command::decode(&bad).is_err());
  for(index,value)in [(5,9),(30,0)]{let mut bad=bytes.clone();if index==30{bad[30..62].fill(value)}else{bad[index]=value;}assert!(Command::decode(&bad).is_err());}
  let mut bad=bytes.clone();bad[5]=3;assert!(Command::decode(&bad).is_err());
  let reply=Reply{transaction:command.transaction,release:command.release,phase:Phase::InDoubt,actors:3,detail:"需要协调".into()};
  let bytes=reply.encode().unwrap();assert_eq!(Reply::decode(&bytes).unwrap(),reply);
  for length in 0..bytes.len(){assert!(Reply::decode(&bytes[..length]).is_err());}
  let mut bad=bytes.clone();bad.push(0);assert!(Reply::decode(&bad).is_err());
  let mut bad=bytes;bad[67]=255;assert!(Reply::decode(&bad).is_err());
 }
}
