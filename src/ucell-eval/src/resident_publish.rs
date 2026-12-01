//! Signed source publication, prepared before the short quiescent cutover.
use super::*;
use std::collections::{HashMap,BTreeSet};
use ed25519_dalek::VerifyingKey;
use ucell_distributed::{rpc::{self,Binding},RemoteActor};

/// Opaque: only verification against the running session can construct it.
pub struct PreparedPublication{pub(super) previous:Arc<CodeImage>,pub(super) next:Plan,pub(super) handlers:BTreeSet<u32>,pub(super) key_id:String,pub(super) entry:crate::spawn::Entry, carries_mailbox:bool}
impl PreparedPublication{
 pub fn release_id(&self)->[u8;32]{self.next.image.release_id}
 pub(crate) fn matches_export_handlers(&self,handlers:&BTreeSet<u32>)->bool{self.handlers==*handlers}
 pub(crate) fn verified_entry(&self)->crate::spawn::Entry{self.entry.clone()}
 pub(crate) fn matches_plan(&self,plan:&Plan)->bool{Arc::ptr_eq(&self.previous,&plan.image)}
 pub(crate) fn empty_report(&self)->Publication{Publication{release_id:self.next.image.release_id,release_counter:self.next.image.version,schema_version:self.next.contract().version,revision:0,key_id:self.key_id.clone(),binding:None,bindings:vec![],actors:0}}
}
#[derive(Clone,Debug)]
pub struct Publication{pub release_id:[u8;32],pub release_counter:u64,pub schema_version:u32,pub revision:u64,pub key_id:String,pub binding:Option<Binding>,pub bindings:Vec<Binding>,pub actors:usize}
impl Plan{
 /// Compile signed source without changing the live Actor or directory.
 /// Trust keys and entry selection come from the administrator, not packets.
 pub fn prepare_signed_publication(&self,bytes:&[u8],trusted:&HashMap<String,VerifyingKey>,entry:&str,minimum_counter:u64)->Result<PreparedPublication>{
  if minimum_counter==0||trusted.is_empty()||trusted.len()>16{return Err(error("publish","E_PUBLISH_TRUST","positive counter floor and 1..16 trusted keys required"));}
  let schema=self.contract().version.checked_add(1).ok_or_else(||error("publish","E_PUBLISH_VERSION","Schema version exhausted"))?;
  let options=crate::spawn::Options{allow:BTreeSet::from([entry.into()]),minimum_counter,..Default::default()};
  let mut catalog=crate::spawn::Catalog::empty();
  let mut verification=self.config.clone();verification.runtime.native=None;
  catalog.add_signed_schema(bytes,trusted,&options,&verification,schema)?;
  let selected=catalog.take(entry).ok_or_else(||error("publish","E_PUBLISH_ENTRY","selected signed entry is missing"))?;
  let handlers=selected.handlers.clone();let key_id=selected.key_id.clone();
  let entry=selected.clone();
  let mut next=selected.into_plan();
  // Preserve the running host's attachment mode. The descriptor can narrow
  // its I/O permission, but cannot authorize a capability the host lacks.
  next.config.attached_node=self.config.attached_node;
  next.config.runtime.node=self.config.runtime.node.clone();
  // Recheck against the actual host profile, rather than the attached-node
  // profile used to verify resource bundles for remote spawning.
  let mut host=next.config.clone();host.runtime.native=None;
  next=Plan::compile_image_aligned(&entry.source,&entry.source_file,&next.display_name,host,Arc::clone(&next.image),Some(&self.catalog))?;
  next.config.runtime.native=self.config.runtime.native.clone();
  if next.name!=self.name||next.image.version<=self.image.version||next.image.release_id==self.image.release_id{
   return Err(error("publish","E_PUBLISH_VERSION","candidate must be a newer distinct release of the same Actor"));
  }
  let carries_mailbox=self.catalog.check_publication(&next.catalog).map_err(|e|error("publish","E_PUBLISH_COMPATIBILITY",format!("{e:?}")))?;
  if let Some(config)=&self.config.runtime.native{
   let mut native=config.clone();native.directory=native.directory.join(format!("release-{}-{}",next.image.version,crate::spawn::release_hex(&next.image.release_id)));
   let programs=next.catalog.plans().values().flat_map(|plan|plan.native_programs()).collect();
   let registry=Arc::new(ucell_nested_vm::native_segments::Registry::prepare(programs,&native,self.config.runtime.check_only).map_err(|message|error("native","E_NATIVE_COMPILE",message))?);
   if !self.config.runtime.check_only{next.catalog=Arc::new(next.catalog.with_native(&registry).map_err(|message|error("native","E_NATIVE_COMPILE",message))?);next.root=Arc::clone(&next.catalog.plans()[&next.name]);}
   next.native=Some(registry);
  }
  Ok(PreparedPublication{previous:Arc::clone(&self.image),next,handlers,key_id,entry,carries_mailbox})
 }
}
impl Session{
 pub fn prepare_signed_publication(&self,bytes:&[u8],trusted:&HashMap<String,VerifyingKey>,entry:&str,minimum_counter:u64)->Result<PreparedPublication>{
  self.plan.prepare_signed_publication(bytes,trusted,entry,minimum_counter)
 }
 fn publication_ready(&self,candidate:&PreparedPublication)->Result<()>{
  if self.stopped||(!self.pool_mode&&self.root.is_closed())||(!candidate.carries_mailbox&&!self.idle())||!Arc::ptr_eq(&candidate.previous,&self.plan.image){
   return Err(error("publish","E_PUBLISH_NOT_IDLE","publication requires its original running session at a quiescent request boundary"));
  }Ok(())
 }
 fn install_publication(&mut self,candidate:PreparedPublication)->Result<Publication>{
  let revisions=self.service.upgrade_catalog_when_idle(&self.plan.catalog,Arc::clone(&candidate.next.catalog))
   .map_err(|e|error("publish","E_PUBLISH_APPLY",format!("{e:?}")))?;
  let revision=revisions.iter().find(|(id,_)|*id==self.root.id()).or_else(||revisions.first()).map_or(0,|(_,revision)|*revision);
  let report=Publication{release_id:candidate.next.image.release_id,release_counter:candidate.next.image.version,schema_version:candidate.next.contract().version,
   revision,key_id:candidate.key_id,binding:None,bindings:vec![],actors:revisions.len()};
  self.plan=candidate.next;Ok(report)
 }
 /// Local resident publication. Attached exports must use publish_export.
 pub fn publish_signed(&mut self,candidate:PreparedPublication)->Result<Publication>{
  self.publication_ready(&candidate)?;
  if self.plan.config.attached_node||self.plan.config.runtime.node.is_some(){return Err(error("publish","E_PUBLISH_EXPORT","node-attached sessions require a coordinated export publication"));}
  self.install_publication(candidate)
 }
 /// Commit state/code and remote schema under the endpoint's export lock.
 /// The caller serializes its dispatch loop through &mut Session and must
 /// reject queued Incoming values whose export_current() is now false.
 pub fn publish_export(&mut self,candidate:PreparedPublication,node:&rpc::Handle,address:RemoteActor)->Result<Publication>{
  self.publication_ready(&candidate)?;
  if !self.plan.config.attached_node||!self.node_attached{return Err(error("publish","E_PUBLISH_EXPORT","publication requires the attached exported session"));}
  let expected=node.exported_bindings().into_iter().find(|binding|binding.address==address&&binding.actor_type==self.contract().actor_type_id&&binding.version==self.contract().version&&binding.directory==self.contract().directory_hash)
   .ok_or_else(||error("publish","E_PUBLISH_EXPORT","export does not match the running Actor contract"))?;
  let version=candidate.next.contract().version;let directory=candidate.next.contract().directory_hash;let handlers=candidate.handlers.clone();
  match node.update_export_with(&expected,self.root.id(),version,directory,handlers,||self.install_publication(candidate)){
   Ok((binding,mut report))=>{report.binding=Some(binding.clone());report.bindings=vec![binding];Ok(report)},
   Err(rpc::ExportUpdateError::Apply(errors))=>Err(errors),
   Err(rpc::ExportUpdateError::Directory(e))=>Err(error("publish","E_PUBLISH_EXPORT",format!("directory cutover rejected: {e:?}"))),
  }
 }
}
impl Pool{
 pub fn prepare_signed_publication(&self,bytes:&[u8],trusted:&HashMap<String,VerifyingKey>,entry:&str,minimum_counter:u64)->Result<PreparedPublication>{self.session.plan.prepare_signed_publication(bytes,trusted,entry,minimum_counter)}
 pub fn publish_signed(&mut self,candidate:PreparedPublication)->Result<Publication>{self.session.publish_signed(candidate)}
 /// All exported roots/aliases in this pool must be supplied. Directory
 /// validation and migration finish before any live binding is replaced.
 pub fn publish_exports(&mut self,candidate:PreparedPublication,node:&rpc::Handle,addresses:&[(RemoteActor,u64)])->Result<Publication>{
  self.session.publication_ready(&candidate)?;
  let bindings=node.exported_bindings();let mut updates=vec![];
  for(address,id)in addresses{
   let root=self.roots.get(id).ok_or_else(||error("publish","E_PUBLISH_EXPORT","pool export refers to an unknown instance"))?;
   let expected=bindings.iter().find(|binding|binding.address==*address&&binding.actor_type==self.contract().actor_type_id&&binding.version==self.contract().version&&binding.directory==self.contract().directory_hash)
    .ok_or_else(||error("publish","E_PUBLISH_EXPORT","pool export does not match the running contract"))?;
   updates.push(rpc::ExportUpdate{expected:expected.clone(),owner:root.id(),version:candidate.next.contract().version,directory:candidate.next.contract().directory_hash,handlers:candidate.handlers.clone()});
  }
  let mut owners=self.roots.values().map(|root|root.id()).collect::<BTreeSet<_>>();if let Some(first)=&self.first{owners.insert(first.id());}
  if owners.is_empty(){return self.session.install_publication(candidate);}
  match node.update_exports_for_owners_with(&owners,updates,||self.session.install_publication(candidate)){
   Ok((bindings,mut report))=>{report.bindings=bindings;Ok(report)},
   Err(rpc::ExportUpdateError::Apply(errors))=>Err(errors),
   Err(rpc::ExportUpdateError::Directory(e))=>Err(error("publish","E_PUBLISH_EXPORT",format!("pool directory cutover rejected: {e:?}"))),
  }
 }
}
#[cfg(all(test,target_os="windows",target_arch="x86_64"))]
mod native_tests{
 use super::*;
 #[test]
 fn signed_native_code_change_is_atomic_and_preserves_old_ref_replies(){
  use std::collections::BTreeMap;
  let directory=std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
   .join(format!("../../target/native-code-change/{}",std::process::id()));
  let mut config=Config::default();
  config.runtime.native=Some(ucell_nested_vm::native_segments::Config::new(directory.clone()));
  let common=r#"
    Queue(): i64 ->
     r = request(self(Counter), Counter::Total()),
     state.pending = Some(r),
     0.
    Take(): i64 -> case clone(state.pending) of
     Some(reference) -> receive reference, Counter::Total of
      n -> n; Err(reason) -> -1 after 1000 -> -2 end;
     None -> -3 end.
  "#;
  let old=[r#"
   actor Counter {
    state { total: i64 = 0, pending: Option<Ref> = None() }
    Add(n: i64): i64 -> state.total += n, state.total.
    Total(): i64 -> state.total.
  "#,common,"}"].concat();
  let next=[r#"
   actor Counter version 2 {
    state { balance: Option<i64> = None(), pending: Option<Ref> = None() }
    Add(n: i64): i64 ->
     value = case state.balance of Some(value) -> value; None -> 0 end,
     updated = value + n + 100,
     state.balance = Some(updated),
     updated.
    Total(): i64 -> case state.balance of Some(value) -> value; None -> 0 end.
    code_change(1, old) ->
      if old.total < 0 -> Err("negative total"); _ ->
          Ok(State { balance: Some(old.total), pending: clone(old.pending) }) end.
  "#,common,"}"].concat();
  let key=ed25519_dalek::SigningKey::from_bytes(&[93;32]);
  let trusted=HashMap::from([("publisher".into(),key.verifying_key())]);
  let bundle=ucell_arb::Bundle{manifest:vec![],target:crate::spawn::TARGET.into(),abi_major:1,entries:BTreeMap::from([
   (crate::spawn::DESCRIPTOR.into(),ucell_arb::Entry{kind:2,bytes:b"UCELL-SOURCE-SPAWN-1\ncounter|src/counter.cer|Counter|2|Add,Total,Queue,Take|no-io|-\n".to_vec()}),
   ("src/counter.cer".into(),ucell_arb::Entry{kind:2,bytes:next.into_bytes()})])};
  let bytes=ucell_arb::sign(&bundle,&key,"publisher",2).unwrap();
  let mut pool=Plan::compile(&old,"Counter",config).unwrap().start_pool().unwrap();
  let first=pool.spawn().unwrap();let second=pool.spawn().unwrap();
  let call=|pool:&mut Pool,id,handler,args|
   pool.request_values(id,handler,args,Instant::now()+Duration::from_secs(3)).unwrap().outcome.reply;
  assert_eq!(call(&mut pool,first,1,vec![Value::I64(20)]),Some(Value::I64(20)));
  assert_eq!(call(&mut pool,second,1,vec![Value::I64(-1)]),Some(Value::I64(-1)));
  assert_eq!(call(&mut pool,first,3,vec![]),Some(Value::I64(0)));
  let before=(pool.roots[&first].snapshot(),pool.roots[&second].snapshot());
  let candidate=pool.prepare_signed_publication(&bytes,&trusted,"counter",1).unwrap();
  let error=pool.publish_signed(candidate).unwrap_err();
  assert!(error.iter().any(|diagnostic|diagnostic.message.contains("negative total")),"{error:?}");
  assert_eq!((pool.roots[&first].snapshot(),pool.roots[&second].snapshot()),before);
  assert_eq!(pool.contract().version,1);
  assert_eq!(call(&mut pool,second,1,vec![Value::I64(2)]),Some(Value::I64(1)));
  let candidate=pool.prepare_signed_publication(&bytes,&trusted,"counter",1).unwrap();
  let report=pool.publish_signed(candidate).unwrap();
  assert_eq!((report.schema_version,report.actors),(2,2));
  assert_eq!(call(&mut pool,first,1,vec![Value::I64(1)]),Some(Value::I64(121)));
  assert_eq!(call(&mut pool,first,4,vec![]),Some(Value::I64(20)));
  assert_eq!(call(&mut pool,second,2,vec![]),Some(Value::I64(1)));
  let usage=std::fs::read_to_string(directory.join(format!("release-2-{}/usage.json",crate::spawn::release_hex(&report.release_id)))).unwrap();
  assert!(usage.contains("\"fallback\":false")&&!usage.contains("\"executions\":0"));
 }
 #[test]
 fn frozen_native_resident_signed_update_migrates_state_and_keeps_native_execution(){
  use std::collections::BTreeMap;
  let directory=std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("../../target/frozen-native-resident-update/{}",std::process::id()));
  let mut config=Config::default();config.runtime.native=Some(ucell_nested_vm::native_segments::Config::new(directory.clone()));
  let mut session=Plan::compile(include_str!("../../../examples/signed-hot-update/v1.cer"),"Counter",config).unwrap().start().unwrap();let old=Arc::downgrade(&session.plan.image);
  assert_eq!(session.request("Add(5)").unwrap().outcome.reply,Some(Value::I64(5)));
  let key=ed25519_dalek::SigningKey::from_bytes(&[92;32]);let trusted=HashMap::from([("publisher".into(),key.verifying_key())]);
  let bundle=ucell_arb::Bundle{manifest:vec![],target:crate::spawn::TARGET.into(),abi_major:1,entries:BTreeMap::from([
   (crate::spawn::DESCRIPTOR.into(),ucell_arb::Entry{kind:2,bytes:include_bytes!("../../../examples/signed-hot-update/package/metadata/spawn-entries.txt").to_vec()}),
   ("src/counter.cer".into(),ucell_arb::Entry{kind:2,bytes:include_bytes!("../../../examples/signed-hot-update/package/src/counter.cer").to_vec()})])};
  let bytes=ucell_arb::sign(&bundle,&key,"publisher",2).unwrap();let candidate=session.prepare_signed_publication(&bytes,&trusted,"counter",1).unwrap();let report=session.publish_signed(candidate).unwrap();assert_eq!(report.release_counter,2);
  assert_eq!(session.request("Add(1)").unwrap().outcome.reply,Some(Value::I64(106)));assert_eq!(session.request("Label()").unwrap().outcome.reply,Some(Value::Text("kept".into())));
  assert!(old.upgrade().is_none());assert!(session.prepare_signed_publication(&bytes,&trusted,"counter",1).is_err());
  let usage=std::fs::read_to_string(session.plan.config.runtime.native.as_ref().unwrap().directory.join(format!("release-2-{}/usage.json",crate::spawn::release_hex(&report.release_id)))).unwrap();assert!(usage.contains("\"fallback\":false"));assert!(!usage.contains("\"executions\":0"));session.shutdown();
 }
}
