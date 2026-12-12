//! Dedicated serialized remote Actor service. No CER-lines business requests
//! run concurrently with network requests, so budgets/reports stay isolated.
use super::*;
use std::collections::BTreeSet;
use cel_distributed::rpc::{self,ExportSpec,Incoming,IncomingKind};
use celc_actor::nested_contract::TypedReply;
use cel_wire::ResponseStatus;
fn line(text:&str)->bool{let mut out=io::stdout().lock();writeln!(out,"{text}").and_then(|()|out.flush()).is_ok()}
fn diagnostic(code:&str,message:impl Into<String>)->Vec<Diagnostic>{vec![Diagnostic::new("node",code,message)]}
fn registration(json:&mut Json,info:&cel_distributed::rpc_node::RegistrationInfo)->std::result::Result<(),()>{
 json.raw(&format!("{{\"registered\":{},\"generation\":",info.registered))?;
 if let Some(generation)=info.generation{json.string(&generation.to_string())?;}else{json.raw("null")?;}
 json.raw(",\"attempts\":")?;json.string(&info.attempts.to_string())?;
 json.raw(",\"recoveries\":")?;json.string(&info.recoveries.to_string())?;
 json.raw(&format!(",\"retryInMs\":{},\"lastError\":",info.retry_in_ms))?;
 if let Some(error)=info.last_error{json.string(error)?;}else{json.raw("null")?;}json.raw("}")
}
fn events(node:&cel_distributed::rpc_node::Node)->bool{
 use cel_distributed::node::{NodeEvent,NodeVisibility};
 let batch=node.take_events();
 if batch.dropped>0&&!line(&format!("{{\"event\":\"node_events_lost\",\"count\":\"{}\"}}",batch.dropped)){return false;}
 for event in batch.events{
  let (event,peer,visibility,id,reason)=match event{
   NodeEvent::NodeUp{peer,visibility,connection_id}=>("node_up",peer,visibility,connection_id,None),
   NodeEvent::NodeDown{peer,visibility,connection_id,reason}=>("node_down",peer,visibility,connection_id,Some(reason)),
   NodeEvent::ConnectionFailed{peer,visibility,connection_id,reason}=>("node_connection_failed",peer,visibility,connection_id,Some(reason)),
  };
  let mut json=Json::new();let encoded=(||{
   json.raw("{\"event\":")?;json.string(event)?;json.raw(",\"node\":")?;json.string(peer.name.as_str())?;
   json.raw(",\"connectionId\":")?;json.string(&id.to_string())?;json.raw(",\"incarnation\":")?;json.string(&peer.incarnation.to_string())?;
   json.raw(",\"visibility\":")?;json.string(match visibility{NodeVisibility::Visible=>"visible",NodeVisibility::Hidden=>"hidden"})?;
   json.raw(",\"reason\":")?;if let Some(reason)=reason{json.string(rpc::reason_name(reason))?;}else{json.raw("null")?;}json.raw("}")
  })();
  if encoded.is_err()||!line(&json.text){return false;}
 }true
}
fn closed(node:&mut cel_distributed::rpc_node::Node,session:&mut crate::resident::Session,reason:&str,failed:bool)->i32{
 node.shutdown();session.shutdown();session.report_node_diagnostics();let logged=events(node);
 let mut json=Json::new();let encoded=json.raw("{\"event\":\"closed\",\"reason\":").and_then(|()|json.string(reason)).and_then(|()|json.raw("}"));
 if logged&&encoded.is_ok()&&line(&json.text)&&!failed{0}else{1}
}
fn retired(node:&mut cel_distributed::rpc_node::Node,session:&mut crate::resident::Session,factory:&mut crate::spawn::Host,export:&str,reason:&str,failed:bool)->i32{
 use cel_nested_vm::scheduled_actor::ExitReason;
 let draining=crate::cli::quote_json(reason).is_ok_and(|reason|line(&format!("{{\"event\":\"draining\",\"reason\":{reason}}}")));
 let exit=if failed{rpc::RemoteExit::Failed}else{match session.exit_reason(){
  Some(ExitReason::Normal)=>rpc::RemoteExit::Normal,Some(ExitReason::Stopped)=>rpc::RemoteExit::Stopped,
  Some(ExitReason::Failed(_)|ExitReason::NoProcess)=>rpc::RemoteExit::Failed,_=>rpc::RemoteExit::Shutdown,
 }};
 // Retire the local driver first so outgoing links can enqueue their
 // owner's terminal reason before the node's bounded control flush.
 factory.shutdown(&node.endpoint.handle());session.shutdown();
 let handle=node.endpoint.handle();handle.unpublish_with_reason(export,exit);let _=handle.flush_monitor_events(Duration::from_millis(250));
 closed(node,session,reason,failed||!draining)
}
fn metadata(event:&str,config:&cel_distributed::rpc_node::Config,export:&str,handlers:&BTreeSet<u32>,node:Option<&cel_distributed::rpc_node::Node>,catalog:&crate::spawn::Catalog,contract:&celc_actor::nested_contract::ActorTypeContract)->bool{
 let mut json=Json::new();let result=(||{
  json.raw("{\"event\":")?;json.string(event)?;json.raw(",\"protocol\":\"cel-actor-tcp-v6\",\"node\":")?;json.string(&config.name)?;
  json.raw(",\"peer\":")?;json.string(&config.peer)?;json.raw(",\"export\":")?;json.string(export)?;
  json.raw(",\"checkedOnly\":")?;json.raw(if event=="checked"{"true"}else{"false"})?;
  json.raw(&format!(",\"contract\":{{\"actorType\":\"{:032x}\",\"schemaVersion\":{},\"directory\":",contract.actor_type_id,contract.version))?;json.string(&crate::spawn::release_hex(&contract.directory_hash))?;json.raw("}")?;
  json.raw(",\"transport\":\"tcp\",\"encrypted\":false,\"authentication\":")?;json.string(if config.local_dev{"local-dev"}else{"cookie-handshake-only"})?;json.raw(",\"frameAuthentication\":false,\"listen\":")?;
  json.string(&node.map_or(config.listen,|node|node.local_addr()).to_string())?;
  json.raw(",\"advertise\":")?;
  if let Some(address)=node.and_then(|node|node.advertised_addr()).or(config.advertise){json.string(&address.to_string())?;}else{json.raw("null")?;}
  json.raw(",\"localDiscovery\":")?;json.string(&config.discovery.to_string())?;
  json.raw(",\"peerDiscovery\":")?;json.string(&config.peer_discovery.unwrap_or(config.discovery).to_string())?;
  json.raw(&format!(",\"heartbeatMs\":{},\"deadMs\":{}",config.liveness.interval.as_millis(),config.liveness.timeout.as_millis()))?;
  json.raw(&format!(",\"registrationRetryMs\":{},\"registrationRetryMaxMs\":{}",config.discovery_recovery.initial.as_millis(),config.discovery_recovery.maximum.as_millis()))?;
  json.raw(&format!(",\"reconnect\":{},\"reconnectMs\":{},\"reconnectMaxMs\":{},\"reconnectAttemptMs\":{}",config.reconnect.enabled,config.reconnect.initial.as_millis(),config.reconnect.maximum.as_millis(),config.reconnect.attempt_timeout.as_millis()))?;
  json.raw(&format!(",\"creditFrames\":{},\"creditBytes\":{},\"batchMessages\":{},\"batchBytes\":{}",config.credit.frames,config.credit.bytes,config.batch.messages,config.batch.bytes))?;
  json.raw(&format!(",\"io\":{{\"backend\":\"mio\",\"socketOwners\":{},\"incomingSlots\":{},\"producerMode\":\"per-peer\",\"stats\":",
   node.map_or(1,|node|node.endpoint.handle().reactor_count()),node.map_or(config.credit.frames as usize,|node|node.endpoint.handle().incoming_slots())))?;
  if let Some(node)=node{
   let stats=node.endpoint.handle().reactor_stats();
   json.raw(&format!("{{\"active\":{},\"polls\":\"{}\",\"readCalls\":\"{}\",\"writeCalls\":\"{}\",\"sendBytes\":{},\"receiveBytes\":{}}}",
    stats.active,stats.polls,stats.read_calls,stats.write_calls,stats.send_bytes,stats.receive_bytes))?;
  }else{json.raw("null")?;}json.raw("}")?;
  json.raw(",\"registration\":")?;if let Some(node)=node{registration(&mut json,&node.registration_info())?;}else{json.raw("null")?;}
  json.raw(&format!(",\"spawnCapacity\":{},\"spawnEntries\":[",catalog.capacity))?;
  for(index,entry)in catalog.entries().enumerate(){
   if index>0{json.raw(",")?;}json.raw("{\"entry\":")?;json.string(&entry.key)?;json.raw(",\"release\":")?;json.string(&crate::spawn::release_hex(&entry.release))?;
   json.raw(",\"keyId\":")?;json.string(&entry.key_id)?;json.raw(",\"counter\":")?;json.string(&entry.counter.to_string())?;
   json.raw(",\"actor\":")?;json.string(entry.actor())?;json.raw(",\"group\":")?;json.string(&format!("$spawn:{}",entry.key))?;
   json.raw(&format!(",\"capacity\":{},\"initializer\":",entry.limit))?;if let Some(id)=entry.initializer{json.raw(&id.to_string())?;}else{json.raw("null")?;}
   json.raw(",\"handlers\":[")?;for(i,id)in entry.handlers.iter().enumerate(){if i>0{json.raw(",")?;}json.raw(&id.to_string())?;}json.raw("]}")?;
  }
  json.raw("],\"handlers\":[")?;for (index,id) in handlers.iter().enumerate(){if index>0{json.raw(",")?;}json.raw(&id.to_string())?;}
  json.raw("]}")
 })();result.is_ok()&&line(&json.text)
}
fn reply(mut incoming:Incoming,mut bytes:Vec<u8>)->bool{
 // Retain the encoded result while retrying queue admission. The Handler
 // has already run and must never be retried because a socket write failed.
 let until=Instant::now()+Duration::from_secs(1);
 loop{
  match incoming.reply(bytes){
   Ok(receipt)=>return receipt.wait(until.saturating_duration_since(Instant::now())).is_ok(),
   Err((rpc::Error::Full,retained,payload)) if Instant::now()<until=>{
    incoming=retained;bytes=payload;std::thread::sleep(Duration::from_millis(5));
   },
   Err(_)=>return false,
  }
 }
}
#[derive(Clone,Copy)]
enum ControlReply<'a>{Spawned(cel_distributed::RemoteActor),Stopped(bool),Rejected(&'a str)}
fn control_reply(mut incoming:Incoming,response:ControlReply<'_>)->bool{
 let until=Instant::now()+Duration::from_secs(1);
 loop{
  let sent=match response{ControlReply::Spawned(address)=>incoming.spawned(address),ControlReply::Stopped(value)=>incoming.stopped(value),ControlReply::Rejected(reason)=>incoming.reject(reason)};
  match sent{
   Ok(receipt)=>return receipt.wait(until.saturating_duration_since(Instant::now())).is_ok(),
   Err((rpc::Error::Full,retained))if Instant::now()<until=>{incoming=retained;std::thread::sleep(Duration::from_millis(5));},
   Err(_)=>return false,
  }
 }
}
pub(super) fn run(mut parsed:Arguments)->i32{
 let node_config=parsed.runtime.node.take().unwrap();
 if parsed.runtime.handle_signals{parsed.runtime.process=parsed.runtime.process.with_shutdown_signal(crate::shutdown_signals::flag());}
 let process=parsed.runtime.process.clone();let handle_signals=parsed.runtime.handle_signals;let diagnostics=parsed.runtime.service_status_interval.is_some();
 let source=match std::fs::File::open(&parsed.input[0]).map_err(|e|e.to_string()).and_then(read_source){
  Ok(source)=>source,Err(error)=>return render(Err(diagnostic("E_INPUT",error)),true),
 };
 let export=parsed.export.as_deref().unwrap();
 let service_config=crate::resident::Config{
  options:parsed.options,runtime:parsed.runtime,request_timeout:Duration::from_millis(parsed.timeout_ms.unwrap_or(30_000)),attached_node:true,
 };
 let catalog=if parsed.spawn.enabled(){match crate::spawn::Catalog::load(&parsed.spawn,service_config.clone()){Ok(catalog)=>catalog,Err(errors)=>return render(Err(errors),true)}}else{crate::spawn::Catalog::empty()};
 let file=celc_parser::source_file_name(std::path::Path::new(&parsed.input[0]));
 let plan=match crate::resident::Plan::compile_named(&source,file,parsed.serve_actor.as_deref().unwrap(),service_config,parsed.schema_version){Ok(plan)=>plan,Err(errors)=>return render(Err(errors),true)};
 let mut publication=match publication::Watch::new(parsed.upgrade){Ok(watch)=>watch,Err(errors)=>return render(Err(errors),true)};
 let mut handlers=BTreeSet::new();
 for selected in &parsed.export_handlers{
  let Some(handler)=plan.contract().handlers.iter().find(|handler|handler.name==*selected||handler.id.to_string()==*selected) else{
   return render(Err(diagnostic("E_REMOTE_HANDLER",format!("unknown export Handler {selected}"))),true);
  };
  if !handlers.insert(handler.id){return render(Err(diagnostic("E_REMOTE_HANDLER","duplicate export Handler")),true);}
  if let Err(errors)=crate::asynchronous::validate_remote_handler(plan.contract(),handler.id){return render(Err(errors),true);}
 }
 if plan.check_only(){
  if let Some(watch)=&publication{let checked=if parsed.upgrade_spawn{watch.check_factory(&catalog)}else{watch.check(&plan,Some(&handlers))};if let Err(errors)=checked{return render(Err(errors),true);}}
  return if metadata("checked",&node_config,export,&handlers,None,&catalog,plan.contract()){0}else{1};
 }
 let contract=plan.contract();
 let spec=ExportSpec{name:export.into(),actor_type:contract.actor_type_id,version:contract.version,directory:contract.directory_hash,handlers:handlers.clone()};
 crate::crash_dump::install_panic_dump_hook(Some(crate::crash_dump::DEFAULT_CRASH_DUMP_PATH));
 let mut session=match plan.start(){Ok(session)=>session,Err(errors)=>return render(Err(errors),true)};
 let mut node=match node_config.start_exported(vec![spec]){Ok(node)=>node,Err(error)=>return render(Err(diagnostic("E_NODE_START",format!("node {} -> {} via discovery {}: {error}",node_config.name,node_config.peer,node_config.discovery))),true)};
 let _signals=if handle_signals{match crate::shutdown_signals::Guard::install(){Ok(guard)=>Some(guard),Err(error)=>return render(Err(diagnostic("E_SIGNAL",error)),true)}}else{None};
 let mut factory=crate::spawn::Host::new(catalog);
 if let Err(errors)=session.attach_node(node.endpoint.handle()){return render(Err(errors),true);}
 if diagnostics{session.attach_node_diagnostics(crate::node_status::Source::new(&node,&node_config,export));}
 let control=if parsed.control_stdin{match super::node_control::Input::start(process.clone()){Ok(input)=>Some(input),Err(error)=>return render(Err(diagnostic("E_NODE_CONTROL",error.to_string())),true)}}else{None};
 let root_address=node.endpoint.handle().exported_bindings().first().unwrap().address;
 if !metadata("ready",&node_config,export,&handlers,Some(&node),factory.catalog(),session.contract()){return 1;}
 if !events(&node){return 1;}
 let info=node.registration_info();let mut last_registration=(info.registered,info.recoveries);
 let mut count=0u64;let handle=node.endpoint.handle();
 loop{
  session.poll_diagnostics();
  if process.requested(){return retired(&mut node,&mut session,&mut factory,export,"shutdown_requested",false);}
  if let Some(control)=&control{
   let lost=control.take_lost();if lost>0&&!line(&format!("{{\"event\":\"control_commands_lost\",\"count\":\"{lost}\"}}")){return retired(&mut node,&mut session,&mut factory,export,"output_failed",true);}
   for _ in 0..16{match control.receiver.try_recv(){
    Ok(super::node_control::Command::Info)=>{if !session.diagnostic_report().is_ok_and(|text|line(&text))||!crate::node_status::Source::new(&node,&node_config,export).encode().is_ok_and(|text|line(&text)){return retired(&mut node,&mut session,&mut factory,export,"output_failed",true);}},
    Ok(super::node_control::Command::Error(message))=>{if !crate::cli::quote_json(message).is_ok_and(|message|line(&format!("{{\"event\":\"control_error\",\"code\":\"E_NODE_CONTROL\",\"message\":{message}}}"))){return retired(&mut node,&mut session,&mut factory,export,"output_failed",true);}},
    Err(_)=>break,
   }}
  }
  factory.sweep(&handle);
  if let Some(result)=publication.as_mut().and_then(|watch|if parsed.upgrade_spawn{watch.poll_factory(&factory)}else{watch.poll(&session)}){
   let result=result.and_then(|candidate|if process.requested(){Err(diagnostic("E_SHUTTING_DOWN","node is draining; publication was not committed"))}else if parsed.upgrade_spawn{factory.publish_entry(candidate,&handle)}else{session.publish_export(candidate,&handle,root_address)});
   if !publication::report(result).is_ok_and(|text|line(&text)){return 1;}
  }
  if !events(&node){return 1;}
  if session.is_stopped(){
   let failed=session.exit_reason().is_some_and(|reason|reason.abnormal());
   let reason=session.closed_reason().unwrap_or(if failed{"actor_failed"}else{"actor_stopped"});
   return retired(&mut node,&mut session,&mut factory,export,reason,failed);
  }
  let info=node.registration_info();
  if (info.registered,info.recoveries)!=last_registration{
   let mut json=Json::new();let encoded=(||{
    json.raw("{\"event\":")?;json.string(if info.registered{"registration_restored"}else{"registration_lost"})?;
    json.raw(",\"registration\":")?;registration(&mut json,&info)?;json.raw("}")
   })();
   if encoded.is_err()||!line(&json.text){return 1;}last_registration=(info.registered,info.recoveries);
  }
  let incoming=match node.endpoint.receive_timeout(Duration::from_millis(100)){
   Ok(Some(incoming))=>incoming,
   Ok(None)=>{if !node_config.reconnect.enabled&&handle.nodes().is_empty(){factory.shutdown(&handle);return closed(&mut node,&mut session,"node_down",false);}
    continue;
   },
   Err(error)=>return render(Err(diagnostic("E_NODE_RECEIVE",error.to_string())),true),
  };
  if process.requested(){control_reply(incoming,ControlReply::Rejected("node is draining"));return retired(&mut node,&mut session,&mut factory,export,"shutdown_requested",false);}
  count=match count.checked_add(1){Some(value)=>value,None=>return 1};
  if !matches!(incoming.operation,IncomingKind::Call){
   let operation=incoming.operation.clone();let [high,low,sequence]=incoming.reference.parts();
   let(mut initialization,mut address)=(None,matches!(operation,IncomingKind::Stop).then_some(incoming.binding.address));
   let response=if Instant::now()>=incoming.deadline||!incoming.session_open(){ControlReply::Rejected("remote request expired")}else{
    match &operation{
     IncomingKind::Spawn{..}=>{
      let outcome=factory.spawn(&incoming,&handle);initialization=outcome.initialization;
      match outcome.result{Ok(created)=>{address=Some(created);ControlReply::Spawned(created)},Err(reason)=>ControlReply::Rejected(reason)}
     },
     IncomingKind::Stop=>ControlReply::Stopped(factory.stop(incoming.binding.address,&handle)),
     _=>ControlReply::Rejected("this host has no installed release agent"),
    }
   };
   let sent=control_reply(incoming,response);
   let mut json=Json::new();let logged=(||{
    json.raw("{\"event\":")?;json.string(match operation{IncomingKind::Spawn{..}=>"remote_spawn",IncomingKind::Stop=>"remote_stop",_=>"remote_release_rejected"})?;
    json.raw(&format!(",\"requestId\":\"{sequence}\",\"reference\":\"{high:016x}{low:016x}:{sequence:016x}\",\"replyWritten\":{sent},\"entry\":"))?;
    if let IncomingKind::Spawn{entry,..}=&operation{json.string(entry)?;}else{json.raw("null")?;}
    json.raw(",\"release\":")?;if let IncomingKind::Spawn{release,..}=&operation{json.string(&crate::spawn::release_hex(release))?;}else{json.raw("null")?;}
    json.raw(",\"actorSlot\":")?;
    if let Some(address)=address{json.string(&address.slot.to_string())?;}else{json.raw("null")?;}
    json.raw(",\"accepted\":")?;json.raw(if matches!(response,ControlReply::Rejected(_)){"false"}else{"true"})?;
    json.raw(",\"rejection\":")?;if let ControlReply::Rejected(reason)=response{json.string(reason)?;}else{json.raw("null")?;}
    json.raw(",\"initialization\":")?;if let Some(report)=&initialization{json.raw(&encode_report(report).map_err(|_|())?)?;}else{json.raw("null")?;}json.raw("}")
   })();
   if logged.is_err()||!line(&json.text){return 1;}
   if parsed.max_requests.is_some_and(|limit|count>=limit){return retired(&mut node,&mut session,&mut factory,export,"request_limit",false);}
   continue;
  }
  let spawned=factory.owns(incoming.binding.address);
  if !incoming.export_current(){control_reply(incoming,ControlReply::Rejected("remote schema changed; resolve the export again"));continue;}
  if !spawned&&incoming.binding.address!=root_address{control_reply(incoming,ControlReply::Rejected("remote route is stale"));continue;}
  let handler=incoming.handler;let [high,low,sequence]=incoming.reference.parts();let serial=u128::from(sequence);
  // Validate nested descriptors, count, exact Handler and correlation before
  // creating any VM work. Dead requests cannot mutate resident state.
  let contract=if spawned{factory.contract(incoming.binding.address).unwrap()}else{session.contract()};
  let decoded=contract.decode_message(&incoming.payload);
  let allowed=if spawned{factory.allowed(incoming.binding.address,handler)}else{handlers.contains(&handler)};
  let result=match decoded{
   Ok((id,request_id,args)) if id==handler&&request_id==serial&&allowed&&Instant::now()<incoming.deadline=>{
    if spawned{factory.request(incoming.binding.address,id,args,incoming.deadline)}else{session.request_values(id,args,incoming.deadline)}
   },
   _=>Err(diagnostic("E_REMOTE_REJECTED","remote message expired or failed type/correlation checks")),
  };
  let response=match &result{
   Ok(execution) if execution.outcome.error.is_none()=>TypedReply::Success(execution.outcome.reply.clone()),
   Ok(execution) if matches!(execution.outcome.error,Some(cel_nested_vm::eval::Error::Cancelled|cel_nested_vm::eval::Error::DeadlineExceeded|cel_nested_vm::eval::Error::ShutdownTimeout))=>TypedReply::Failure(ResponseStatus::Cancelled),
   Ok(_)=>TypedReply::Failure(ResponseStatus::Internal),Err(_)=>TypedReply::Failure(ResponseStatus::Rejected),
  };
  let contract=if spawned{factory.contract(incoming.binding.address).unwrap()}else{session.contract()};
  let encoded=contract.encode_reply(handler,serial,&response);
  let bytes=match encoded{
   Ok(bytes) if bytes.len()<=rpc::MAX_BODY=>bytes,
   _=>match contract.encode_reply(handler,serial,&TypedReply::Failure(ResponseStatus::Internal)){
    Ok(bytes)=>bytes,Err(_)=>return render(Err(diagnostic("E_REMOTE_REPLY","remote reply encoding failed")),true),
   },
  };
  let sent=reply(incoming,bytes);
  // Remote stdout remains in this server's NDJSON log. It is not spliced
  // into the client invocation or its shared output budget.
  let report=encode_report(&result).unwrap_or_else(|()|"{\"ok\":false,\"diagnostics\":[{\"code\":\"E_JSON_LIMIT\"}]}".into());
  let mut json=Json::new();let logged=(||{json.raw(&format!("{{\"event\":\"remote_request\",\"requestId\":\"{serial}\",\"reference\":\"{high:016x}{low:016x}:{sequence:016x}\",\"handler\":{handler},\"replyWritten\":{sent},\"report\":"))?;json.raw(&report)?;json.raw("}")})();
  let reported=logged.is_ok()&&line(&json.text);
  if result.as_ref().is_ok_and(|execution|matches!(execution.outcome.error,Some(cel_nested_vm::eval::Error::ShutdownTimeout))){session.mark_shutdown_timeout();return retired(&mut node,&mut session,&mut factory,export,"shutdown_timeout",true);}
  // An executed Handler is never replayed. A reconnecting service keeps its
  // resident state even if the old connection cannot carry that reply.
  if !reported{return 1;}
if !sent&&!node_config.reconnect.enabled{factory.shutdown(&handle);return closed(&mut node,&mut session,"reply_write_failed",true);}
  if session.is_stopped()||parsed.max_requests.is_some_and(|limit|count>=limit){
   let reason=if session.is_stopped(){session.closed_reason().unwrap_or("actor_stopped")}else{"request_limit"};
   let failed=matches!(reason,"actor_failed"|"cleanup_failed"|"not_idle");
   return retired(&mut node,&mut session,&mut factory,export,reason,failed);
  }
 }
}
