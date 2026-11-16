//! Publicly known disposable signer for the publish command example only.
use std::{collections::BTreeMap,path::{Path,PathBuf},fs,io::Write};
use ed25519_dalek::SigningKey;
fn write(path:&Path,bytes:&[u8]){let mut file=fs::OpenOptions::new().write(true).create_new(true).open(path).unwrap();file.write_all(bytes).unwrap();}
fn source(actor:&str,bump:i64,new:bool)->String{
 let extra=if new{" @id(3) added:String=\"new\""}else{""};
 format!("actor {actor}{{state{{@id(1) total:i64=0 @id(2) label:String=\"kept\"{extra}}} on @id(1) Add(value:i64)->i64{{state.total+=value+{bump};return state.total;}} on @id(2) Total()->i64{{return state.total;}}}}")
}
fn main(){
 let output=PathBuf::from(std::env::args_os().nth(1).expect("output directory required"));fs::create_dir_all(&output).unwrap();let key=SigningKey::from_bytes(&[93;32]);
 for(version,counter_bump,ledger_bump)in [(1,0,0),(2,100,200),(3,1000,2000)]{
  let entries=BTreeMap::from([
   (ucell_eval::spawn::DESCRIPTOR.into(),ucell_arb::Entry{kind:2,bytes:b"UCELL-SOURCE-SPAWN-1\ncounter|src/counter.cer|Counter|4|Add,Total|no-io|-\nledger|src/ledger.cer|Ledger|4|Add,Total|no-io|-\n".to_vec()}),
   ("src/counter.cer".into(),ucell_arb::Entry{kind:2,bytes:source("Counter",counter_bump,version>1).into_bytes()}),
   ("src/ledger.cer".into(),ucell_arb::Entry{kind:2,bytes:source("Ledger",ledger_bump,version>1).into_bytes()})]);
  let bundle=ucell_arb::Bundle{manifest:b"publish command fixture".to_vec(),target:ucell_eval::spawn::TARGET.into(),abi_major:1,entries};
  write(&output.join(format!("v{version}.arb")),&ucell_arb::sign(&bundle,&key,"fixture-only",version as u64).unwrap());
 }
 write(&output.join("fixture.pub"),key.verifying_key().as_bytes());println!("Generated TEST-ONLY v1/v2/v3 source packages.");
}
