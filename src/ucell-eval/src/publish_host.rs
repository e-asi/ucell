use super::*;
struct Installed{groups:Option<Vec<(String,PublicationGroup)>>,policies:BTreeMap<String,crate::spawn::Entry>,agent:Option<ReleaseAgent>,origin:Option<NodeIdentity>,history:Vec<(NodeIdentity,Reply)>,pending_policy:Option<BTreeMap<String,crate::spawn::Entry>>}
fn prepare(config:&config::Node,groups:&[(String,PublicationGroup)],policies:&BTreeMap<String,crate::spawn::Entry>)->Result<(Vec<resident::PreparedPublication>,BTreeMap<String,crate::spawn::Entry>)>{
 let keys=crate::spawn::trusted_keys(&config.common.trusted).map_err(diagnostics)?;let bytes=crate::spawn::bounded_file(&config.candidate,2*1024*1024).map_err(diagnostics)?;
 let mut candidates=vec![];let mut updated=BTreeMap::new();
 for(name,group)in groups{
  let candidate=group.prepare_signed_publication(&bytes,&keys,name,config.common.minimum).map_err(diagnostics)?;let entry=candidate.verified_entry();let old=&policies[name];
  let count=config.entries.iter().find(|entry|entry.key==*name).unwrap().instances;
  if entry.handlers!=old.handlers||entry.initializer!=old.initializer||entry.limit>old.limit||entry.limit<count{return Err("candidate changes exposure/initializer or violates instance capacity".into());}
  updated.insert(name.clone(),entry);candidates.push(candidate);
 }Ok((candidates,updated))
}
impl Installed{
 fn control(&mut self,config:&config::Node,node:&rpc::Handle,incoming:&Incoming)->Result<Reply>{
  let IncomingKind::Release{scope,command}=&incoming.operation else{return Err("not a release control".into())};
  let origin=incoming.origin_identity().ok_or("closed coordinator session")?;
  if !incoming.release_authorized()||origin.name!=config.coordinator||scope!=&config.scope||Instant::now()>=incoming.deadline{return Err("unauthorized, expired or unknown release scope".into());}
  if let Some((identity,reply))=self.history.iter().find(|(_,reply)|reply.transaction==command.transaction){
   if *identity!=origin||reply.release!=command.release{return Err("terminal release identity mismatch".into());}
   if command.action==Action::Abort&&reply.phase==Phase::Released||matches!(command.action,Action::Commit|Action::Release)&&reply.phase!=Phase::Released{return Err("terminal release decision conflicts".into());}return Ok(reply.clone());
  }
  if self.agent.is_none(){
   if self.history.len()>=64{return Err("release history capacity reached; explicit host lifecycle required".into());}
   if !matches!(command.action,Action::Drain|Action::Prepare|Action::Abort){return Err("release transaction was not begun".into());}
   let groups=self.groups.as_ref().ok_or("groups unavailable")?;
   // Abort-before-Drain is a tombstone, without reading or executing a new candidate.
   if command.action==Action::Abort{let reply=Reply{transaction:command.transaction,release:command.release,phase:Phase::Aborted,actors:0,detail:String::new()};self.history.push((origin,reply.clone()));return Ok(reply);}
   let(candidates,policies)=prepare(config,groups,&self.policies)?;
   if candidates.iter().any(|candidate|candidate.release_id()!=command.release){return Err("requested release differs from the preinstalled candidate".into());}
   if Instant::now()>=incoming.deadline||incoming.origin_identity().as_ref()!=Some(&origin)||!incoming.release_authorized(){return Err("release request expired or lost authorization during verification".into());}
   let members=self.groups.take().unwrap().into_iter().zip(candidates).map(|((name,group),candidate)|CohortMember{name,group,candidate}).collect();
   match ReleaseAgent::new(config.scope.clone(),node.clone(),origin.clone(),members){
    Ok(agent)=>{self.pending_policy=Some(policies);self.origin=Some(origin);self.agent=Some(agent);},
    Err((errors,members))=>{self.groups=Some(members.into_iter().map(|member|(member.name,member.group)).collect());return Err(diagnostics(errors));},
   }
  }
  self.agent.as_mut().unwrap().handle(incoming).map_err(str::to_string)
 }
 fn finish(&mut self)->Option<(NodeIdentity,Reply)>{
  let agent=self.agent.as_ref()?;if !matches!(agent.phase(),Phase::Released|Phase::Aborted|Phase::Failed){return None;}
  let reply=agent.status()?;let agent=self.agent.take().unwrap();
  match agent.into_groups(){Ok(groups)=>{self.groups=Some(groups);if reply.phase==Phase::Released{self.policies=self.pending_policy.take().unwrap();}else{self.pending_policy=None;}Some((self.origin.take().unwrap(),reply))},Err(agent)=>{self.agent=Some(agent);None}}
 }
 fn admit(&self,node:&rpc::Handle,incoming:&Incoming)->Result<RemoteContinuation>{
  if let Some(agent)=&self.agent{return agent.admit_continuation(incoming).map_err(diagnostics);}
  for(_,group)in self.groups.as_ref().ok_or("groups are fenced")?{if let Ok(call)=group.admit_request(incoming,node){return Ok(call);}}
  Err("request rejected: unknown export, stale schema or unavailable Actor".into())
 }
}
fn send_release(mut incoming:Incoming,reply:Reply)->Result<()>{
 let until=Instant::now()+Duration::from_secs(1);
 loop{match incoming.release_reply(reply.clone()){
  Ok(receipt)=>return receipt.wait(until.saturating_duration_since(Instant::now())).map_err(|error|error.to_string()),
  Err((rpc::Error::Full,retained))if Instant::now()<until=>{incoming=retained;std::thread::sleep(Duration::from_millis(1));},
  Err((error,_))=>return Err(error.to_string()),
 }}
}
fn reject(mut incoming:Incoming,reason:&str){
 let mut length=reason.len().min(256);while !reason.is_char_boundary(length){length-=1;}let reason=&reason[..length];let until=Instant::now()+Duration::from_millis(250);
 loop{match incoming.reject(reason){Ok(receipt)=>{let _=receipt.wait(until.saturating_duration_since(Instant::now()));return;},Err((rpc::Error::Full,retained))if Instant::now()<until=>{incoming=retained;std::thread::sleep(Duration::from_millis(1));},Err(_)=>return}}
}
pub(super) fn run(config:config::Node,check:bool)->Result<()>{
 let mut counter_store=std::env::var_os("UCELL_PUBLISH_STATE_DIR").map(|d|crate::release_journal::CounterStore::load_or_init(Path::new(&d),config.common.minimum)).transpose()?;
 let effective_minimum=counter_store.as_ref().map_or(config.common.minimum,|s|s.floor());
 let installed_minimum=config.common.minimum.max(effective_minimum.saturating_sub(1));
 let mut config=config;
 config.common.minimum=effective_minimum;
 let options=crate::spawn::Options{bundles:vec![config.common.bundle.clone()],trusted:config.common.trusted.clone(),allow:config.entries.iter().map(|entry|entry.key.clone()).collect(),minimum_counter:installed_minimum,capacity:64};
 let runtime=resident::Config{attached_node:true,..Default::default()};
 let mut catalog=crate::spawn::Catalog::load(&options,runtime).map_err(diagnostics)?;
 let mut policies=BTreeMap::new();let mut plans=vec![];
 let keys=crate::spawn::trusted_keys(&config.common.trusted).map_err(diagnostics)?;let candidate=crate::spawn::bounded_file(&config.candidate,2*1024*1024).map_err(diagnostics)?;
 for selected in &config.entries{
  let entry=catalog.take(&selected.key).ok_or("entry missing from installed catalog")?;
  if entry.initializer.is_some()||entry.limit<selected.instances{return Err("entry requires an initializer or has insufficient instance capacity".into());}
  let plan=entry.clone().into_plan();let prepared=plan.prepare_signed_publication(&candidate,&keys,&selected.key,config.common.minimum).map_err(diagnostics)?;
  let next=prepared.verified_entry();
  if next.handlers!=entry.handlers||next.initializer!=entry.initializer||next.limit>entry.limit||next.limit<selected.instances{return Err("candidate changes entry permissions or exceeds instance capacity".into());}
  policies.insert(selected.key.clone(),entry);plans.push((selected,plan));
 }
 if check{return emit("checked",&[("mode","publish-serve".into()),("entries",plans.len().to_string()),("scope",config.scope)]);}
 let mut manager=manager(&config.common,Some(config.coordinator_discovery))?;
 emit("listening",&[("node",config.common.node.clone()),("address",manager.local_addr().to_string()),("scope",config.scope.clone())])?;
 let connected=loop{let report=manager.accept_current_before(&config.coordinator,Instant::now()+config.common.setup);match report.outcome{Ok(peer)=>break peer,Err(ucell_distributed::manager::Error::PeerNotFound)=>{},Err(ucell_distributed::manager::Error::Io(error))if error.kind()==std::io::ErrorKind::TimedOut=>{},Err(error)=>{emit("connection_rejected",&[("message",error.to_string())])?;}}};
 let lease=manager.handoff(&config.coordinator,connected.connection_id).map_err(|error|error.to_string())?;
 let mut endpoint=rpc::Endpoint::start(manager.identity().clone(),vec![lease]).map_err(|error|error.to_string())?;let node=endpoint.handle();node.allow_release_coordinator(config.coordinator.clone(),true).map_err(|error|error.to_string())?;
 let mut groups=vec![];
 for(selected,plan)in plans{
  let mut pool=plan.start_pool().map_err(diagnostics)?;let policy=&policies[&selected.key];
  for index in 0..selected.instances{let id=pool.spawn().map_err(diagnostics)?;let name=if selected.instances==1{selected.export.clone()}else{format!("{}.{}",selected.export,index+1)};
   let contract=pool.contract();let address=node.publish(&name,contract.actor_type_id,contract.version,contract.directory_hash,policy.handlers.clone()).map_err(|error|error.to_string())?;
   pool.bind(node.clone(),address,id).map_err(diagnostics)?;
  }groups.push((selected.key.clone(),PublicationGroup::Pool(pool)));
 }
 let mut installed=Installed{groups:Some(groups),policies,agent:None,origin:None,history:vec![],pending_policy:None};let mut calls=Vec::<(Incoming,RemoteContinuation,Option<Vec<u8>>)>::new();let mut releases=0u64;
 emit("ready",&[("node",config.common.node.clone()),("entries",config.entries.len().to_string()),("scope",config.scope.clone())])?;
 let mut registration_retry=Instant::now();
 loop{
  if let Some(agent)=&mut installed.agent{agent.poll();}
  if let Some(incoming)=endpoint.receive_timeout(Duration::from_millis(2)).map_err(|error|error.to_string())?{
   match incoming.operation{
    IncomingKind::Release{..}=>{match installed.control(&config,&node,&incoming){Ok(reply)=>{
      // COMMIT still holds the admission fence. Make its verified counter durable
      // before acknowledging it, so RELEASE cannot expose an unrecorded revision.
      if reply.phase == Phase::Committed {
       if let Some(store) = &mut counter_store {
        let counter = installed.pending_policy.as_ref().and_then(|p| p.values().next())
         .ok_or("committed transaction missing verified policy")?.counter;
        if counter >= store.floor() {
         config.common.minimum = store.advance_after_commit(counter)?;
        }
       }
      }
      if let Err(error)=send_release(incoming,reply){emit("control_reply_failed",&[("message",error)])?;}},Err(error)=>reject(incoming,&error)}},
    IncomingKind::Call=>{if calls.len()>=64{reject(incoming,"business inflight capacity reached");}else{match installed.admit(&node,&incoming){Ok(call)=>calls.push((incoming,call,None)),Err(error)=>reject(incoming,&error)}}},
    _=>reject(incoming,"this service exports fixed entry instances only"),
   }
  }
  for index in (0..calls.len()).rev(){
   if calls[index].2.is_none(){match calls[index].1.poll(){Ok(Some(bytes))=>calls[index].2=Some(bytes),Ok(None)=>continue,Err(error)=>{let(incoming,_,_)=calls.swap_remove(index);reject(incoming,&diagnostics(error));continue;}}}
   let(incoming,call,bytes)=calls.swap_remove(index);
   match incoming.reply(bytes.unwrap()){
    Ok(receipt)=>{let _=receipt.wait(Duration::from_millis(250));},
    Err((rpc::Error::Full,incoming,bytes))if incoming.session_open()&&Instant::now()<incoming.deadline=>calls.push((incoming,call,Some(bytes))),
    Err(_)=>{},
   }
  }
  if let Some((identity,reply))=installed.finish(){
   // Preserve exact coordinator identity while terminal groups become callable again.
   installed.history.push((identity,reply.clone()));
   emit("publication",&[("transaction",format!("{:?}",reply.transaction.parts())),("phase",format!("{:?}",reply.phase)),("release",crate::spawn::release_hex(&reply.release)),("actors",reply.actors.to_string())])?;
   if reply.phase==Phase::Released{
    releases+=1;
   }
  }
  if config.exit_after.is_some_and(|limit|releases>=limit)&&calls.is_empty()&&node.peer_info(&config.coordinator).is_some_and(|info|!info.connected){break;}
  if Instant::now()>=registration_retry{
   if !manager.registration_alive().unwrap_or(false){let _=manager.restore_registration(Duration::from_millis(100));}registration_retry=Instant::now()+Duration::from_millis(250);
  }
  if let Some(info)=node.peer_info(&config.coordinator){if info.replace_ready{
   if let Some(reason)=info.reason{let _=manager.observe_handoff_closed(&config.coordinator,info.connection_id,reason);}
   let report=manager.accept_current_before(&config.coordinator,Instant::now()+Duration::from_millis(100));
   if let Ok(peer)=report.outcome{if let Ok(lease)=manager.handoff(&config.coordinator,peer.connection_id){let _=node.replace_lease(lease);}}
  }}
 }
 endpoint.shutdown();drop(installed);let _=manager.shutdown();emit("closed",&[("reason","release_limit".into())])
}
