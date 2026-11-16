//! Quiescent process-local group cutover. All fallible migrations precede
//! the first swap; every execution lock and the admission lock stay held.
use super::*;
impl Service{
 /// Authenticate the catalog/image before calling. Admission is serialized
 /// with spawn/stop and each execution mutex; waiting/queued work is rejected.
 pub fn upgrade_catalog_when_idle(&self,expected:&Arc<crate::local_actor::Catalog>,next:Arc<crate::local_actor::Catalog>)->Result<Vec<(u64,u64)>,Fault>{
  let _gate=self.owner.gate.admit(false)?;
  expected.require_additive(&next)?;
  let image=next.image();
  let mut owner=lock(&self.owner.state);
  if owner.closed||self.owner.scheduler.is_stopped(){return Err(Fault::Cancelled);}
  let children=owner.life.upgraded_children(&next)?;
  let local=lock(&self.owner.local).as_ref().map(|driver|driver.handle()).ok_or_else(||invalid("local Actor driver is missing"))?;
  let actors=owner.actors.values().cloned().collect::<Vec<_>>();
  let mut guards=actors.iter().map(|actor|lock(&actor.state)).collect::<Vec<_>>();
  let mut prepared=Vec::with_capacity(actors.len());let mut revisions=Vec::with_capacity(actors.len());let mut bytes=0usize;
  for(actor,state)in actors.iter().zip(&guards){
   if state.closed||state.stopping||!state.ready||state.wait.is_some()||state.effect.is_some(){return Err(invalid("group Actor is not quiescent"));}
   let plan=next.plans().values().find(|plan|plan.contract().actor_type_id==actor.actor_type).ok_or_else(||invalid("group Actor type missing from new catalog"))?;
   let replacement=state.core.prepare_replacement(Arc::clone(plan),Arc::clone(&image))?;
   bytes=bytes.checked_add(replacement.bytes).ok_or(Fault::MemoryExceeded)?;
   if bytes>8*1024*1024{return Err(Fault::MemoryExceeded);}
   revisions.push((actor.id,replacement.revision));prepared.push(replacement);
  }
  let shared_enabled=next.plans().values().any(|plan|plan.is_shared_cell());
  let retired=local.with_catalog_update(expected,next,||{
   let retired=guards.iter_mut().zip(prepared).map(|(state,replacement)|state.core.swap_replacement(replacement)).collect::<Vec<_>>();
   let children=owner.life.install_children(children,image);Ok((retired,children))
  })?;
  if shared_enabled{self.owner.resources.enable();}
  drop(guards);drop(owner);drop(retired);Ok(revisions)
 }
}
#[cfg(test)]
mod tests{
 use super::*;
 use std::time::{Duration,Instant};
 fn catalog(version:u32)->Arc<crate::local_actor::Catalog>{
  let bump=if version==1{0}else{100};
  let source=format!("actor Counter{{state{{@id(1) total:i64=0}} on @id(1) Add(value:i64)->i64{{state.total+=value+{bump};return state.total;}} async on @id(2) Hold()->i64{{await std::time::sleep_ms(60000);return state.total;}}}}");
  let prepared=ucellc_actor::local_actor::prepare(&ucellc_parser::parse(&source).unwrap()).unwrap();
  Arc::new(crate::local_actor::Catalog::compile(&prepared,Arc::new(CodeImage::new(version as u64,[version as u8;32],version,()))).unwrap())
 }
 #[test]
 fn signed_group_publication_rejects_busy_members_without_changing_any_actor(){
  let old=catalog(1);let image=old.image();let pin=Arc::downgrade(&image);
  let mut vm=Vm::new(1,32).unwrap();let service=Service::attach_local(&vm,Config{max_actors:8,..Default::default()},Arc::clone(&old),8,None).unwrap();
  let first=service.spawn(Arc::clone(&old.plans()["Counter"]),Arc::clone(&image),8).unwrap();
  let second=service.spawn(Arc::clone(&old.plans()["Counter"]),image,8).unwrap();
  let child=service.owner.supervise(first.id(),Arc::clone(&old.plans()["Counter"]),old.image(),8,RestartPolicy::Temporary,3,1000,Options::default()).unwrap();
  let call=first.try_call(2,vec![]).unwrap();let until=Instant::now()+Duration::from_secs(2);
  while lock(&first.state).wait.is_none(){assert!(Instant::now()<until);std::thread::sleep(Duration::from_millis(1));}
  let before=(first.snapshot(),second.snapshot());let next=catalog(2);
  assert!(service.upgrade_catalog_when_idle(&old,Arc::clone(&next)).is_err());
  assert_eq!((first.snapshot(),second.snapshot()),before);assert_eq!(lock(&second.state).core.code_image().version,1);
  call.cancel();assert!(matches!(call.receiver().recv_timeout(Duration::from_secs(1)).unwrap(),Err(Fault::Cancelled)));
  let applied=service.upgrade_catalog_when_idle(&old,next).unwrap();assert_eq!(applied.len(),3);
  assert_eq!(lock(&first.state).core.code_image().version,2);assert_eq!(lock(&second.state).core.code_image().version,2);
  drop(old);assert!(pin.upgrade().is_none());
  assert!(service.owner.terminate_child(first.id(),child,first.actor_type).unwrap());service.maintain();
  let restarted=service.owner.restart_child(first.id(),child,first.actor_type,Options::default()).unwrap();
  let restarted=lock(&service.owner.state).actors[&restarted].clone();assert_eq!(lock(&restarted.state).core.code_image().version,2);
  let call=restarted.try_call(1,vec![Value::I64(1)]).unwrap();assert_eq!(call.receiver().recv_timeout(Duration::from_secs(1)).unwrap().unwrap(),ucell_schema::Value::I64(101));
  service.shutdown();vm.shutdown();
 }
}
