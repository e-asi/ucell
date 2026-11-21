//! Signed .arb builder for compiler-generated native Actor projects.
//! No private signing keys are read from source/project directories.
//! Metadata is revalidated against the trusted compiler Schema before
//! signing and MUST be verified by ReleaseManager before native load.
use std::collections::{BTreeMap,HashMap,HashSet};
use std::fs;
use std::io;
use std::path::{Path,PathBuf};
use sha2::{Digest,Sha256};
use ed25519_dalek::SigningKey;
use ucell_arb::{Bundle,Entry};
use ucell_schema::{
 Schema,Value,AsyncActorSnapshotContract,AsyncActorDirectory,
 AsyncStatePatchPlan,AsyncStatePatchDirectory
};
use ucell_wire::MessageCatalog;
const MAX_BINARY:usize=128*1024*1024;
const MAX_META:usize=16*1024*1024;
#[derive(Debug)]
pub enum Error{
 Io(io::Error),Invalid(String),
 Schema(ucell_schema::Error),Arb(ucell_arb::Error),
}
impl From<io::Error> for Error{fn from(e:io::Error)->Self{Self::Io(e)}}
impl From<ucell_schema::Error> for Error{
 fn from(e:ucell_schema::Error)->Self{Self::Schema(e)}
}
impl From<ucell_arb::Error> for Error{
 fn from(e:ucell_arb::Error)->Self{Self::Arb(e)}
}
fn invalid(message:impl Into<String>)->Error{Error::Invalid(message.into())}
fn read_regular(path:&Path,limit:usize)->Result<Vec<u8>,Error>{
 let meta=fs::symlink_metadata(path)?;
 if !meta.is_file()||meta.file_type().is_symlink()||
    meta.len()>limit as u64{
  return Err(invalid(format!(
   "not a regular bounded build artifact: {}",path.display()
  )));
 }
 let bytes=fs::read(path)?;
 if bytes.len()>limit{return Err(invalid("artifact changed/grew while signing"));}
 Ok(bytes)
}
fn maybe_file(root:&Path,file:&str)->Result<Option<Vec<u8>>,Error>{
 let path=root.join(file);
 match fs::symlink_metadata(&path){
  Ok(_) => Ok(Some(read_regular(&path,MAX_META)?)),
  Err(e) if e.kind()==io::ErrorKind::NotFound=>Ok(None),
  Err(e)=>Err(Error::Io(e)),
 }
}
fn valid_module_path(name:&str)->bool{
 name.starts_with("native/")&&name.len()<=240&&
 name["native/".len()..].bytes().all(|ch|
  ch.is_ascii_alphanumeric()||b"._-".contains(&ch)
 )&&!name.ends_with('.')&&!name.ends_with(' ')&&
 name!="native/"
}
/// Authoritative compiler output regenerated from the SAME .cer
/// source and target profile being signed. Prevent old/mismatched
/// metadata from silently entering a newly signed native bundle.
#[derive(Default)]
pub struct ExpectedGeneratedMetadata{
 pub message_catalog:Option<Vec<u8>>,
 pub initial_state:Option<Vec<u8>>,
 pub async_contract:Option<Vec<u8>>,
 pub async_patch:Option<Vec<u8>>,
 pub async_patches:Option<Vec<u8>>,
 pub actor_directory:Option<Vec<u8>>,
 pub actor_directory_hash:Option<Vec<u8>>,
 pub native_frame_layout:Option<Vec<u8>>,
}
impl ExpectedGeneratedMetadata{
 pub fn verify_bundle(&self,bundle:&Bundle)->Result<(),Error>{
  // Compare IN-MEMORY collected bytes to compiler output, then sign
  // this SAME Bundle object. Never reread project files after
  // validation (otherwise a hostile rename could race the signer).
  for (entry_path,expected) in [
   ("metadata/message-catalog.bin",&self.message_catalog),
   ("metadata/initial-state.bin",&self.initial_state),
   ("metadata/actor-async-contract.bin",&self.async_contract),
   ("metadata/actor-async-patch.bin",&self.async_patch),
   ("metadata/actor-async-patches.bin",&self.async_patches),
   ("metadata/actor-type-directory.bin",&self.actor_directory),
   ("metadata/actor-type-directory.sha256",&self.actor_directory_hash),
   ("metadata/native-frame-layout.txt",&self.native_frame_layout),
  ]{
   let actual=bundle.entries.get(entry_path).map(|entry|&entry.bytes);
   if actual!=expected.as_ref(){
    return Err(invalid(format!(
     "metadata differs from current .cer compiler output: {entry_path}"
    )));
   }
  }
  Ok(())
 }
}
pub struct NativeActorArtifacts{
 /// Generated project directory containing optional compiler metadata.
 pub root:PathBuf,
 /// Final native dynamic library; not a source or uncompiled object.
 pub native_file:PathBuf,
 /// Canonical signed ARB entry path, e.g. native/bank.so.
 pub module_path:String,
 /// The exact compiled Actor schema, never parsed from text sidecars.
 pub schema:Schema,
 pub manifest:Vec<u8>,
 pub target:String,
}
impl NativeActorArtifacts{
 /// Validate COMPLETE paired signed metadata before packaging.
 /// No unknown file in the project root is silently included.
 pub fn collect(&self)->Result<Bundle,Error>{
  self.schema.validate_definition()?;
  if self.manifest.is_empty()||self.manifest.len()>1024*1024||
    self.target.is_empty()||!self.target.is_ascii()||
    !valid_module_path(&self.module_path){
   return Err(invalid("invalid signed native module path/manifest/target"));
  }
  let mut entries=BTreeMap::new();
  entries.insert(self.module_path.clone(),Entry{
   kind:1,bytes:read_regular(&self.native_file,MAX_BINARY)?
  });
  // Stackless native releases include exactly the typed directory
  // and private frame ABI manifest emitted by this compiler. Directory
  // hash is an integrity check; signing the Bundle authenticates it.
  let directory=maybe_file(&self.root,"actor-type-directory.bin")?;
  let directory_hash=maybe_file(&self.root,"actor-type-directory.sha256")?;
  let frame_layout=maybe_file(&self.root,"native-frame-layout.txt")?;
  if directory.is_some()||directory_hash.is_some()||frame_layout.is_some(){
   let (Some(directory),Some(directory_hash),Some(frame_layout))=
    (directory,directory_hash,frame_layout) else{
    return Err(invalid("stackless release needs directory, hash and frame layout together"));
   };
   if frame_layout.is_empty()||frame_layout.len()>MAX_META{
    return Err(invalid("invalid native frame layout manifest"));
   }
   let expected=Sha256::digest(&directory);
   let actual=expected.iter().map(|v|format!("{v:02x}"))
    .collect::<String>();
   if directory_hash!=actual.as_bytes(){
    return Err(invalid("native Actor type directory SHA-256 mismatch"));
   }
   entries.insert("metadata/actor-type-directory.bin".into(),
    Entry{kind:2,bytes:directory});
   entries.insert("metadata/actor-type-directory.sha256".into(),
    Entry{kind:2,bytes:directory_hash});
   entries.insert("metadata/native-frame-layout.txt".into(),
    Entry{kind:2,bytes:frame_layout});
  }
  let catalog=maybe_file(&self.root,"message-catalog.bin")?;
  if let Some(bytes)=&catalog{
   let decoded=MessageCatalog::decode(bytes)
    .map_err(|e|invalid(format!("invalid message catalog: {e:?}")))?;
   if decoded.actor_type_id!=self.schema.type_id||
      decoded.version!=self.schema.version{
    return Err(invalid("signed catalog Actor identity mismatch"));
   }
   entries.insert("metadata/message-catalog.bin".into(),
    Entry{kind:2,bytes:bytes.clone()});
  }
  let contract=maybe_file(&self.root,"actor-async-contract.bin")?;
  let mut async_handlers=HashSet::new();
  let mut multi_contract=false;
  if let Some(bytes)=&contract{
   if let Ok(directory)=AsyncActorDirectory::decode(bytes){
    directory.validate(&self.schema)?;
    for handler in &directory.handlers{
     async_handlers.insert(handler.message_id);
    }
    multi_contract=true;
   }else{
    let manifest=AsyncActorSnapshotContract::decode(bytes)?;
    manifest.validate(&self.schema)?;
    async_handlers.insert(manifest.message_id);
   }
   entries.insert("metadata/actor-async-contract.bin".into(),
    Entry{kind:2,bytes:bytes.clone()});
  }
  if let Some(catalog)=catalog{
   let decoded=MessageCatalog::decode(&catalog)
    .map_err(|e|invalid(format!("invalid message catalog: {e:?}")))?;
   if decoded.messages.iter().any(|h|async_handlers.contains(&h.id)){
    return Err(invalid("sync and async Handler IDs overlap"));
   }
  }
  let single=maybe_file(&self.root,"actor-async-patch.bin")?;
  let multiple=maybe_file(&self.root,"actor-async-patches.bin")?;
  if single.is_some()&&multiple.is_some(){
   return Err(invalid("single and multi patches cannot be signed together"));
  }
  if (single.is_some()||multiple.is_some())
   && contract.is_none(){return Err(invalid("patch lacks signed async contract"));}
  if let Some(bytes)=single{
   let patch=AsyncStatePatchPlan::decode(&bytes,&self.schema)?;
   if !async_handlers.contains(&patch.message_id){
    return Err(invalid("patch message ID absent from signed async manifest"));
   }
   entries.insert("metadata/actor-async-patch.bin".into(),
    Entry{kind:2,bytes});
  }
  if let Some(bytes)=multiple{
   if !multi_contract{
    return Err(invalid("multi-patch requires multi-handler async directory"));
   }
   let directory=AsyncStatePatchDirectory::decode(&bytes,&self.schema)?;
   for patch in &directory.patches{
    if !async_handlers.contains(&patch.message_id){
     return Err(invalid("unrecognized signed multi-handler patch"));
    }
   }
   entries.insert("metadata/actor-async-patches.bin".into(),
    Entry{kind:2,bytes});
  }
  if let Some(bytes)=maybe_file(&self.root,"initial-state.bin")?{
   let value=ucell_schema::decode(&bytes)?;
   if ucell_schema::encode(&value)?.as_slice()!=bytes{
    return Err(invalid("noncanonical initial Actor state"));
   }
   if !matches!(&value,Value::Record(_)){
    return Err(invalid("initial Actor state must be Record"));
   }
   self.schema.materialize(&value)?;
   entries.insert("metadata/initial-state.bin".into(),
    Entry{kind:2,bytes});
  }
  Ok(Bundle{
   manifest:self.manifest.clone(),target:self.target.clone(),
   abi_major:1,entries
  })
 }
 /// Preferred compiler entry: require that EVERY emitted metadata
 /// file EXACTLY matches fresh, trusted compiler output for the
 /// selected .cer source. No orphaned/stale signed patch sidecar may
 /// silently be promoted into a newer release.
 pub fn sign_with_expected(
  &self,expected:&ExpectedGeneratedMetadata,
  key:&SigningKey,key_id:&str,counter:u64
 )->Result<Vec<u8>,Error>{
  let bundle=self.collect()?;
  expected.verify_bundle(&bundle)?;
  Self::sign_bundle(&bundle,key,key_id,counter)
 }
 /// Bind the exact migration-bearing compiler input and its macro file
 /// name to the same signed Stackless release as the native Handler ABI.
 pub fn sign_stackless_with_source(
  &self,expected:&ExpectedGeneratedMetadata,source:(&str,&str),
  key:&SigningKey,key_id:&str,counter:u64
 )->Result<Vec<u8>,Error>{
  self.sign_with_source(expected,source,(ucell_arb::STACKLESS_SOURCE,ucell_arb::STACKLESS_SOURCE_NAME),key,key_id,counter)
 }
 /// Includes the GuestV1 state, Handler and code_change source contract.
 pub fn sign_guest_actor_with_source(
  &self,expected:&ExpectedGeneratedMetadata,source:(&str,&str),
  key:&SigningKey,key_id:&str,counter:u64
 )->Result<Vec<u8>,Error>{
  self.sign_with_source(expected,source,(ucell_arb::GUEST_ACTOR_SOURCE,ucell_arb::GUEST_ACTOR_SOURCE_NAME),key,key_id,counter)
 }
 fn sign_with_source(
  &self,expected:&ExpectedGeneratedMetadata,source:(&str,&str),paths:(&str,&str),
  key:&SigningKey,key_id:&str,counter:u64
 )->Result<Vec<u8>,Error>{
  let (text,file)=source;
  if text.is_empty()||text.len()>ucell_arb::MAX_STACKLESS_SOURCE||file.is_empty()||file.len()>1024{
   return Err(invalid("invalid native Actor source or file name size"));
  }
  let mut bundle=self.collect()?;
  expected.verify_bundle(&bundle)?;
  for (path,bytes) in [(paths.0,text.as_bytes()),(paths.1,file.as_bytes())]{
   bundle.entries.insert(path.into(),Entry{kind:2,bytes:bytes.to_vec()});
  }
  Self::sign_bundle(&bundle,key,key_id,counter)
 }
 /// The signing key is an explicit caller-owned capability, NEVER
 /// loaded from a generated code directory. SHA256 and Ed25519 cover
 /// the actual native binary and every admitted metadata entry.
 pub fn sign(
  &self,key:&SigningKey,key_id:&str,counter:u64
 )->Result<Vec<u8>,Error>{
  let bundle=self.collect()?;
  Self::sign_bundle(&bundle,key,key_id,counter)
 }
 fn sign_bundle(
  bundle:&Bundle,key:&SigningKey,key_id:&str,counter:u64
 )->Result<Vec<u8>,Error>{
  if counter==0{return Err(invalid("release counter must be positive"));}
  let bytes=ucell_arb::sign(bundle,key,key_id,counter)?;
  // Self-check the freshly signed release, including the canonical
  // entries the Host will see. Prevent packaging drift.
  let trusted=HashMap::from([(
   key_id.to_string(),key.verifying_key()
  )]);
  let verified=ucell_arb::verify(&bytes,&trusted,counter)?;
  if verified.bundle()!=bundle{
   return Err(invalid("signed bundle differs from validated source"));
  }
  Ok(bytes)
 }
}

