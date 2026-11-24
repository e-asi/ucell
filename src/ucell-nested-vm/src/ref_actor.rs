//! Ref-correlated reply mailboxes. Kind/schema is metadata, never the Ref key.
use super::*;
use std::time::Instant;
use std::sync::atomic::AtomicU8;
use ucell_mailbox::{Reference,RefMailbox};
use ucell_distributed::rpc;
#[path="remote_ref.rs"]
mod remote;
#[path="remote_monitor.rs"]
mod watch;
#[path="remote_link.rs"] mod links;
pub(super) use links::Receipt as LinkReceipt;
pub(super) use watch::Receipt as WatchReceipt;
const MESSAGE_BYTES:usize=1024*1024;
const MAILBOX_BYTES:usize=8*MESSAGE_BYTES;

struct Bytes { used:Arc<AtomicUsize>,count:usize }
impl Drop for Bytes{fn drop(&mut self){self.used.fetch_sub(self.count,Ordering::AcqRel);}}
pub(super) struct Message { actor:u128,handler:u32,value:Value,arrived:Instant,_bytes:Bytes,_resources:Option<crate::shared_resources::Lease> }
struct Inbox { queue:Arc<RefMailbox<Message>>,pending:usize,resource_keys:std::collections::BTreeSet<Reference> }
pub(super) struct StartReceipt { state:Arc<AtomicU8>,committed:bool }
impl StartReceipt{pub(super) fn commit(mut self){self.state.store(1,Ordering::Release);self.committed=true;}}
impl Drop for StartReceipt{fn drop(&mut self){if !self.committed{self.state.store(2,Ordering::Release);}}}
#[expect(clippy::large_enum_variant)] // Keep local/remote request custody inline on the call path.
enum Work{Local(Option<Call>),Remote{binding:rpc::Binding,plan:Arc<Plan>,payload:Option<Vec<u8>>,pending:Option<rpc::Pending>,options:crate::owned_async::Options}}
struct Request { caller:u64,reference:Reference,actor:u128,handler:u32,shape:ValueShape,work:Work,_permit:Permit,bytes:Option<Bytes>,start:Arc<AtomicU8> }
impl Drop for Request{fn drop(&mut self){if let Work::Local(Some(call))=&self.work{call.cancel();}}}
struct Receive { caller:u64,reference:Reference,actor:u128,handler:u32,at:Instant,effect:Effect,permit:Permit,unwrap:bool }
struct Select{caller:u64,keys:Vec<Reference>,at:Instant,shutdown:bool,effect:Effect,permit:Permit}
pub(super) struct State { scoped:HashMap<(u64,Reference),Weak<AtomicBool>>,selects:Vec<Select>,capacity:usize,inboxes:HashMap<u64,Inbox>,requests:Vec<Request>,receives:Vec<Receive>,bytes:Arc<AtomicUsize>,remote:Option<rpc::Handle>,imports:BTreeMap<u64,rpc::Binding>,next_import:u64,lookups:Vec<remote::Lookup>,watches:watch::State,links:links::State }
fn reference(value:&Value)->Result<Reference,Fault>{
 let Value::Record(parts)=value else{return Err(invalid("Ref carrier is missing"));};
 let [Value::U64(a),Value::U64(b),Value::U64(serial)]=parts.as_slice() else{return Err(invalid("invalid Ref carrier"));};
 Reference::from_parts([*a,*b,*serial]).map_err(|_|invalid("invalid Ref identity"))
}
fn value(reference:Reference)->Value{Value::Record(reference.parts().into_iter().map(Value::U64).collect())}
fn ok(payload:Value)->Value{Value::Ok(Box::new(Value::Some(Box::new(payload))))}
impl State{
 pub(super) fn new(capacity:usize,remote:Option<rpc::Handle>)->Self{Self{scoped:HashMap::new(),selects:Vec::new(),capacity,inboxes:HashMap::new(),requests:vec![],receives:vec![],bytes:Arc::new(AtomicUsize::new(0)),remote,imports:BTreeMap::new(),next_import:1,lookups:vec![],watches:watch::State::default(),links:links::State::default()}}
 pub(super) fn has_waiters(&self)->bool{!self.receives.is_empty()||!self.selects.is_empty()}
 pub(super) fn attach_node(&mut self,node:rpc::Handle,root:Option<Arc<crate::scheduled_actor::ScheduledActor>>)->Result<(),Fault>{
  if self.remote.is_some()||!self.lookups.is_empty()||!self.requests.is_empty()||!self.imports.is_empty(){return Err(invalid("node context is already attached or active"));}
  if let Some(root)=root{self.links.bind_root(&node,root)?;}
  self.remote=Some(node);Ok(())
 }
 pub(super) fn bind_export(&mut self,address:ucell_distributed::RemoteActor,root:Arc<crate::scheduled_actor::ScheduledActor>)->Result<(),Fault>{
  let node=self.remote.as_ref().ok_or_else(||invalid("node is not attached"))?;self.links.bind_export(node,address,root)
 }
 fn reserve(&self,count:usize)->Result<Bytes,Fault>{
  self.bytes.fetch_update(Ordering::AcqRel,Ordering::Acquire,|used|used.checked_add(count).filter(|total|*total<=MAILBOX_BYTES))
   .map_err(|_|invalid("Ref reply mailbox byte budget reached"))?;
  Ok(Bytes{used:Arc::clone(&self.bytes),count})
 }
 fn inbox(&mut self,caller:u64)->&mut Inbox{self.inboxes.entry(caller).or_insert_with(||Inbox{queue:Arc::new(RefMailbox::new(self.capacity)),pending:0,resource_keys:Default::default()})}
 pub(super) fn prune_shared_replies(&mut self,live:&std::collections::BTreeSet<Reference>){
  for inbox in self.inboxes.values_mut(){
   let dead=inbox.resource_keys.difference(live).copied().collect::<Vec<_>>();
   for key in dead{while let Ok(Some(claim))=inbox.queue.try_claim(key){drop(claim.commit());}inbox.resource_keys.remove(&key);}
   inbox.resource_keys.retain(|key|inbox.queue.contains_tag(*key));
  }
 }
 fn room(&mut self,caller:u64)->Result<(),Fault>{let capacity=self.capacity;let inbox=self.inbox(caller);
  if inbox.queue.len()+inbox.pending>=capacity{Err(invalid("Ref reply mailbox is full"))}else{Ok(())}
 }
 #[allow(clippy::result_large_err)] // Caller retains the one-shot effect when admission fails.
 pub(super) fn route(&mut self,owner:&Owner,catalog:&Catalog,mut job:Job,operation:&Operation,ready:&mut VecDeque<Ready>)->Result<(),(Fault,Effect)>{
  let fail=|fault,job:Job|Err((fault,job.effect));
  if matches!(operation.kind,Kind::LinkRemote|Kind::UnlinkRemote|Kind::ReceiveRemoteExit){return self.link_route(owner,catalog,job,operation,ready);}
  if operation.kind==Kind::MakeRef{
   return match Reference::fresh(){Ok(reference)=>{result(job.effect,Some(value(reference)),job.permit,ready);Ok(())},Err(error)=>fail(invalid(format!("make_ref: {error:?}")),job)};
  }
  if operation.kind==Kind::RefEqual{
   let args=&job.effect.request().arguments;
   let same=reference(&args[0]).and_then(|a|reference(&args[1]).map(|b|a==b));
   return match same{Ok(same)=>{result(job.effect,Some(Value::Bool(same)),job.permit,ready);Ok(())},Err(fault)=>fail(fault,job)};
  }
  if matches!(operation.kind,Kind::MonitorNode|Kind::NodeDown|Kind::DemonitorNode|Kind::MonitorRemote|Kind::RemoteDown|Kind::DemonitorRemote){return self.watch_route(owner,catalog,job,operation,ready);}
  if ucellc_actor::local_actor::is_remote_operation(operation.kind){return self.remote_route(owner,catalog,job,operation,ready);}
  if matches!(operation.kind,Kind::WaitAny|Kind::WaitAnyShutdown){
   let [Value::Vector{elements,..},Value::U64(milliseconds)]=job.effect.request().arguments.as_slice()else{return fail(invalid("wait_any requires Vec<Ref>,timeout"),job);};
   if elements.len()>64||*milliseconds>86_400_000{return fail(invalid("wait_any allows at most 64 refs and 24 hours"),job);}
   let keys=match elements.iter().map(reference).collect::<Result<Vec<_>,_>>(){Ok(keys)=>keys,Err(fault)=>return fail(fault,job)};
   let mut unique=std::collections::HashSet::new();if keys.iter().any(|key|!unique.insert(*key)){return fail(invalid("wait_any rejects duplicate refs"),job);}
   self.selects.push(Select{caller:job.caller,keys,at:Instant::now()+Duration::from_millis(*milliseconds),shutdown:operation.kind==Kind::WaitAnyShutdown,effect:job.effect,permit:job.permit});return Ok(());
  }
  if operation.kind==Kind::CancelRequest{
   let selected=match reference(&job.effect.request().arguments[0]){Ok(key)=>key,Err(fault)=>return fail(fault,job)};
   self.scoped.remove(&(job.caller,selected));let mut changed=false;
   for request in self.requests.iter().filter(|request|request.caller==job.caller&&request.reference==selected){changed|=request.start.swap(2,Ordering::AcqRel)!=2;}
   if let Some(claim)=self.inboxes.get(&job.caller).and_then(|inbox|inbox.queue.try_claim(selected).ok().flatten()){drop(claim.commit());changed=true;}
   result(job.effect,Some(Value::Bool(changed)),job.permit,ready);return Ok(());
  }
  let plan=&catalog.plans[&operation.actor];let actor=plan.contract().actor_type_id;let handler=operation.handler.unwrap();
  if matches!(operation.kind,Kind::Receive|Kind::ReceiveValue){
   let args=&job.effect.request().arguments;
   let selected=match reference(&args[0]){Ok(reference)=>reference,Err(fault)=>return fail(fault,job)};
   let Value::U64(milliseconds)=args[1] else{return fail(invalid("receive timeout requires u64 milliseconds"),job);};
   if milliseconds>86_400_000{return fail(invalid("receive timeout exceeds 24 hours"),job);}
   let Some(at)=Instant::now().checked_add(Duration::from_millis(milliseconds)) else{return fail(invalid("receive timeout overflow"),job);};
   self.receives.push(Receive{caller:job.caller,reference:selected,actor,handler,at,effect:job.effect,permit:job.permit,unwrap:operation.kind==Kind::ReceiveValue});return Ok(());
  }
  let arguments=job.effect.take_arguments();
  let Some(Value::Record(receiver))=arguments.first() else{return fail(invalid("request/post needs ActorRef"),job);};
  let [Value::U64(domain),Value::U64(slot)]=receiver.as_slice() else{return fail(invalid("invalid request/post ActorRef"),job);};
  if *domain!=owner.domain(){return fail(invalid("ActorRef belongs to a different runtime"),job);}
  let slot=*slot;
  macro_rules! reject_request{($fault:expr)=>{{let fault:Fault=$fault;
   if operation.kind==Kind::TryRequest{result(job.effect,Some(Value::Err(Box::new(Value::Text(format!("{fault:?}"))))),job.permit,ready);return Ok(());}
   return Err((fault,job.effect));
  }}}
  if let Err(fault)=owner.validate_actor(slot,actor){reject_request!(fault);}
  if operation.kind==Kind::Post{
   let selected=match reference(&arguments[1]){Ok(reference)=>reference,Err(fault)=>return fail(fault,job)};
   if let Err(fault)=self.room(slot){return fail(fault,job);}
   let resources=owner.resources.lease();
   if let Some(resources)=&resources{resources.for_reference(selected);}
   if let (Some(resources),Some(shape))=(&resources,plan.contract().handlers.iter().find(|h|h.id==handler).and_then(|h|h.output.as_ref())){resources.add(shape,&arguments[2]);}
   let payload=ok(arguments.into_iter().nth(2).unwrap());
   let count=match crate::eval::logical_value_bytes(&payload){Ok(count) if count<=MESSAGE_BYTES=>count,_=>return fail(invalid("post payload exceeds 1 MiB"),job)};
   let bytes=match self.reserve(count){Ok(bytes)=>bytes,Err(fault)=>return fail(fault,job)};
   let message=Message{actor,handler,value:payload,arrived:Instant::now(),_bytes:bytes,_resources:resources};
   let tracked=message._resources.is_some();let inbox=self.inbox(slot);
   if inbox.queue.try_send(selected,message).is_err(){return fail(invalid("post mailbox admission failed"),job);}
if tracked{inbox.resource_keys.insert(selected);}
   result(job.effect,None,job.permit,ready);return Ok(());
  }
  if let Err(fault)=self.room(job.caller){reject_request!(fault);}
  // Reserve a complete bounded result slot BEFORE admitting the request, so
  // its future reply cannot be displaced by subsequent post/request traffic.
  let bytes=match self.reserve(MESSAGE_BYTES){Ok(bytes)=>bytes,Err(fault)=>{reject_request!(fault);}};
  let selected=match Reference::fresh(){Ok(reference)=>reference,Err(error)=>{reject_request!(invalid(format!("request Ref: {error:?}")));}};
  let mut options=job.effect.execution_options();options.cancel=None;
  let call=match owner.admit(slot,actor,handler,arguments.into_iter().skip(1).collect(),options){Ok(call)=>call,Err(fault)=>{reject_request!(fault);}};
  if call.service_control(){job.permit.control();}
  if let Some(resources)=call.retain_shared_reply(){resources.for_reference(selected);}
  if job.effect.execution_options().shared.as_ref().is_some_and(|budget|budget.is_scoped_work())||owner.scoped_source(job.caller,&job.effect.task_scope(),slot,actor).is_ok(){self.scoped.insert((job.caller,selected),job.effect.task_scope());}
  let shape=plan.contract().handlers.iter().find(|candidate|candidate.id==handler).unwrap().output.clone().unwrap();
  self.inbox(job.caller).pending+=1;
  let start=Arc::new(AtomicU8::new(0));let receipt=StartReceipt{state:Arc::clone(&start),committed:false};
  let reference=if operation.kind==Kind::TryRequest{Value::Ok(Box::new(value(selected)))}else{value(selected)};
  match job.effect.encode_result(Some(reference)){
   Ok(reply)=>ready.push_back(Ready{reply:Some(reply),_permit:job.permit.clone(),receipt:None,reference:None,start:Some(receipt),watch:None,link_exit:None}),
   Err((fault,effect,_))=>{effect.fail(fault);drop(receipt);},
  }
  self.requests.push(Request{caller:job.caller,reference:selected,actor,handler,shape,work:Work::Local(Some(call)),_permit:job.permit,bytes:Some(bytes),start});
  Ok(())
 }
 pub(super) fn sweep(&mut self,owner:&Owner,handle:&Handle,ready:&mut VecDeque<Ready>){
  let ended=self.scoped.iter().filter(|(_,scope)|scope.upgrade().is_none_or(|live|!live.load(Ordering::Acquire))).map(|(key,_)|*key).collect::<Vec<_>>();
  for(caller,key)in ended{
   self.scoped.remove(&(caller,key));for request in self.requests.iter().filter(|request|request.caller==caller&&request.reference==key){request.start.store(2,Ordering::Release);}
   if let Some(claim)=self.inboxes.get(&caller).and_then(|inbox|inbox.queue.try_claim(key).ok().flatten()){drop(claim.commit());}
  }
  self.sweep_lookups(owner,ready);
  self.sweep_watches(owner,ready);
  self.sweep_links(owner,ready);
  let mut keep=Vec::new();
  for mut request in self.requests.drain(..){
   let remote_failure=match &request.work{Work::Remote{options,..}=>options.shared.as_ref().and_then(|budget|budget.failure()).or_else(||options.deadline.filter(|at|Instant::now()>=*at).map(|_|Fault::DeadlineExceeded)),_=>None};
   if !owner.actor_live(request.caller)||request.start.load(Ordering::Acquire)==2{
    if let Work::Local(call)=&mut request.work{if let Some(call)=call.take(){call.cancel();handle.collect(call.report());}}
    if let Some(inbox)=self.inboxes.get_mut(&request.caller){inbox.pending-=1;}continue;
   }
   if request.start.load(Ordering::Acquire)==0{keep.push(request);continue;}
   let mut resources=None;
   let payload=match &mut request.work{
    Work::Local(call)=>{
     let active=call.as_ref().unwrap();
     let received=match active.receiver().try_recv(){Ok(value)=>value,Err(TryRecvError::Empty)=>{keep.push(request);continue;},Err(TryRecvError::Disconnected)=>Err(Fault::Cancelled)};
     resources=active.retain_shared_reply();handle.collect(active.report());active.finish_scope();*call=None;
     received.and_then(|wire|{
      if matches!(&wire,ucell_schema::Value::Bytes(bytes) if bytes.len()>MESSAGE_BYTES){return Err(invalid("reply wire exceeds 1 MiB"));}
      decode_typed(&request.shape,&wire).map_err(|error|invalid(error.0))
     })
    },
    work@Work::Remote{..}=>match remote_failure.map(Err).or_else(||remote::poll(work,self.remote.as_ref(),request.reference,request.handler)){
     Some(value)=>value,None=>{keep.push(request);continue;},
    },
   };
   let payload=match payload{Ok(value)=>ok(value),Err(fault)=>Value::Err(Box::new(Value::Text(format!("{fault:?}"))))};
   let payload=if crate::eval::logical_value_bytes(&payload).is_ok_and(|bytes|bytes<=MESSAGE_BYTES){payload}
    else{Value::Err(Box::new(Value::Text("reply exceeds 1 MiB".into())))};
   if let Some(inbox)=self.inboxes.get_mut(&request.caller){
    inbox.pending-=1;
    let message=Message{actor:request.actor,handler:request.handler,value:payload,arrived:Instant::now(),_bytes:request.bytes.take().unwrap(),_resources:resources};
    // Its slot was reserved at request admission; no other producer can fill it.
    let tracked=message._resources.is_some();
    if inbox.queue.try_send(request.reference,message).is_err(){handle.failure(invalid("reserved Ref reply mailbox slot was lost"));}else if tracked{inbox.resource_keys.insert(request.reference);}
   }
  }self.requests=keep;
  self.inboxes.retain(|caller,_|owner.actor_live(*caller));
  let mut keep=Vec::new();
  for receive in self.receives.drain(..){
   if !receive.effect.is_pending(){continue;}
   let selected=self.inboxes.get(&receive.caller).and_then(|inbox|inbox.queue.try_claim(receive.reference).ok().flatten());
   if let Some(claim)=selected{
    // A zero/expired timeout may only select messages admitted by its cutoff.
    // Polling delay must not make a late reply win an already expired receive.
    if claim.value().arrived>receive.at{
     drop(claim);result(receive.effect,Some(Value::Ok(Box::new(Value::None))),receive.permit,ready);continue;
    }
    if claim.value().actor!=receive.actor||claim.value().handler!=receive.handler{
     receive.effect.fail(invalid("receive reply schema differs; message retained at its original position"));continue;
    }
    let payload=if receive.unwrap{match &claim.value().value{
     Value::Ok(value)=>match value.as_ref(){Value::Some(value)=>value.as_ref(),_=>{receive.effect.fail(invalid("select branch returned no result"));drop(claim.commit());continue;}},
     Value::Err(error)=>{let error=invalid(format!("select branch failed: {error:?}"));drop(claim.commit());receive.effect.fail(error);continue;},
     _=>{receive.effect.fail(invalid("invalid select branch result"));continue;},
    }}else{&claim.value().value};
    match receive.effect.encode_borrowed_result(payload){
     Ok(reply)=>ready.push_back(Ready{reply:Some(reply),_permit:receive.permit,receipt:None,reference:Some(claim),start:None,watch:None,link_exit:None}),
     Err((fault,effect))=>effect.fail(fault),
    }
   }else if Instant::now()>=receive.at{
    if receive.unwrap{receive.effect.fail(Fault::DeadlineExceeded);}else{result(receive.effect,Some(Value::Ok(Box::new(Value::None))),receive.permit,ready);}
   }else{keep.push(receive);}
  }self.receives=keep;
  let mut keep=Vec::new();
  for selected in self.selects.drain(..){
   if !selected.effect.is_pending(){continue;}
   let claim=self.inboxes.get(&selected.caller).and_then(|inbox|inbox.queue.try_claim_select(&selected.keys).ok().flatten());
   let index=claim.as_ref().filter(|claim|claim.value().arrived<=selected.at).and_then(|claim|selected.keys.iter().position(|key|*key==claim.key()));
   drop(claim); // Readiness does not consume or reorder the typed reply.
   if let Some(index)=index{result(selected.effect,Some(ok(Value::U64(index as u64))),selected.permit,ready);}
   else if Instant::now()>=selected.at||selected.shutdown&&owner.shutdown_requested(){result(selected.effect,Some(Value::Ok(Box::new(Value::None))),selected.permit,ready);}
   else{keep.push(selected);}
  }self.selects=keep;

 }
}
impl Drop for State{fn drop(&mut self){for select in self.selects.drain(..){select.effect.cancel_wait();}for receive in self.receives.drain(..){receive.effect.cancel_wait();}for lookup in self.lookups.drain(..){lookup.effect.cancel_wait();}if let Some(node)=&self.remote{self.links.retire_exports(node);}}}
