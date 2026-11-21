//! Disposable PUBLICLY KNOWN fixture signer; do not trust this key in service.
use std::{collections::BTreeMap,fs,path::{Path,PathBuf},io::Write};
use ed25519_dalek::SigningKey;
fn write(path:&Path,bytes:&[u8]){let mut file=fs::OpenOptions::new().write(true).create_new(true).open(path).unwrap();file.write_all(bytes).unwrap();}
fn main(){
 let output=PathBuf::from(std::env::args_os().nth(1).expect("output directory required"));fs::create_dir_all(&output).unwrap();
 let key=SigningKey::from_bytes(&[85;32]);
 for(name,counter,source)in [("manager-3.arb",3,include_bytes!("../../../examples/group-hot-update/v1.cer").as_slice()),("manager-7.arb",7,include_bytes!("../../../examples/group-hot-update/package/src/main.cer").as_slice())]{
  let entries=BTreeMap::from([
   ("metadata/spawn-entries.txt".into(),ucell_arb::Entry{kind:2,bytes:include_bytes!("../../../examples/group-hot-update/package/metadata/spawn-entries.txt").to_vec()}),
   ("src/main.cer".into(),ucell_arb::Entry{kind:2,bytes:source.to_vec()})]);
  let bundle=ucell_arb::Bundle{manifest:include_bytes!("../../../examples/group-hot-update/package/ucell.toml").to_vec(),target:ucell_eval::spawn::TARGET.into(),abi_major:1,entries};
  write(&output.join(name),&ucell_arb::sign(&bundle,&key,"fixture-only",counter).unwrap());
 }
 write(&output.join("fixture.pub"),key.verifying_key().as_bytes());println!("Generated test-only old/new group releases.");
}
