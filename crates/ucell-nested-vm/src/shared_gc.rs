//! The local control thread alone invokes collection. No protocol operation
//! can be between its custody transfers during this scan. The admission gate,
//! owner seal and all execution locks freeze the remaining Actor graph.
use super::*;
use std::collections::{BTreeMap,BTreeSet};
use crate::shared_resources::{contains,contains_ref,trace,trace_refs,Edges};
impl Owner{
 pub(crate) fn collect_shared(&self)->Result<Option<BTreeSet<ucell_mailbox::Reference>>,Fault>{
  if !self.resources.enabled(){return Ok(None);}
  // Publication owns its complete drain/prepare snapshot; resume collection
  // after that fence releases instead of retiring a member mid-publication.
  let Ok(_gate)=self.gate.admit(false)else{return Ok(None)};
  let state=lock(&self.state);if state.closed{return Ok(None);}
  let actors=state.actors.values().cloned().collect::<Vec<_>>();
  // Usually defer busy slices. After sustained contention, wait for each
  // bounded slice boundary so continuous CPU work cannot starve collection.
  let mut guards=Vec::new();
  let force=self.resources.force_safe_point();
  for actor in &actors{if force{guards.push(lock(&actor.state));}else{match actor.state.try_lock(){Ok(guard)=>guards.push(guard),Err(std::sync::TryLockError::WouldBlock)=>{self.resources.defer();return Ok(None);},Err(std::sync::TryLockError::Poisoned(error))=>guards.push(error.into_inner())}}}
  self.resources.scanned();
  let mut roots=Edges::default();let mut cells=BTreeMap::new();
  state.life.trace_shared(self.domain,&mut roots);
  for(actor,guard)in actors.iter().zip(&guards){
   if guard.closed{continue;}
   guard.core.trace_shared_frame(self.domain,&mut roots);
   let cell=guard.core.is_shared_cell();let mut edges=Edges::default();
   let contract=guard.core.contract();
   if contract.state.iter().any(|field|contains(&field.shape)||contains_ref(&field.shape)){
    let (_,snapshot)=guard.core.snapshot();
    for field in &contract.state{if contains(&field.shape)||contains_ref(&field.shape){
     let value=contract.read_state_field(&snapshot,field.id).map_err(|e|invalid(e.0))?;
     trace(&field.shape,&value,self.domain,&mut edges.cells);trace_refs(&field.shape,&value,&mut edges.refs);
    }}
   }
   if cell{
    cells.insert(actor.id,edges);
    if guard.core.pending()!=0{roots.cells.insert(actor.id);}
   }else{roots.extend(&edges);}
  }
  let mut replies:BTreeMap<ucell_mailbox::Reference,Edges>=BTreeMap::new();
  for(condition,edges)in self.resources.snapshot(){if let Some(reference)=condition{replies.entry(reference).or_default().extend(&edges);}else{roots.extend(&edges);}}
  let mut pending=roots.cells.iter().copied().collect::<Vec<_>>();let mut refs=roots.refs.iter().copied().collect::<Vec<_>>();
  while !pending.is_empty()||!refs.is_empty(){
   let edge=if let Some(id)=pending.pop(){cells.get(&id)}else{replies.get(&refs.pop().unwrap())};
   if let Some(edge)=edge{for id in &edge.cells{if roots.cells.insert(*id){pending.push(*id);}}for reference in &edge.refs{if roots.refs.insert(*reference){refs.push(*reference);}}}
  }
  let retired=cells.keys().filter(|id|!roots.cells.contains(id)).copied().collect::<Vec<_>>();
  // Mark closure under the same locks as the scan. Removing registry entries
  // later uses the existing exit/lifecycle machinery without changing order.
  for(actor,guard)in actors.iter().zip(&mut guards){if retired.binary_search(&actor.id).is_ok(){actor.close_locked(guard);}}
  self.resources.collected(retired.len(),cells.len()-retired.len());
  Ok(Some(roots.refs))
 }
}
#[cfg(test)]
mod tests{
 use super::*;
 fn catalog(version:u32)->Arc<crate::local_actor::Catalog>{
  let extra=if version==1{""}else{"on @id(2) Create()->Result<bool,String>{let c:Shared<u64>=shared_new(5)?;return Ok(true);}"};
  let source=format!("actor Root{{on @id(1) Ping()->u64{{return 1;}}{extra}}}");
  let ast=ucellc_actor::local_actor::prepare(&ucellc_parser::parse(&source).unwrap()).unwrap();
  Arc::new(crate::local_actor::Catalog::compile(&ast,Arc::new(CodeImage::new(version as u64,[version as u8;32],version,()))).unwrap())
 }
 #[test]
 fn first_shared_invocation_after_catalog_cutover_has_resource_custody(){
  let old=catalog(1);let next=catalog(2);let mut vm=Vm::new(1,32).unwrap();
  let service=Service::attach_local(&vm,Config{max_actors:8,..Default::default()},old.clone(),8,None).unwrap();
  let root=service.spawn(old.plans()["Root"].clone(),old.image(),8).unwrap();
  service.upgrade_catalog_when_idle(&old,next).unwrap();
  let call=root.try_call(2,vec![]).unwrap();let wire=call.receiver().recv_timeout(Duration::from_secs(2)).unwrap().unwrap();
  let state=lock(&root.state);let shape=state.core.contract().handlers.iter().find(|h|h.id==2).unwrap().output.as_ref().unwrap();
  let result=ucellc_actor::nested_contract::decode_typed(shape,&wire).unwrap();drop(state);drop(call);
  assert_eq!(result,Value::Ok(Box::new(Value::Bool(true))));
  let until=Instant::now()+Duration::from_secs(1);
  loop{let stats=service.shared_stats();if stats.created==1&&stats.collected==1{break;}assert!(Instant::now()<until,"{stats:?}");std::thread::sleep(Duration::from_millis(5));}
  service.shutdown();vm.shutdown();
 }
}