#[cfg(test)]
mod tests{
 use super::*;
 use std::time::{SystemTime,UNIX_EPOCH};
 use ucell_schema::{
  Field,Kind,FieldPatch,PatchOp,PatchInput
 };
 fn make_project()->(PathBuf,NativeActorArtifacts){
  let stamp=SystemTime::now().duration_since(UNIX_EPOCH)
   .unwrap().as_nanos();
  let root=std::env::temp_dir().join(format!(
   "ucell-packager-{}-{stamp}",std::process::id()
  ));
  fs::create_dir(&root).unwrap();
  let binary=root.join("bank.so");
  fs::write(&binary,b"fake-native-test-binary").unwrap();
  let schema=Schema{type_id:27,version:3,fields:vec![Field{
   id:1,name:"gold".into(),kind:ucell_schema::Kind::U64,
   default:Some(Value::U64(0))
  }]};
  let manifest=AsyncActorDirectory{handlers:vec![
   AsyncActorSnapshotContract{
    actor_type_id:27,schema_version:3,message_id:4,
    qualified_handler:"Bank.Credit".into(),
    state_fields:vec![(1,Kind::U64)],
    argument_types:vec![Kind::Bool]
   }
  ]};
  fs::write(root.join("actor-async-contract.bin"),
   manifest.encode(&schema).unwrap()).unwrap();
  let patch=AsyncStatePatchPlan{
   actor_type_id:27,schema_version:3,message_id:4,
   result_kind:Kind::Bool,
   changes:vec![FieldPatch{
    id:1,op:PatchOp::Add,input:PatchInput::SelectBool{
     when_true:Value::U64(10),when_false:Value::U64(0)
    }
   }]
  };
  fs::write(root.join("actor-async-patches.bin"),
   AsyncStatePatchDirectory{patches:vec![patch]}
    .encode(&schema).unwrap()).unwrap();
  let artifacts=NativeActorArtifacts{
   root:root.clone(),native_file:binary,
   module_path:"native/bank.so".into(),
   schema,manifest:b"project=bank".to_vec(),
   target:"x86_64-unknown-linux-gnu".into(),
  };
  (root,artifacts)
 }
 #[test]
 fn stackless_manifest_and_type_directory_are_part_of_signed_release(){
  let (root,project)=make_project();
  let directory=b"typed-Actor-v3-directory".to_vec();
  let hash=Sha256::digest(&directory).iter()
   .map(|v|format!("{v:02x}")).collect::<String>();
  let layout=b"profile=recursive-actor-stackless-native-v1\nframe_magic=UCELLS01\n";
  fs::write(root.join("actor-type-directory.bin"),&directory).unwrap();
  fs::write(root.join("actor-type-directory.sha256"),&hash).unwrap();
  fs::write(root.join("native-frame-layout.txt"),layout).unwrap();
  let expected=ExpectedGeneratedMetadata{
   actor_directory:Some(directory.clone()),
   actor_directory_hash:Some(hash.as_bytes().to_vec()),
   native_frame_layout:Some(layout.to_vec()),
   async_contract:Some(fs::read(
    root.join("actor-async-contract.bin")
   ).unwrap()),
   async_patches:Some(fs::read(
    root.join("actor-async-patches.bin")
   ).unwrap()),
   ..Default::default()
  };
  let signer=SigningKey::from_bytes(&[83;32]);
  let bytes=project.sign_with_expected(&expected,&signer,"stackless",5)
   .unwrap();
  let trusted=HashMap::from([(
   "stackless".to_string(),signer.verifying_key()
  )]);
  let bundle=ucell_arb::verify(&bytes,&trusted,5).unwrap();
  assert_eq!(bundle.bundle().entries[
   "metadata/actor-type-directory.bin"].bytes,directory);
  assert_eq!(bundle.bundle().entries[
   "metadata/native-frame-layout.txt"].bytes,layout);
  fs::write(root.join("native-frame-layout.txt"),b"changed-frame").unwrap();
  assert!(project.sign_with_expected(&expected,&signer,"stackless",6).is_err());
  fs::write(root.join("native-frame-layout.txt"),layout).unwrap();
  fs::write(root.join("actor-type-directory.sha256"),b"f".repeat(64)).unwrap();
  assert!(project.collect().is_err());
  fs::remove_dir_all(root).unwrap();
 }
 #[test]
 fn signed_native_binary_and_v2_multi_patch_are_covered_by_one_root(){
  let (root,project)=make_project();
  let signing=SigningKey::from_bytes(&[77;32]);
  let bytes=project.sign(&signing,"local",7).unwrap();
  let trusted=HashMap::from([("local".into(),signing.verifying_key())]);
  let verified=ucell_arb::verify(&bytes,&trusted,7).unwrap();
  assert!(verified.bundle().entries.contains_key(
   "native/bank.so"
  ));
  let meta=verified.bundle().entries.get(
   "metadata/actor-async-patches.bin"
  ).unwrap();
  assert!(AsyncStatePatchDirectory::decode(
   &meta.bytes,&project.schema
  ).is_ok());
  let mut tampered=bytes;
  *tampered.last_mut().unwrap()^=1;
  assert!(ucell_arb::verify(&tampered,&trusted,7).is_err());
  fs::remove_dir_all(root).unwrap();
 }
 #[test]
 fn source_regeneration_detects_swapped_signed_patch_metadata(){
  let (root,project)=make_project();
  let expected=ExpectedGeneratedMetadata{
   async_contract:Some(fs::read(
    root.join("actor-async-contract.bin")
   ).unwrap()),
   async_patches:Some(fs::read(
    root.join("actor-async-patches.bin")
   ).unwrap()),
   ..Default::default()
  };
  let signing=SigningKey::from_bytes(&[19;32]);
  let original=project.sign_with_expected(
   &expected,&signing,"local",3
  ).unwrap();
  assert!(!original.is_empty());
  // An attacker can replace a canonical patch with another valid
  // patch for the SAME schema and handler ID. Schema-only checks
  // would accept it; source-output parity must reject it.
  let replacement=AsyncStatePatchPlan{
   actor_type_id:27,schema_version:3,message_id:4,
   result_kind:Kind::Bool,
   changes:vec![FieldPatch{
    id:1,op:PatchOp::Add,input:PatchInput::SelectBool{
     when_true:Value::U64(9999),when_false:Value::U64(0)
    }
   }]
  };
  fs::write(root.join("actor-async-patches.bin"),
   AsyncStatePatchDirectory{patches:vec![replacement]}
    .encode(&project.schema).unwrap()).unwrap();
  assert!(project.collect().is_ok(),
   "a schema-compatible swapped patch is still structurally valid");
  assert!(project.sign_with_expected(
   &expected,&signing,"local",4
  ).is_err(),"old/mismatched patch must never be signed as current source");
  fs::remove_dir_all(root).unwrap();
 }
 #[test]
 fn signing_rejects_missing_contract_and_conflicting_patch_formats(){
  let (root,project)=make_project();
  fs::remove_file(root.join("actor-async-contract.bin")).unwrap();
  assert!(project.collect().is_err());
  let contract=AsyncActorDirectory{handlers:vec![
   AsyncActorSnapshotContract{
    actor_type_id:27,schema_version:3,message_id:4,
    qualified_handler:"Bank.Credit".into(),
    state_fields:vec![(1,Kind::U64)],
    argument_types:vec![Kind::Bool]
   }
  ]};
  fs::write(root.join("actor-async-contract.bin"),
   contract.encode(&project.schema).unwrap()).unwrap();
  let patch=AsyncStatePatchPlan{
   actor_type_id:27,schema_version:3,message_id:4,
   result_kind:Kind::U64,
   changes:vec![FieldPatch{
    id:1,op:PatchOp::Set,input:PatchInput::AsyncResult
   }]
  };
  fs::write(root.join("actor-async-patch.bin"),
   patch.encode(&project.schema).unwrap()).unwrap();
  assert!(project.collect().is_err(),"both signed patch formats cannot coexist");
  fs::remove_dir_all(root).unwrap();
 }
}
