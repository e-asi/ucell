//! Signed source publication, prepared before the short quiescent cutover.
use super::*;
use std::collections::{HashMap,BTreeSet};
use ed25519_dalek::VerifyingKey;
use ucell_distributed::{rpc::{self,Binding},RemoteActor};

/// Opaque: only verification against the running session can construct it.
pub struct PreparedPublication{pub(super) previous:Arc<CodeImage>,pub(super) next:Plan,pub(super) handlers:BTreeSet<u32>,pub(super) key_id:String,pub(super) entry:crate::spawn::Entry}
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
  if self.native.is_some(){return Err(error("profile","E_NATIVE_PROFILE","native resident Actor hot updates are not supported yet"));}
  if minimum_counter==0||trusted.is_empty()||trusted.len()>16{return Err(error("publish","E_PUBLISH_TRUST","positive counter floor and 1..16 trusted keys required"));}
  let schema=self.contract().version.checked_add(1).ok_or_else(||error("publish","E_PUBLISH_VERSION","Schema version exhausted"))?;
  let options=crate::spawn::Options{allow:BTreeSet::from([entry.into()]),minimum_counter,..Default::default()};
  let mut catalog=crate::spawn::Catalog::empty();
  catalog.add_signed_schema(bytes,trusted,&options,&self.config,schema)?;
  let selected=catalog.take(entry).ok_or_else(||error("publish","E_PUBLISH_ENTRY","selected signed entry is missing"))?;
  let handlers=selected.handlers.clone();let key_id=selected.key_id.clone();
  let entry=selected.clone();
  let mut next=selected.into_plan();
  // Preserve the running host's attachment mode. The descriptor can narrow
  // its I/O permission, but cannot authorize a capability the host lacks.
  next.config.attached_node=self.config.attached_node;
  next.config.runtime.node=self.config.runtime.node.clone();
  if next.name!=self.name||next.image.version<=self.image.version||next.image.release_id==self.image.release_id{
   return Err(error("publish","E_PUBLISH_VERSION","candidate must be a newer distinct release of the same Actor"));
  }
  self.catalog.require_additive(&next.catalog).map_err(|e|error("publish","E_PUBLISH_COMPATIBILITY",format!("{e:?}")))?;
  Ok(PreparedPublication{previous:Arc::clone(&self.image),next,handlers,key_id,entry})
 }
}
impl Session{
 pub fn prepare_signed_publication(&self,bytes:&[u8],trusted:&HashMap<String,VerifyingKey>,entry:&str,minimum_counter:u64)->Result<PreparedPublication>{
  self.plan.prepare_signed_publication(bytes,trusted,entry,minimum_counter)
 }
 fn publication_ready(&self,candidate:&PreparedPublication)->Result<()>{
  if self.stopped||(!self.pool_mode&&self.root.is_closed())||!self.idle()||!Arc::ptr_eq(&candidate.previous,&self.plan.image){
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
