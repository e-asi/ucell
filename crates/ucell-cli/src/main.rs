//! Offline ARB pack/sign/verify CLI. No executable loading or extraction.
//! key-file: 32 raw private key bytes or 64 ASCII hex chars; keep it offline.
use std::collections::{BTreeMap,HashMap};
use std::env;
use std::fs;
use std::path::{Path,PathBuf};
use std::process;
use ed25519_dalek::{SigningKey,VerifyingKey};
use ucell_arb::{sign,verify,Bundle,Entry};

fn usage()->String{
 "Usage:
  ucell bundle sign DIR TARGET KEY_FILE KEY_ID COUNTER OUTPUT.arb
  ucell bundle verify FILE.arb KEY_ID PUBLIC_KEY_FILE MIN_COUNTER

Sign input directory must include ucell.toml. Executables are .so/.dll.
No package content is executed by these commands."
 .into()
}
fn decode_hex(text:&str)->Result<Vec<u8>,String>{
 if !text.len().is_multiple_of(2){return Err("hex needs even length".into());}
 text.as_bytes().chunks_exact(2).map(|pair|{
  let s=std::str::from_utf8(pair).map_err(|e|e.to_string())?;
  u8::from_str_radix(s,16).map_err(|e|e.to_string())
 }).collect()
}
fn key_bytes(file:&Path)->Result<[u8;32],String>{
 let bytes=fs::read(file).map_err(|e|e.to_string())?;
 let material=if bytes.len()==32{bytes}
 else{decode_hex(std::str::from_utf8(&bytes).map_err(|e|e.to_string())?.trim())?};
 material.as_slice().try_into().map_err(|_|"key must be 32 bytes".into())
}
fn files(dir:&Path,root:&Path,output:&mut BTreeMap<String,Entry>)->Result<(),String>{
 for item in fs::read_dir(dir).map_err(|e|e.to_string())?{
  let item=item.map_err(|e|e.to_string())?;
  let meta=fs::symlink_metadata(item.path()).map_err(|e|e.to_string())?;
  if meta.file_type().is_symlink(){return Err(format!("symlink forbidden: {:?}",item.path()));}
  if meta.is_dir(){files(&item.path(),root,output)?;continue;}
  if !meta.is_file(){return Err("non-regular file in package".into());}
  let relative=item.path().strip_prefix(root).map_err(|e|e.to_string())?.to_path_buf();
  if relative==PathBuf::from("ucell.toml"){continue;}
  let name=relative.components().map(|c|c.as_os_str().to_string_lossy())
   .collect::<Vec<_>>().join("/");
  let path=item.path();
  let ext=path.extension().and_then(|e|e.to_str()).unwrap_or("");
  let kind=match ext{"so"|"dll"=>1,"schema"=>3,_=>2};
  let bytes=fs::read(&path).map_err(|e|e.to_string())?;
  if output.insert(name,Entry{kind,bytes}).is_some(){return Err("duplicate path".into());}
 }
 Ok(())
}
fn pack(args:&[String])->Result<(),String>{
 if args.len()!=8{return Err(usage());}
 let root=Path::new(&args[2]);
 if fs::symlink_metadata(root).map_err(|e|e.to_string())?.file_type().is_symlink(){
  return Err("symlink package root forbidden".into());
 }
 let manifest=fs::read(root.join("ucell.toml")).map_err(|e|e.to_string())?;
 let signing=SigningKey::from_bytes(&key_bytes(Path::new(&args[4]))?);
 let counter=args[6].parse::<u64>().map_err(|e|e.to_string())?;
 let mut entries=BTreeMap::new();
 files(root,root,&mut entries)?;
 let bundle=Bundle{manifest,target:args[3].clone(),abi_major:1,entries};
 let contents=sign(&bundle,&signing,&args[5],counter).map_err(|e|format!("{e:?}"))?;
 // Never overwrite an existing release artifact.
 let mut output=fs::OpenOptions::new().write(true).create_new(true)
  .open(&args[7]).map_err(|e|e.to_string())?;
 use std::io::Write;
 output.write_all(&contents).map_err(|e|e.to_string())?;
 output.sync_all().map_err(|e|e.to_string())?;
 println!("signed: {} bytes",contents.len());Ok(())
}
fn inspect(args:&[String])->Result<(),String>{
 if args.len()!=6{return Err(usage());}
 let contents=fs::read(&args[2]).map_err(|e|e.to_string())?;
 let key=VerifyingKey::from_bytes(&key_bytes(Path::new(&args[4]))?)
  .map_err(|e|e.to_string())?;
 let trusted=HashMap::from([(args[3].clone(),key)]);
 let min=args[5].parse::<u64>().map_err(|e|e.to_string())?;
 let verified=verify(&contents,&trusted,min).map_err(|e|format!("{e:?}"))?;
 println!("trusted key id: {}",verified.key_id());
 println!("release counter: {}",verified.release_counter());
 println!("target: {}",verified.bundle().target);
 println!("ABI: {}",verified.bundle().abi_major);
 println!("entries: {}",verified.bundle().entries.len());
 print!("content root: ");
 for byte in verified.release_id(){print!("{byte:02x}");}
 println!();
 for (name,entry) in &verified.bundle().entries{
  println!("kind={} bytes={} path={name}",entry.kind,entry.bytes.len());
 }
 Ok(())
}
fn go()->Result<(),String>{
 let args:Vec<String>=env::args().skip(1).collect();
 if args.first().map(String::as_str)!=Some("bundle"){return Err(usage());}
 // Convert to a stable vector layout: args[1] is subcommand.
 match args.get(1).map(String::as_str){
  Some("sign")=>pack(&args),
  Some("verify")=>inspect(&args),
  _=>Err(usage()),
 }
}
fn main(){if let Err(e)=go(){eprintln!("{e}");process::exit(1);}}
