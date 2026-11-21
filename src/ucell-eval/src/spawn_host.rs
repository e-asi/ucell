//! Administrative factory execution. Verification/compilation happened
//! before node startup; packets select only an already installed entry.
use super::*;
use std::time::Instant;
use ucell_distributed::{RemoteActor,rpc::{self,Incoming,IncomingKind,RemoteExit}};
use ucellc_mir::sum_layout::Value;
pub struct SpawnOutcome{pub result:Result<RemoteActor,&'static str>,pub initialization:Option<Result<crate::Execution,Vec<Diagnostic>>>}
struct Instance{key:String,id:u64}
pub struct Host{catalog:Catalog,pools:BTreeMap<String,resident::Pool>,instances:HashMap<RemoteActor,Instance>}
fn reason(reason:ucell_nested_vm::scheduled_actor::ExitReason)->RemoteExit{
 use ucell_nested_vm::scheduled_actor::ExitReason as E;
 match reason{E::Normal=>RemoteExit::Normal,E::Stopped=>RemoteExit::Stopped,E::Failed(_)|E::NoProcess=>RemoteExit::Failed,E::Shutdown=>RemoteExit::Shutdown}
}
impl Host{
 pub fn prepare_entry_publication(&self,bytes:&[u8],trusted:&HashMap<String,VerifyingKey>,entry:&str,minimum_counter:u64)->Result<resident::PreparedPublication,Vec<Diagnostic>>{
  self.catalog.prepare_entry_publication(bytes,trusted,entry,minimum_counter)
 }
 /// Serialize with spawn/request/stop through &mut Host. Migrate every
 /// instance and nested local Actor before replacing any directory entry.
 pub fn publish_entry(&mut self,candidate:resident::PreparedPublication,node:&rpc::Handle)->Result<resident::Publication,Vec<Diagnostic>>{
  let next=candidate.verified_entry();let key=next.key.clone();
  let old=self.catalog.entries.get(&key).ok_or_else(||error("E_PUBLISH_ENTRY","installed pool entry disappeared"))?;
  if !candidate.matches_plan(&old.plan){return Err(error("E_PUBLISH_VERSION","prepared pool publication is stale"));}
  if self.instances.values().filter(|instance|instance.key==key).count()>next.limit{return Err(error("E_PUBLISH_CAPACITY","new entry capacity is below its live instance count"));}
  let addresses=self.instances.iter().filter(|(_,instance)|instance.key==key).map(|(address,instance)|(*address,instance.id)).collect::<Vec<_>>();
  let report=if let Some(pool)=self.pools.get_mut(&key){pool.publish_exports(candidate,node,&addresses)?}else{candidate.empty_report()};
  self.catalog.entries.insert(key,next);Ok(report)
 }
 pub fn new(catalog:Catalog)->Self{Self{catalog,pools:BTreeMap::new(),instances:HashMap::new()}}
 pub fn catalog(&self)->&Catalog{&self.catalog}
 pub fn owns(&self,address:RemoteActor)->bool{self.instances.contains_key(&address)}
 pub fn contract(&self,address:RemoteActor)->Option<&ucellc_actor::nested_contract::ActorTypeContract>{self.instances.get(&address).map(|instance|self.catalog.entries[&instance.key].contract())}
 pub fn allowed(&self,address:RemoteActor,handler:u32)->bool{self.instances.get(&address).is_some_and(|instance|self.catalog.entries[&instance.key].handlers.contains(&handler))}
 pub fn spawn(&mut self,incoming:&Incoming,node:&rpc::Handle)->SpawnOutcome{
  let denied=|message|SpawnOutcome{result:Err(message),initialization:None};
  let IncomingKind::Spawn{entry:key,release,initializer}=&incoming.operation else{return denied("spawn request rejected")};
  let Some(entry)=self.catalog.entries.get(key)else{return denied("spawn entry denied")};
  let contract=entry.contract();
  if entry.release!=*release||contract.actor_type_id!=incoming.binding.actor_type||contract.version!=incoming.binding.version||contract.directory_hash!=incoming.binding.directory||entry.initializer!=*initializer{return denied("spawn release/schema/initializer denied");}
  if Instant::now()>=incoming.deadline||!incoming.session_open(){return denied("spawn request expired");}
  if self.instances.len()>=self.catalog.capacity||self.instances.values().filter(|instance|instance.key==*key).count()>=entry.limit{return denied("spawn capacity reached");}
  let arguments=if let Some(handler)=initializer{
   match contract.decode_message(&incoming.payload[32..]){Ok((id,0,args))if id==*handler=>Some(args),_=>return denied("spawn initializer arguments rejected")}
  }else{None};
  if !self.pools.contains_key(key){
   let pool=match entry.plan.clone().start_pool(){Ok(pool)=>pool,Err(_)=>return denied("spawn VM creation failed")};self.pools.insert(key.clone(),pool);
  }
  let pool=self.pools.get_mut(key).unwrap();let id=match pool.spawn(){Ok(id)=>id,Err(_)=>return denied("spawn Actor creation failed")};
  if pool.attach(node.clone()).is_err(){pool.stop(id);return denied("spawn node context failed");}
  let initialization=initializer.map(|handler|pool.request_values(id,handler,arguments.unwrap(),incoming.deadline));
  let ready=initialization.as_ref().is_none_or(|result|matches!(result,Ok(execution) if execution.outcome.error.is_none()&&matches!(execution.outcome.reply.as_ref(),Some(Value::Ok(value))if **value==Value::Bool(true))));
  if !ready||Instant::now()>=incoming.deadline||!incoming.session_open(){pool.stop(id);return SpawnOutcome{result:Err("spawn initialization failed or expired"),initialization};}
  let [a,b,c]=incoming.reference.parts();let name=format!("spawn-{a:016x}{b:016x}-{c:016x}");
  let contract=entry.contract();let address=match node.publish(&name,contract.actor_type_id,contract.version,contract.directory_hash,entry.handlers.clone()){
   Ok(address)=>address,Err(_)=>{pool.stop(id);return SpawnOutcome{result:Err("spawn export capacity reached"),initialization};}
  };
  if pool.bind(node.clone(),address,id).is_err(){node.unpublish_with_reason(&name,RemoteExit::Shutdown);pool.stop(id);return SpawnOutcome{result:Err("spawn export context failed"),initialization};}
  let binding=rpc::Binding{peer:node.local().name.clone(),connection_id:0,address,actor_type:contract.actor_type_id,version:contract.version,directory:contract.directory_hash};
  if node.group_join_local(&format!("$spawn:{key}"),&binding).is_err(){
   node.unpublish_address(address,RemoteExit::Shutdown);pool.stop(id);return SpawnOutcome{result:Err("spawn registry capacity reached"),initialization};
  }
  self.instances.insert(address,Instance{key:key.clone(),id});SpawnOutcome{result:Ok(address),initialization}
 }
 pub fn request(&mut self,address:RemoteActor,handler:u32,args:Vec<Value>,deadline:Instant)->Result<crate::Execution,Vec<Diagnostic>>{
  let instance=self.instances.get(&address).ok_or_else(||error("E_REMOTE_ROUTE","spawned Actor is gone"))?;
  self.pools.get_mut(&instance.key).unwrap().request_values(instance.id,handler,args,deadline)
 }
 pub fn stop(&mut self,address:RemoteActor,node:&rpc::Handle)->bool{
  let Some(instance)=self.instances.remove(&address)else{return false};
  let exit=self.pools.get_mut(&instance.key).and_then(|pool|pool.retire(instance.id)).map(reason).unwrap_or(RemoteExit::Stopped);
  node.unpublish_address(address,exit);self.trim_empty();true
 }
 pub fn sweep(&mut self,node:&rpc::Handle){
  let mut closed=vec![];for(key,pool)in &self.pools{for id in pool.closed_instances(){closed.push((key.clone(),id));}}
  for(key,id)in closed{
   if let Some(address)=self.instances.iter().find(|(_,instance)|instance.key==key&&instance.id==id).map(|(address,_)|*address){
    self.stop(address,node);
   }else if let Some(pool)=self.pools.get_mut(&key){pool.stop(id);}
  }self.trim_empty();
 }
 fn trim_empty(&mut self){self.pools.retain(|key,_|self.instances.values().any(|instance|instance.key==*key));}
 pub fn shutdown(&mut self,node:&rpc::Handle){let addresses=self.instances.keys().copied().collect::<Vec<_>>();for address in addresses{self.stop(address,node);}self.pools.clear();}
}
