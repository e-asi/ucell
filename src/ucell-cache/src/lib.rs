//! Verified native image staging in an operator-protected private cache.
//! Trusted directory ownership and full dependency closure must be enforced
//! externally; this is not an untrusted multi-user TOCTOU-proof filesystem API.
use sha2::{Digest,Sha256};
use std::fs::{self,OpenOptions};
use std::io::{self,Write};
use std::path::{Path,PathBuf};
use std::sync::atomic::{AtomicU64,Ordering};
use ucell_arb::VerifiedBundle;

#[derive(Debug)]
pub enum Error{
 Io(io::Error),WrongTarget,WrongAbi,Missing,WrongKind,InvalidPath,HashMismatch,
}
impl From<io::Error> for Error{fn from(e:io::Error)->Self{Self::Io(e)}}
#[derive(Debug,Clone)]
pub struct StagedImage{
 pub path:PathBuf,pub sha256:[u8;32],pub release_id:[u8;32],
}
pub struct ImageCache{root:PathBuf,counter:AtomicU64}
fn hex(bytes:&[u8])->String{
 bytes.iter().map(|b|format!("{b:02x}")).collect::<String>()
}
fn sha(bytes:&[u8])->[u8;32]{Sha256::digest(bytes).into()}
fn verify_regular(path:&Path,expected:&[u8;32])->Result<(),Error>{
 let meta=fs::symlink_metadata(path)?;
 if !meta.file_type().is_file(){return Err(Error::InvalidPath);}
 if sha(&fs::read(path)?)!=*expected{return Err(Error::HashMismatch);}
 Ok(())
}
impl ImageCache{
 /// Root directory MUST be controlled by the hosting process, not by
 /// untrusted users or the package itself.
 fn reject_symlinks_in_path(path:&Path)->Result<(),Error>{
  // Rebuild path from components so trailing `/` cannot dereference a symlink under POSIX lstat,
  // and check every existing prefix so ancestor symlinks are rejected before create_dir_all.
  let mut cur=PathBuf::new();
  for comp in path.components(){
   cur.push(comp);
   if matches!(comp,std::path::Component::RootDir|std::path::Component::Prefix(_)|std::path::Component::CurDir){
    continue;
   }
   match fs::symlink_metadata(&cur){
    Ok(meta)=>{
     if meta.file_type().is_symlink()||!meta.file_type().is_dir(){
      return Err(Error::InvalidPath);
     }
    }
    Err(e) if e.kind()==io::ErrorKind::NotFound=>break,
    Err(e)=>return Err(Error::Io(e)),
   }
  }
  Ok(())
 }
 pub fn open(root:&Path)->Result<Self,Error>{
  Self::reject_symlinks_in_path(root)?;
  let normalized:PathBuf=root.components().collect();
  match fs::symlink_metadata(&normalized){
   Ok(meta)=>{
    if meta.file_type().is_symlink()||!meta.file_type().is_dir(){
     return Err(Error::InvalidPath);
    }
   }
   Err(e) if e.kind()==io::ErrorKind::NotFound=>{
    fs::create_dir_all(&normalized)?;
   }
   Err(e)=>return Err(Error::Io(e)),
  }
  let root=normalized.canonicalize()?;
  let meta=fs::symlink_metadata(&root)?;
  if !meta.file_type().is_dir()||meta.file_type().is_symlink(){
   return Err(Error::InvalidPath);
  }
  #[cfg(unix)]
  {
   use std::os::unix::fs::PermissionsExt;
   fs::set_permissions(&root,fs::Permissions::from_mode(0o700))?;
  }
  Ok(Self{root,counter:AtomicU64::new(1)})
 }
 pub fn stage(
  &self,bundle:&VerifiedBundle,name:&str,expected_target:&str
 )->Result<StagedImage,Error>{
  if bundle.bundle().target!=expected_target{return Err(Error::WrongTarget);}
  if bundle.bundle().abi_major!=1{return Err(Error::WrongAbi);}
  let entry=bundle.bundle().entries.get(name).ok_or(Error::Missing)?;
  if entry.kind!=1{return Err(Error::WrongKind);}
  let extension=if name.ends_with(".dll"){"dll"}
   else if name.ends_with(".so"){"so"}
   else if name.ends_with(".dylib"){"dylib"}
   else{return Err(Error::WrongKind);};
  let release=bundle.release_id();
  let codehash=sha(&entry.bytes);
  let directory=self.root.join(hex(&release));
  match fs::create_dir(&directory){
   Ok(())=>{},
   Err(e) if e.kind()==io::ErrorKind::AlreadyExists=>{},
   Err(e)=>return Err(Error::Io(e)),
  }
  let meta=fs::symlink_metadata(&directory)?;
  if !meta.file_type().is_dir(){return Err(Error::InvalidPath);}
  #[cfg(unix)]
  {
   use std::os::unix::fs::PermissionsExt;
   fs::set_permissions(&directory,fs::Permissions::from_mode(0o700))?;
  }
  let output=directory.join(format!("{}.{}",hex(&codehash),extension));
  if output.exists(){
   verify_regular(&output,&codehash)?;
   return Ok(StagedImage{path:output,sha256:codehash,release_id:release});
  }
  let nonce=self.counter.fetch_add(1,Ordering::Relaxed);
  let temp=directory.join(format!("{}.tmp.{}.{}",hex(&codehash),std::process::id(),nonce));
  let mut file=OpenOptions::new().create_new(true).write(true).open(&temp)?;
  let result=(||->Result<(),Error>{
   file.write_all(&entry.bytes)?;
   file.sync_all()?;
   #[cfg(unix)]
   {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(&temp,fs::Permissions::from_mode(0o400))?;
   }
   fs::rename(&temp,&output)?;
   verify_regular(&output,&codehash)?;
   Ok(())
  })();
  if result.is_err(){let _=fs::remove_file(&temp);}
  result?;
  Ok(StagedImage{path:output,sha256:codehash,release_id:release})
 }
 pub fn root(&self)->&Path{&self.root}
}

#[cfg(all(test, unix))]
mod cache_symlink_tests {
    use super::*;
    use std::os::unix::fs::symlink;

    #[test]
    fn open_rejects_symlink_root() {
        let base = std::env::temp_dir().join(format!("ucell-cache-symlink-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let real = base.join("real");
        let link = base.join("link");
        fs::create_dir_all(&real).unwrap();
        symlink(&real, &link).unwrap();
        assert!(matches!(ImageCache::open(&link), Err(Error::InvalidPath)));
        let _ = fs::remove_dir_all(&base);
    }
}
