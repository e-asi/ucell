//! Opaque, observer-owned monitor handles and cancellation-safe DOWN waits.
use super::*;
use ucell_distributed::node::NodeName;
#[derive(Clone,Copy,PartialEq,Eq)]
enum Target{Node,Remote(u128)}
struct Publication{effect:Option<Effect>,permit:Option<Permit>,receipt:Option<StartReceipt>}
impl Drop for Publication{fn drop(&mut self){if let Some(effect)=&self.effect{effect.cancel_wait();}}}
struct Entry{caller:u64,target:Target,monitor:rpc::Monitor,start:Arc<AtomicU8>,waiting:Arc<AtomicBool>,publication:Option<Publication>}
struct WaitGuard(Arc<AtomicBool>);
impl Drop for WaitGuard{fn drop(&mut self){self.0.store(false,Ordering::Release);}}
struct Waiting{caller:u64,id:u64,target:Target,at:Instant,effect:Effect,permit:Permit,_guard:WaitGuard}
pub(super) struct State{next:u64,entries:BTreeMap<u64,Entry>,waiting:Vec<Waiting>}
impl Default for State{fn default()->Self{Self{next:1,entries:BTreeMap::new(),waiting:vec![]}}}
impl Drop for State{fn drop(&mut self){for waiting in self.waiting.drain(..){waiting.effect.cancel_wait();}}}
pub(crate) struct Receipt{claim:Option<rpc::MonitorClaim>,_guard:WaitGuard}
impl Receipt{pub(crate) fn commit(mut self){self.claim.take().unwrap().commit();}}
fn carrier(owner:&Owner,value:&Value)->Result<u64,Fault>{
 let Value::Record(parts)=value else{return Err(invalid("monitor carrier is missing"))};
 let [Value::U64(domain),Value::U64(id)]=parts.as_slice() else{return Err(invalid("invalid monitor carrier"))};
 if *domain!=owner.domain(){return Err(invalid("monitor belongs to another runtime"));}Ok(*id)
}
fn event_value(event:&rpc::MonitorEvent,target:Target)->Value{
 let mut fields=vec![Value::Text(event.peer.name.to_string()),Value::U64(event.connection_id),Value::U64(event.peer.incarnation)];
 if target!=Target::Node{
  let actor=event.target.expect("remote monitor target");
  fields.extend([Value::U64(actor.slot),Value::U64(actor.generation),Value::Text(event.address_kind.into()),Value::Text(event.reason.kind().into())]);
 }
 fields.push(Value::Text(event.reason.name().into()));Value::Record(fields)
}
impl super::State{
 #[allow(clippy::result_large_err)]
 pub(super) fn watch_route(&mut self,owner:&Owner,catalog:&Catalog,job:Job,operation:&Operation,ready:&mut VecDeque<Ready>)->Result<(),(Fault,Effect)>{
  let fail=|fault,job:Job|Err((fault,job.effect));
  let Some(remote)=self.remote.clone() else{return fail(invalid("remote node is disabled"),job)};
  let node=matches!(operation.kind,Kind::MonitorNode|Kind::NodeDown|Kind::DemonitorNode);
  let target=if node{Target::Node}else{Target::Remote(catalog.plans[&operation.actor].contract().actor_type_id)};
  let args=job.effect.request().arguments.as_slice();
  if matches!(operation.kind,Kind::MonitorNode|Kind::MonitorRemote){
   if self.watches.entries.len()>=1024||self.watches.entries.values().filter(|entry|entry.caller==job.caller).count()>=64||self.watches.next==u64::MAX{
    return fail(invalid("monitor capacity reached"),job);
   }
   let monitor=if node{
    let [Value::Text(name)]=args else{return fail(invalid("monitor_node expects a node name String"),job)};
    let name=match NodeName::parse(name){Ok(name)=>name,Err(_)=>return fail(invalid("invalid monitored node name"),job)};
    remote.monitor_node(&name)
   }else{
    let id=match carrier(owner,&args[0]){Ok(id)=>id,Err(fault)=>return fail(fault,job)};
    let Some(binding)=self.imports.get(&id) else{return fail(invalid("stale RemoteRef"),job)};
    let contract=catalog.plans[&operation.actor].contract();
    if binding.actor_type!=contract.actor_type_id||binding.version!=contract.version||binding.directory!=contract.directory_hash{return fail(invalid("remote monitor contract mismatch"),job);}
    let remaining=job.effect.deadline().map_or(Duration::from_secs(30),|at|at.saturating_duration_since(Instant::now())).min(Duration::from_secs(60));
    if remaining<Duration::from_millis(1){return fail(Fault::DeadlineExceeded,job);}
    remote.monitor_remote(binding,remaining)
   };
   let monitor=match monitor{Ok(monitor)=>monitor,Err(error)=>return fail(invalid(error.to_string()),job)};
   let id=self.watches.next;self.watches.next+=1;
   let start=Arc::new(AtomicU8::new(0));let receipt=StartReceipt{state:Arc::clone(&start),committed:false};
   let mut entry=Entry{caller:job.caller,target,monitor,start,waiting:Arc::new(AtomicBool::new(false)),publication:None};
   if !node{
    // Publish only after ACK or a terminal setup result. Subsequent source
    // calls cannot race ahead of installation at the remote export.
    entry.publication=Some(Publication{effect:Some(job.effect),permit:Some(job.permit),receipt:Some(receipt)});
    self.watches.entries.insert(id,entry);return Ok(());
   }
   self.watches.entries.insert(id,entry);
   let value=Value::Record(vec![Value::U64(owner.domain()),Value::U64(id)]);
   match job.effect.encode_result(Some(value)){
    Ok(reply)=>ready.push_back(Ready{reply:Some(reply),_permit:job.permit,receipt:None,reference:None,start:Some(receipt),watch:None,link_exit:None}),
    Err((fault,effect,_))=>{effect.fail(fault);drop(receipt);}
   }return Ok(());
  }
  let id=match carrier(owner,&args[0]){Ok(id)=>id,Err(fault)=>return fail(fault,job)};
  let Some(entry)=self.watches.entries.get(&id) else{
   if matches!(operation.kind,Kind::DemonitorNode|Kind::DemonitorRemote){result(job.effect,Some(Value::Bool(false)),job.permit,ready);return Ok(());}
   return fail(invalid("unknown or consumed monitor"),job);
  };
  if entry.caller!=job.caller||entry.target!=target{return fail(invalid("monitor belongs to another Actor or target type"),job);}
  if entry.waiting.load(Ordering::Acquire){return fail(invalid("monitor already has a DOWN waiter"),job);}
  if matches!(operation.kind,Kind::DemonitorNode|Kind::DemonitorRemote){
   self.watches.entries.remove(&id);result(job.effect,Some(Value::Bool(true)),job.permit,ready);return Ok(());
  }
  let Value::U64(timeout)=args[1] else{return fail(invalid("DOWN timeout requires u64 milliseconds"),job)};
  if timeout>86_400_000{return fail(invalid("DOWN timeout exceeds 24 hours"),job);}
  let Some(at)=Instant::now().checked_add(Duration::from_millis(timeout)) else{return fail(invalid("DOWN timeout overflow"),job)};
  entry.waiting.store(true,Ordering::Release);let guard=WaitGuard(Arc::clone(&entry.waiting));
  self.watches.waiting.push(Waiting{caller:job.caller,id,target,at,effect:job.effect,permit:job.permit,_guard:guard});Ok(())
 }
 pub(super) fn sweep_watches(&mut self,owner:&Owner,ready:&mut VecDeque<Ready>){
  self.watches.entries.retain(|_,entry|owner.actor_live(entry.caller)&&entry.start.load(Ordering::Acquire)!=2&&!entry.monitor.consumed()
   &&entry.publication.as_ref().is_none_or(|publication|publication.effect.as_ref().is_some_and(Effect::is_pending)));
  for(id,entry) in &mut self.watches.entries{
   if entry.publication.is_some()&&entry.monitor.initialized(){
    let mut publication=entry.publication.take().unwrap();
    let effect=publication.effect.take().unwrap();let permit=publication.permit.take().unwrap();let receipt=publication.receipt.take().unwrap();
    let value=Value::Record(vec![Value::U64(owner.domain()),Value::U64(*id)]);
    match effect.encode_result(Some(value)){
     Ok(reply)=>ready.push_back(Ready{reply:Some(reply),_permit:permit,receipt:None,reference:None,start:Some(receipt),watch:None,link_exit:None}),
     Err((fault,effect,_))=>{effect.fail(fault);drop(receipt);}
    }
   }
  }
  let mut keep=Vec::new();
  for waiting in self.watches.waiting.drain(..){
   if !owner.actor_live(waiting.caller){waiting.effect.cancel_wait();continue;}
   if !waiting.effect.is_pending(){continue;}
   let Some(entry)=self.watches.entries.get(&waiting.id) else{waiting.effect.fail(invalid("monitor owner ended or monitor was consumed"));continue};
   let claim=match entry.monitor.try_claim(){Ok(claim)=>claim,Err(error)=>{waiting.effect.fail(invalid(error.to_string()));continue}};
   if let Some(claim)=claim{
    if claim.event().arrived>waiting.at{
     drop(claim);result(waiting.effect,Some(Value::None),waiting.permit,ready);continue;
    }
    let value=Value::Some(Box::new(event_value(claim.event(),waiting.target)));
    let receipt=Receipt{claim:Some(claim),_guard:waiting._guard};
    match waiting.effect.encode_result(Some(value)){
     Ok(reply)=>ready.push_back(Ready{reply:Some(reply),_permit:waiting.permit,receipt:None,reference:None,start:None,watch:Some(receipt),link_exit:None}),
     Err((fault,effect,_))=>effect.fail(fault),
    }
   }else if Instant::now()>=waiting.at{result(waiting.effect,Some(Value::None),waiting.permit,ready);}
   else{keep.push(waiting);}
  }self.watches.waiting=keep;
 }
}
