//! Generate a disposable, PUBLICLY KNOWN test-signed release, never a real key.
use std::{collections::BTreeMap,fs,path::PathBuf,io::Write};
use ed25519_dalek::SigningKey;
fn write(path:PathBuf,bytes:&[u8]){
 let mut file=fs::OpenOptions::new().write(true).create_new(true).open(path).unwrap();file.write_all(bytes).unwrap();
}
fn main(){
 let output=PathBuf::from(std::env::args_os().nth(1).expect("output directory required"));
 fs::create_dir_all(&output).unwrap();
 let key=SigningKey::from_bytes(&[83;32]);
 let entries=BTreeMap::from([
  ("metadata/spawn-entries.txt".into(),ucell_arb::Entry{kind:2,bytes:include_bytes!("../../../examples/signed-hot-update/package/metadata/spawn-entries.txt").to_vec()}),
  ("src/counter.cer".into(),ucell_arb::Entry{kind:2,bytes:include_bytes!("../../../examples/signed-hot-update/package/src/counter.cer").to_vec()}),
 ]);
 let bundle=ucell_arb::Bundle{manifest:include_bytes!("../../../examples/signed-hot-update/package/ucell.toml").to_vec(),target:ucell_eval::spawn::TARGET.into(),abi_major:1,entries};
 write(output.join("counter-7.arb"),&ucell_arb::sign(&bundle,&key,"fixture-only",7).unwrap());
 write(output.join("fixture.pub"),key.verifying_key().as_bytes());
 println!("Generated test-only signed package and public key.");
}
