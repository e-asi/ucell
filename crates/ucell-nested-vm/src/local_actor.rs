//! Local Actor operation control plane. No scheduler worker waits for another
//! mailbox or reply. References fence the service domain and Actor type;
//! monotonically allocated slots are never reused. Replies retain custody
//! through registry backpressure without repeating admission or execution.
use std::collections::{BTreeMap,HashMap,VecDeque};
use std::sync::{Arc,Weak,Mutex,mpsc::{self,SyncSender,TrySendError,TryRecvError}};
use std::sync::atomic::{AtomicBool,AtomicUsize,Ordering};
use std::thread::{self,JoinHandle};
use std::time::{Duration,Instant};
use ucell_code_lifetime::CodeImage;
use ucellc_actor::{local_actor::{Prepared,Operation,Kind},nested_contract::decode_typed};
use ucellc_mir::sum_layout::{Value,ValueShape};
use crate::{Fault,async_actor::{Plan,CallReport},scheduled_actor::{Owner,Call,Effect,Reply,RestartPolicy,RestartStrategy},wait_registry::WaitError};
#[path="ref_actor.rs"]
mod references;
const CAPACITY:usize=128;
fn invalid(message:impl Into<String>)->Fault{Fault::InvalidValue(message.into())}
struct Resolved{operation:Operation,arguments:Vec<ValueShape>,result:Option<ValueShape>}
pub struct Catalog{plans:BTreeMap<String,Arc<Plan>>,operations:BTreeMap<String,Resolved>,image:Arc<CodeImage>}
impl Catalog{
 pub fn with_native(&self,registry:&crate::native_segments::Registry)->Result<Self,String>{
  let plans=self.plans.iter().map(|(name,plan)|Ok((name.clone(),Arc::new(plan.with_native(registry)?)))).collect::<Result<_,String>>()?;
  Ok(Self{plans,operations:self.operations.iter().map(|(name,r)|(name.clone(),Resolved{operation:r.operation.clone(),arguments:r.arguments.clone(),result:r.result.clone()})).collect(),image:Arc::clone(&self.image)})
 }
 pub fn require_additive(&self,next:&Self)->Result<(),Fault>{
  for(name,old)in &self.plans{let new=next.plans.get(name).ok_or_else(||invalid("group upgrade removed an Actor type"))?;old.contract().require_additive(new.contract()).map_err(|error|invalid(error.0))?;}
  for(name,old)in &self.operations{
   let new=next.operations.get(name).ok_or_else(||invalid("group upgrade removed an Actor operation"))?;
   if old.arguments!=new.arguments||old.result!=new.result||old.operation.actor!=new.operation.actor||old.operation.handler!=new.operation.handler||old.operation.kind!=new.operation.kind{return Err(invalid("group upgrade changed an Actor operation signature"));}
  }Ok(())
 }
 pub(crate) fn image(&self)->Arc<CodeImage>{Arc::clone(&self.image)}
 pub fn compile(source:&Prepared,image:Arc<CodeImage>)->Result<Self,Fault>{
  let plans=source.actors().iter().map(|name|Plan::compile(source.program(),name,image.state_schema)
   .map(|plan|(name.clone(),Arc::new(plan))).map_err(|fault|match fault{Fault::InvalidPlan(message)=>Fault::InvalidPlan(format!("Actor {name}: {message}")),other=>other})).collect::<Result<BTreeMap<_,_>,_>>()?;
  let mut operations=BTreeMap::new();
  for (name,operation) in source.operations(){
   let function=source.program().items.iter().find_map(|item|match item{
    ucellc_parser::Item::Function(function) if &function.name==name=>Some(function),_=>None,
   }).ok_or_else(||invalid("local Actor operation signature missing"))?;
   let shape=|ty:&ucellc_parser::Type|ValueShape::parse_with_defs(ty,&source.program().types).map_err(|e|invalid(e.0));
   operations.insert(name.clone(),Resolved{operation:operation.clone(),arguments:function.params.iter().map(|p|shape(&p.ty)).collect::<Result<_,_>>()?,
    result:function.output.as_ref().map(shape).transpose()?});
  }
  Ok(Self{plans,operations,image})
 }
 pub fn plans(&self)->&BTreeMap<String,Arc<Plan>>{&self.plans}
}
#[derive(Clone,Debug)]
pub struct Stats{pub inflight:usize,pub failures:usize,pub first_failure:Option<Fault>}
struct Shared{sender:Mutex<Option<SyncSender<Command>>>,closed:AtomicBool,inflight:AtomicUsize,wake_pending:AtomicBool,
 failures:AtomicUsize,first_failure:Mutex<Option<Fault>>,report:Mutex<CallReport>,catalog:Mutex<Arc<Catalog>>}
struct Lease(Arc<Shared>);
impl Drop for Lease{fn drop(&mut self){self.0.inflight.fetch_sub(1,Ordering::AcqRel);}}
#[derive(Clone)]
struct Permit{_lease:Arc<Lease>}
struct Job{caller:u64,effect:Effect,permit:Permit}
enum Command{Job(Job),Wake,AttachNode(ucell_distributed::rpc::Handle,Option<Arc<crate::scheduled_actor::ScheduledActor>>,SyncSender<Result<(),Fault>>),BindExport(ucell_distributed::RemoteActor,Arc<crate::scheduled_actor::ScheduledActor>,SyncSender<Result<(),Fault>>)}
#[derive(Clone)]
pub(crate) struct Handle{shared:Arc<Shared>}
impl Handle{
 pub(crate) fn catalog_lock(&self)->std::sync::MutexGuard<'_,Arc<Catalog>>{crate::lock(&self.shared.catalog)}
 pub(crate) fn quiescent(&self)->bool{!self.shared.closed.load(Ordering::Acquire)&&self.shared.inflight.load(Ordering::Acquire)==0}
 pub(crate) fn with_catalog_update<T>(&self,expected:&Arc<Catalog>,next:Arc<Catalog>,apply:impl FnOnce()->Result<T,Fault>)->Result<T,Fault>{
  let mut current=crate::lock(&self.shared.catalog);
  if self.shared.closed.load(Ordering::Acquire)||self.shared.inflight.load(Ordering::Acquire)!=0||!Arc::ptr_eq(&current,expected){return Err(invalid("Actor catalog changed or still has inflight work"));}
  let result=apply()?;*current=next;Ok(result)
 }
 #[allow(clippy::result_large_err)] // Return the original one-shot effect without allocating on backpressure.
 pub(crate) fn try_submit(&self,caller:u64,effect:Effect)->Result<(),(Fault,Effect)>{
  if self.shared.inflight.fetch_update(Ordering::AcqRel,Ordering::Acquire,|count|count.checked_add(1).filter(|count|*count<=CAPACITY)).is_err(){
   return Err((invalid("local Actor operation capacity reached"),effect));
  }
  let job=Job{caller,effect,permit:Permit{_lease:Arc::new(Lease(Arc::clone(&self.shared)))}};
  let result={let sender=crate::lock(&self.shared.sender);match sender.as_ref(){Some(sender)=>sender.try_send(Command::Job(job)),None=>Err(TrySendError::Disconnected(Command::Job(job)))}};
  match result{Ok(())=>Ok(()),Err(TrySendError::Full(Command::Job(job)))|Err(TrySendError::Disconnected(Command::Job(job)))=>{
   let Job{effect,permit,..}=job;drop(permit);Err((invalid("local Actor driver closed or full"),effect))
  },Err(_)=>unreachable!("submitted a Job command")}
 }
 fn wake(&self){
  if self.shared.wake_pending.swap(true,Ordering::AcqRel){return;}
  let sent=crate::lock(&self.shared.sender).as_ref().is_some_and(|sender|sender.try_send(Command::Wake).is_ok());
  if !sent{self.shared.wake_pending.store(false,Ordering::Release);}
 }
 pub(crate) fn attach_node(&self,node:ucell_distributed::rpc::Handle,root:Option<Arc<crate::scheduled_actor::ScheduledActor>>)->Result<(),Fault>{
  let (sender,receiver)=mpsc::sync_channel(1);
  {
   let queue=crate::lock(&self.shared.sender);
   let queue=queue.as_ref().ok_or_else(||invalid("local Actor driver is closed"))?;
   queue.try_send(Command::AttachNode(node,root,sender)).map_err(|_|invalid("node attachment control queue is full"))?;
  }
  receiver.recv_timeout(Duration::from_secs(1)).map_err(|_|invalid("node attachment was not acknowledged"))?
 }
 pub(crate) fn bind_export(&self,address:ucell_distributed::RemoteActor,root:Arc<crate::scheduled_actor::ScheduledActor>)->Result<(),Fault>{
  let(sender,receiver)=mpsc::sync_channel(1);
  crate::lock(&self.shared.sender).as_ref().ok_or_else(||invalid("local Actor driver is closed"))?
   .try_send(Command::BindExport(address,root,sender)).map_err(|_|invalid("export binding queue is full"))?;
  receiver.recv_timeout(Duration::from_secs(1)).map_err(|_|invalid("export binding was not acknowledged"))?
 }
 fn bind_node_handle(&self,node:ucell_distributed::rpc::Handle)->ucell_distributed::rpc::Handle{
  let weak=Arc::downgrade(&self.shared);
  node.with_completion_waker(Arc::new(move||{if let Some(shared)=weak.upgrade(){Handle{shared}.wake();}}))
 }
 pub(crate) fn stats(&self)->Stats{Stats{inflight:self.shared.inflight.load(Ordering::Acquire),failures:self.shared.failures.load(Ordering::Acquire),first_failure:crate::lock(&self.shared.first_failure).clone()}}
 pub(crate) fn collect(&self,report:CallReport){
  let mut aggregate=crate::lock(&self.shared.report);
  aggregate.output.extend_from_slice(&report.output);
  aggregate.stats.fuel_used=aggregate.stats.fuel_used.saturating_add(report.stats.fuel_used);
  aggregate.stats.steps=aggregate.stats.steps.saturating_add(report.stats.steps);
  aggregate.stats.max_depth=aggregate.stats.max_depth.max(report.stats.max_depth);
  aggregate.stats.peak_memory_bytes=aggregate.stats.peak_memory_bytes.max(report.stats.peak_memory_bytes);
 }
 pub(crate) fn report(&self)->CallReport{crate::lock(&self.shared.report).clone()}
 pub(crate) fn take_report_when_idle(&self)->Result<(CallReport,Stats),Fault>{
  if self.shared.inflight.load(Ordering::Acquire)!=0{return Err(invalid("local Actor driver still has pending work"));}
  let stats=self.stats();let report=std::mem::take(&mut *crate::lock(&self.shared.report));
  self.shared.failures.store(0,Ordering::Release);*crate::lock(&self.shared.first_failure)=None;Ok((report,stats))
 }
 fn failure(&self,fault:Fault){
  self.shared.failures.fetch_add(1,Ordering::AcqRel);let mut first=crate::lock(&self.shared.first_failure);if first.is_none(){*first=Some(fault);}
 }
 fn close(&self){self.shared.closed.store(true,Ordering::Release);crate::lock(&self.shared.sender).take();}
}
pub(crate) struct Driver{handle:Handle,thread:Option<JoinHandle<()>>}
impl Driver{
 pub(crate) fn start(owner:Weak<Owner>,catalog:Arc<Catalog>,mailbox:usize,node:Option<ucell_distributed::rpc_node::Node>)->std::io::Result<Self>{
  let (sender,receiver)=mpsc::sync_channel(CAPACITY+1);
  let handle=Handle{shared:Arc::new(Shared{sender:Mutex::new(Some(sender)),closed:AtomicBool::new(false),inflight:AtomicUsize::new(0),wake_pending:AtomicBool::new(false),
   failures:AtomicUsize::new(0),first_failure:Mutex::new(None),report:Mutex::new(CallReport::default()),catalog:Mutex::new(catalog)})};
  let worker=handle.clone();let thread=thread::Builder::new().name("ucell-local-actors".into()).spawn(move||run(owner,mailbox,worker,receiver,node))?;
  Ok(Self{handle,thread:Some(thread)})
 }
 pub(crate) fn handle(&self)->Handle{self.handle.clone()}
}
impl Drop for Driver{
 fn drop(&mut self){
  self.handle.close();
  if let Some(thread)=self.thread.take(){if thread.thread().id()!=thread::current().id(){let _=thread.join();}}
 }
}
struct Pending{caller:u64,call:Call,effect:Option<Effect>,shape:Option<ValueShape>,permit:Permit}
struct DownWait{caller:u64,monitor:u64,actor_type:u128,effect:Effect,permit:Permit}
struct ExitWait{caller:u64,effect:Effect,permit:Permit}
struct ChildWait{caller:u64,child:u64,actor_type:u128,effect:Effect,permit:Permit,at:Instant,restart:bool}
#[derive(Clone,Copy)]
enum Receipt{Down{observer:u64,monitor:u64,actor_type:u128},Exit{observer:u64,serial:u64}}
struct EventReceipt{owner:Weak<Owner>,item:Receipt,committed:bool}
impl EventReceipt{
 fn commit(mut self){if let Some(owner)=self.owner.upgrade(){match self.item{
  Receipt::Down{observer,monitor,actor_type}=>owner.complete_down(observer,monitor,actor_type),Receipt::Exit{observer,serial}=>owner.complete_exit(observer,serial),
 }}self.committed=true;}
}
impl Drop for EventReceipt{fn drop(&mut self){if !self.committed{if let Some(owner)=self.owner.upgrade(){match self.item{
 Receipt::Down{observer,monitor,actor_type}=>owner.release_down(observer,monitor,actor_type),Receipt::Exit{observer,..}=>owner.release_exit(observer),
}}}}}
struct Ready{reply:Option<Reply>,_permit:Permit,receipt:Option<EventReceipt>,reference:Option<ucell_mailbox::ReceiveClaim<references::Message,ucell_mailbox::Reference>>,start:Option<references::StartReceipt>,watch:Option<references::WatchReceipt>,link_exit:Option<references::LinkReceipt>}
impl Drop for Ready{fn drop(&mut self){if let Some(reply)=&self.reply{reply.cancel_wait();}}}
fn result(effect:Effect,reply:Option<Value>,permit:Permit,ready:&mut VecDeque<Ready>){
 match effect.encode_result(reply){Ok(reply)=>ready.push_back(Ready{reply:Some(reply),_permit:permit,receipt:None,reference:None,start:None,watch:None,link_exit:None}),Err((fault,effect,_))=>effect.fail(fault)}
}
fn cycle(edges:&HashMap<u64,u64>,caller:u64,target:u64)->bool{
 let mut cursor=target;
 for _ in 0..=CAPACITY{if cursor==caller{return true;}let Some(next)=edges.get(&cursor) else{return false;};cursor= *next;}
 true
}
fn sweep(pending:&mut Vec<Pending>,edges:&mut HashMap<u64,u64>,ready:&mut VecDeque<Ready>,handle:&Handle){
 let mut keep=Vec::new();
 for mut entry in pending.drain(..){
  if entry.effect.as_ref().is_some_and(|effect|!effect.is_pending()){
   entry.call.cancel();handle.collect(entry.call.report());edges.remove(&entry.caller);continue;
  }
  let received=match entry.call.receiver().try_recv(){Ok(reply)=>reply,Err(TryRecvError::Empty)=>{keep.push(entry);continue;},Err(TryRecvError::Disconnected)=>Err(Fault::Cancelled)};
  handle.collect(entry.call.report());
  if entry.effect.is_some(){edges.remove(&entry.caller);}
  match received{
   Ok(wire)=>if let Some(effect)=entry.effect.take(){
    let reply=entry.shape.as_ref().map(|shape|decode_typed(shape,&wire).map_err(|e|invalid(e.0))).transpose();
    match reply{Ok(reply)=>result(effect,reply,entry.permit,ready),Err(fault)=>{handle.failure(fault.clone());effect.fail(fault);}}
   },
   Err(fault)=>{
    if !entry.call.failure_isolated(){handle.failure(fault.clone());}
    if let Some(effect)=entry.effect.take(){effect.fail(fault);}
   },
  }
 }
 *pending=keep;
}
fn sweep_down(owner:&Owner,weak:&Weak<Owner>,waiting:&mut Vec<DownWait>,edges:&mut HashMap<u64,u64>,ready:&mut VecDeque<Ready>){
 let mut keep=Vec::new();
 for entry in waiting.drain(..){
  if !entry.effect.is_pending(){owner.release_down(entry.caller,entry.monitor,entry.actor_type);edges.remove(&entry.caller);continue;}
  match owner.poll_down(entry.caller,entry.monitor,entry.actor_type){
   Ok(Some(reason))=>{
    edges.remove(&entry.caller);
    let receipt=EventReceipt{owner:weak.clone(),item:Receipt::Down{observer:entry.caller,monitor:entry.monitor,actor_type:entry.actor_type},committed:false};
    match entry.effect.encode_result(Some(reason.value())){
     Ok(reply)=>ready.push_back(Ready{reply:Some(reply),_permit:entry.permit,receipt:Some(receipt),reference:None,start:None,watch:None,link_exit:None}),Err((fault,effect,_))=>effect.fail(fault),
    }
   },
   Ok(None)=>keep.push(entry),Err(fault)=>{edges.remove(&entry.caller);entry.effect.fail(fault);},
  }
 }
 *waiting=keep;
}
fn sweep_exit(owner:&Owner,weak:&Weak<Owner>,waiting:&mut Vec<ExitWait>,ready:&mut VecDeque<Ready>){
 let mut keep=Vec::new();for entry in waiting.drain(..){
  if !entry.effect.is_pending(){owner.release_exit(entry.caller);continue;}
  match owner.poll_exit(entry.caller){
   Ok(Some(signal))=>{
    let receipt=EventReceipt{owner:weak.clone(),item:Receipt::Exit{observer:entry.caller,serial:signal.serial},committed:false};
    match entry.effect.encode_result(Some(signal.value())){
     Ok(reply)=>ready.push_back(Ready{reply:Some(reply),_permit:entry.permit,receipt:Some(receipt),reference:None,start:None,watch:None,link_exit:None}),Err((fault,effect,_))=>effect.fail(fault),
    }
   },Ok(None)=>keep.push(entry),Err(fault)=>{owner.release_exit(entry.caller);entry.effect.fail(fault);},
  }
 }*waiting=keep;
}
#[allow(clippy::result_large_err)] // Return the original linear capability on rejection.
fn sweep_children(owner:&Owner,waiting:&mut Vec<ChildWait>,ready:&mut VecDeque<Ready>){
 let mut keep=Vec::new();for entry in waiting.drain(..){
  if !entry.effect.is_pending(){continue;}
  match owner.poll_child_ready(entry.caller,entry.child,entry.actor_type){
   Ok(Ok(Some(id)))=>{let value=Value::Record(vec![Value::U64(owner.domain()),Value::U64(id)]);
    let value=if entry.restart{value}else{Value::Ok(Box::new(Value::Some(Box::new(value))))};result(entry.effect,Some(value),entry.permit,ready);
   },
   Ok(Err(message))=>if entry.restart{entry.effect.fail(invalid(message));}else{result(entry.effect,Some(Value::Err(Box::new(Value::Text(message)))),entry.permit,ready);},
   Ok(Ok(None)) if Instant::now()>=entry.at=>if entry.restart{entry.effect.fail(Fault::DeadlineExceeded);}else{result(entry.effect,Some(Value::Ok(Box::new(Value::None))),entry.permit,ready);},
   Ok(Ok(None))=>keep.push(entry),Err(fault)=>entry.effect.fail(fault),
  }
 }*waiting=keep;
}
fn route(owner:&Owner,catalog:&Catalog,mailbox:usize,mut job:Job,pending:&mut Vec<Pending>,waiting:&mut Vec<DownWait>,signals:&mut Vec<ExitWait>,children:&mut Vec<ChildWait>,edges:&mut HashMap<u64,u64>,ready:&mut VecDeque<Ready>,references:&mut references::State)->Result<(),(Fault,Effect)>{
 let operation=match catalog.operations.get(&job.effect.request().callee){Some(operation)=>operation,None=>return Err((invalid("unknown local Actor operation"),job.effect))};
 if operation.result!=job.effect.request().result_shape||operation.arguments.len()!=job.effect.request().arguments.len(){return Err((invalid("local Actor operation signature mismatch"),job.effect));}
 for (shape,value) in operation.arguments.iter().zip(&job.effect.request().arguments){if let Err(error)=shape.validate_value(value){return Err((invalid(error.0),job.effect));}}
 if !job.effect.begin_submission(){return Ok(());}
 let operation=&operation.operation;
 if ucellc_actor::local_actor::is_remote_operation(operation.kind)||matches!(operation.kind,Kind::MakeRef|Kind::RefEqual|Kind::Request|Kind::TryRequest|Kind::Receive|Kind::ReceiveValue|Kind::WaitAny|Kind::WaitAnyShutdown|Kind::CancelRequest|Kind::Post){return references.route(owner,catalog,job,operation,ready);}
 let plan=&catalog.plans[&operation.actor];
 if operation.kind==Kind::SupervisionDrain{
  if let Err(fault)=owner.validate_actor(job.caller,plan.contract().actor_type_id){return Err((fault,job.effect));}
  return match owner.drain_supervision(job.caller){Ok(changed)=>{result(job.effect,Some(Value::Bool(changed)),job.permit,ready);Ok(())},Err(fault)=>Err((fault,job.effect))};
 }
 if operation.kind==Kind::SupervisionBackoff{
  if let Err(fault)=owner.validate_actor(job.caller,plan.contract().actor_type_id){return Err((fault,job.effect));}
  let [Value::U64(initial),Value::U64(max),Value::U64(jitter),Value::U64(reset)]=job.effect.request().arguments.as_slice() else{return Err((invalid("invalid backoff arguments"),job.effect));};
  if let Err(fault)=owner.configure_backoff(job.caller,*initial,*max,*jitter,*reset){return Err((fault,job.effect));}
  result(job.effect,None,job.permit,ready);return Ok(());
 }
 if operation.kind==Kind::SupervisionInfo{
  if let Err(fault)=owner.validate_actor(job.caller,plan.contract().actor_type_id){return Err((fault,job.effect));}
  return match owner.supervision_info(job.caller){Ok(info)=>{result(job.effect,Some(info),job.permit,ready);Ok(())},Err(fault)=>Err((fault,job.effect))};
 }
 if operation.kind==Kind::Supervision{
  if let Err(fault)=owner.validate_actor(job.caller,plan.contract().actor_type_id){return Err((fault,job.effect));}
  let [Value::Text(strategy),Value::U64(limit),Value::U64(window)]=job.effect.request().arguments.as_slice() else{return Err((invalid("invalid supervision group arguments"),job.effect));};
  let strategy=match RestartStrategy::parse(strategy){Ok(strategy)=>strategy,Err(fault)=>return Err((fault,job.effect))};
  if let Err(fault)=owner.configure_supervision(job.caller,strategy,*limit,*window){return Err((fault,job.effect));}
  result(job.effect,None,job.permit,ready);return Ok(());
 }
 if operation.kind==Kind::SelfRef{
  if let Err(fault)=owner.validate_actor(job.caller,plan.contract().actor_type_id){return Err((fault,job.effect));}
  result(job.effect,Some(Value::Record(vec![Value::U64(owner.domain()),Value::U64(job.caller)])),job.permit,ready);return Ok(());
 }
 if matches!(operation.kind,Kind::TrapExit|Kind::ReceiveExit){
  if let Err(fault)=owner.validate_actor(job.caller,plan.contract().actor_type_id){return Err((fault,job.effect));}
  if operation.kind==Kind::ReceiveExit{
   if let Err(fault)=owner.claim_exit(job.caller){return Err((fault,job.effect));}
   signals.push(ExitWait{caller:job.caller,effect:job.effect,permit:job.permit});return Ok(());
  }
  let [Value::Bool(enabled)]=job.effect.request().arguments.as_slice() else{return Err((invalid("trap_exit expects bool"),job.effect));};
  return match owner.trap_exit(job.caller,*enabled){Ok(old)=>{result(job.effect,Some(Value::Bool(old)),job.permit,ready);Ok(())},Err(fault)=>Err((fault,job.effect))};
 }
 if matches!(operation.kind,Kind::Spawn|Kind::SpawnScoped){
  let spawned=if operation.kind==Kind::SpawnScoped{owner.spawn_scoped(job.caller,job.effect.task_scope(),Arc::clone(plan),Arc::clone(&catalog.image),mailbox)}else{owner.spawn_managed(Arc::clone(plan),Arc::clone(&catalog.image),mailbox,true,false)};
  return match spawned{
   Ok(actor)=>{if plan.is_shared_cell(){job.effect.retain_shared_cell(actor.id());}result(job.effect,Some(Value::Record(vec![Value::U64(owner.domain()),Value::U64(actor.id())])),job.permit,ready);Ok(())},
   Err(error)=>Err((invalid(format!("Actor spawn admission: {error:?}")),job.effect)),
  };
 }
 if operation.kind==Kind::SuperviseStart{
  let arguments=job.effect.take_arguments();let [Value::Text(policy),Value::U64(limit),Value::U64(window),Value::U64(timeout),..]=arguments.as_slice() else{return Err((invalid("invalid startup supervision arguments"),job.effect));};
  let policy=match RestartPolicy::parse(policy){Ok(policy)=>policy,Err(fault)=>return Err((fault,job.effect))};
  let start=owner.supervise_start(job.caller,Arc::clone(plan),Arc::clone(&catalog.image),mailbox,policy,*limit,*window,operation.handler.unwrap(),arguments[4..].to_vec(),*timeout,job.effect.execution_options());
  return match start{Ok(id)=>{result(job.effect,Some(Value::Record(vec![Value::U64(owner.domain()),Value::U64(id)])),job.permit,ready);Ok(())},Err(fault)=>Err((fault,job.effect))};
 }
 if operation.kind==Kind::Supervise{
  let [Value::Text(policy),Value::U64(limit),Value::U64(window)]=job.effect.request().arguments.as_slice() else{return Err((invalid("invalid supervision arguments"),job.effect));};
  let policy=match RestartPolicy::parse(policy){Ok(policy)=>policy,Err(fault)=>return Err((fault,job.effect))};
  return match owner.supervise(job.caller,Arc::clone(plan),Arc::clone(&catalog.image),mailbox,policy,*limit,*window,job.effect.execution_options()){
   Ok(id)=>{result(job.effect,Some(Value::Record(vec![Value::U64(owner.domain()),Value::U64(id)])),job.permit,ready);Ok(())},
   Err(fault)=>Err((fault,job.effect)),
  };
 }
 if operation.kind==Kind::Whereis{
  let [Value::Text(name)]=job.effect.request().arguments.as_slice() else{return Err((invalid("whereis expects name String"),job.effect));};
  return match owner.whereis(plan.contract().actor_type_id,name){
   Ok(slot)=>{let value=slot.map_or(Value::None,|slot|Value::Some(Box::new(Value::Record(vec![Value::U64(owner.domain()),Value::U64(slot)]))));result(job.effect,Some(value),job.permit,ready);Ok(())},
   Err(fault)=>Err((fault,job.effect)),
  };
 }
 let mut arguments=job.effect.take_arguments().into_iter();
 let Some(Value::Record(reference))=arguments.next() else{return Err((invalid("ActorRef carrier missing"),job.effect));};
 let [Value::U64(domain),Value::U64(slot)]=reference.as_slice() else{return Err((invalid("invalid ActorRef carrier"),job.effect));};
 if *domain!=owner.domain(){return Err((invalid("ActorRef belongs to a different runtime"),job.effect));}
 let actor_type=plan.contract().actor_type_id;
 match operation.kind{
  Kind::AdoptScoped=>{
   let source=match owner.scoped_source(job.caller,&job.effect.task_scope(),*slot,actor_type){Ok(source)=>source,Err(fault)=>return Err((fault,job.effect))};
   if let Some(io)=owner.io_handle(){return io.try_adopt(job.effect,Arc::downgrade(&source));}
   result(job.effect,None,job.permit,ready);return Ok(());
  },
  Kind::ControllingProcess=>{
   let Some(Value::U64(socket))=arguments.next()else{return Err((invalid("socket handle missing"),job.effect));};
   let target=match owner.remote_link_actor(*slot){Ok(target)if target.actor_type==actor_type=>target,_=>{
    result(job.effect,Some(Value::Err(Box::new(Value::Text("socket target Actor is closed or has a different type".into())))),job.permit,ready);return Ok(());
   }};
   let io=match owner.io_handle(){
    Some(io)=>io,None=>return Err((invalid("socket transfer requires standard I/O"),job.effect)),
   };
   return io.try_transfer(job.effect,socket,Arc::downgrade(&target)).map_err(|(fault,effect)|(fault,effect));
  },
  Kind::Register|Kind::Unregister=>{
   let Some(Value::Text(name))=arguments.next() else{return Err((invalid("register/unregister expects name String"),job.effect));};
   return match owner.register(*slot,actor_type,&name,operation.kind==Kind::Unregister){
    Ok(changed)=>{result(job.effect,Some(Value::Bool(changed)),job.permit,ready);Ok(())},Err(fault)=>Err((fault,job.effect)),
   };
  },
  Kind::Monitor=>return match owner.monitor(job.caller,*slot,actor_type){
   Ok(id)=>{result(job.effect,Some(Value::Record(vec![Value::U64(owner.domain()),Value::U64(id)])),job.permit,ready);Ok(())},Err(fault)=>Err((fault,job.effect)),
  },
  Kind::Demonitor=>return match owner.demonitor(job.caller,*slot,actor_type){Ok(removed)=>{result(job.effect,Some(Value::Bool(removed)),job.permit,ready);Ok(())},Err(fault)=>Err((fault,job.effect))},
  Kind::Down=>{
   let target=match owner.monitor_target(job.caller,*slot,actor_type){Ok(target)=>target,Err(fault)=>return Err((fault,job.effect))};
   if cycle(edges,job.caller,target){return Err((invalid("down would create an Actor wait cycle"),job.effect));}
   if let Err(fault)=owner.claim_down(job.caller,*slot,actor_type){return Err((fault,job.effect));}
   edges.insert(job.caller,target);waiting.push(DownWait{caller:job.caller,monitor:*slot,actor_type,effect:job.effect,permit:job.permit});return Ok(());
  },
  Kind::Link|Kind::Unlink=>return match owner.link(job.caller,*slot,actor_type,operation.kind==Kind::Unlink){
   Ok(changed)=>{let value=if operation.kind==Kind::Unlink{Some(Value::Bool(changed))}else{None};result(job.effect,value,job.permit,ready);Ok(())},Err(fault)=>Err((fault,job.effect)),
  },
  Kind::Exit=>{
   let Some(Value::Text(reason))=arguments.next() else{return Err((invalid("exit reason must be String"),job.effect));};
   if let Err(fault)=owner.exit_actor(*slot,actor_type,&reason,job.effect.execution_options()){return Err((fault,job.effect));}result(job.effect,None,job.permit,ready);return Ok(());
  },
  Kind::Child=>return match owner.child(job.caller,*slot,actor_type){
   Ok(id)=>{result(job.effect,Some(Value::Record(vec![Value::U64(owner.domain()),Value::U64(id)])),job.permit,ready);Ok(())},Err(fault)=>Err((fault,job.effect)),
  },
  Kind::ChildStatus=>return match owner.child_status(job.caller,*slot,actor_type){
   Ok(current)=>{let value=current.map_or(Value::None,|id|Value::Some(Box::new(Value::Record(vec![Value::U64(owner.domain()),Value::U64(id)]))));result(job.effect,Some(value),job.permit,ready);Ok(())},Err(fault)=>Err((fault,job.effect)),
  },
  Kind::ChildInfo=>return match owner.child_info(job.caller,*slot,actor_type){Ok(info)=>{result(job.effect,Some(info),job.permit,ready);Ok(())},Err(fault)=>Err((fault,job.effect))},
  Kind::ChildReady=>{
   let Some(Value::U64(timeout))=arguments.next() else{return Err((invalid("child_ready expects timeout milliseconds"),job.effect));};
   if timeout>86_400_000{return Err((invalid("child_ready timeout exceeds 24 hours"),job.effect));}
   children.push(ChildWait{caller:job.caller,child:*slot,actor_type,effect:job.effect,permit:job.permit,at:Instant::now()+Duration::from_millis(timeout),restart:false});return Ok(());
  },
  Kind::TerminateChild=>return match owner.terminate_child(job.caller,*slot,actor_type){
   Ok(stopped)=>{result(job.effect,Some(Value::Bool(stopped)),job.permit,ready);Ok(())},Err(fault)=>Err((fault,job.effect)),
  },
  Kind::RestartChild=>return match owner.restart_child(job.caller,*slot,actor_type,job.effect.execution_options()){
   Ok(_)=>{let at=job.effect.deadline().unwrap_or_else(||Instant::now()+Duration::from_secs(30));children.push(ChildWait{caller:job.caller,child:*slot,actor_type,effect:job.effect,permit:job.permit,at,restart:true});Ok(())},Err(fault)=>Err((fault,job.effect)),
  },
  Kind::Unsupervise=>{
   if let Err(fault)=owner.unsupervise(job.caller,*slot,actor_type){return Err((fault,job.effect));}result(job.effect,None,job.permit,ready);return Ok(());
  },
  _=>{},
 }
 if operation.kind==Kind::Stop{
  if let Err(fault)=owner.stop_actor(*slot,plan.contract().actor_type_id,job.caller,job.effect.execution_options()){return Err((fault,job.effect));}
  result(job.effect,None,job.permit,ready);return Ok(());
 }
 if operation.kind==Kind::Call&&cycle(edges,job.caller,*slot){return Err((invalid("Actor call would create a wait cycle"),job.effect));}
 let handler=operation.handler.unwrap();let mut options=job.effect.execution_options();options.cancel=None;
 options.deadline=match (options.deadline,job.effect.deadline()){(Some(a),Some(b))=>Some(a.min(b)),(a,b)=>a.or(b)};
 let call=match owner.admit(*slot,plan.contract().actor_type_id,handler,arguments.collect(),options){Ok(call)=>call,Err(fault)=>return Err((fault,job.effect))};
 let shape=plan.contract().handlers.iter().find(|candidate|candidate.id==handler).unwrap().output.clone();
 if operation.kind==Kind::Send{
  result(job.effect,None,job.permit.clone(),ready);
  pending.push(Pending{caller:job.caller,call,effect:None,shape,permit:job.permit});
 }else{
  edges.insert(job.caller,*slot);pending.push(Pending{caller:job.caller,call,effect:Some(job.effect),shape,permit:job.permit});
 }
 Ok(())
}
fn run(owner:Weak<Owner>,mailbox:usize,handle:Handle,receiver:mpsc::Receiver<Command>,node:Option<ucell_distributed::rpc_node::Node>){
 let mut references=references::State::new(mailbox,node.as_ref().map(|node|handle.bind_node_handle(node.endpoint.handle())));
 let mut pending=Vec::new();let mut waiting=Vec::new();let mut signals=Vec::new();let mut children=Vec::new();let mut edges=HashMap::new();let mut ready=VecDeque::new();
 while !handle.shared.closed.load(Ordering::Acquire){
  let command=match receiver.recv_timeout(Duration::from_millis(5)){
   Ok(Command::Job(job))=>Some(job),
   Ok(Command::Wake)=>{handle.shared.wake_pending.store(false,Ordering::Release);None},
   Ok(Command::AttachNode(node,root,reply))=>{
    let attached=references.attach_node(handle.bind_node_handle(node),root);
    let _=reply.try_send(attached);None
   },
   Ok(Command::BindExport(address,root,reply))=>{let _=reply.try_send(references.bind_export(address,root));None},
   Err(mpsc::RecvTimeoutError::Timeout)=>None,Err(mpsc::RecvTimeoutError::Disconnected)=>break,
  };
  // Sweep after receiving a command: a later mailbox turn cannot inherit
  // a stale wait edge from an earlier, already-completed invocation.
  sweep(&mut pending,&mut edges,&mut ready,&handle);
  // Release canceled claims before another receive checks an immediate
  // timeout; a canceled delivery must not hide the original queue head.
  ready.retain(|entry|entry.reference.is_none()&&entry.start.is_none()&&entry.watch.is_none()&&entry.link_exit.is_none()||entry.reply.as_ref().is_some_and(Reply::is_pending));
  if let Some(live)=owner.upgrade(){live.reap_scoped();live.reap_stopped();sweep_down(&live,&owner,&mut waiting,&mut edges,&mut ready);sweep_exit(&live,&owner,&mut signals,&mut ready);sweep_children(&live,&mut children,&mut ready);references.sweep(&live,&handle,&mut ready);}
  for _ in 0..ready.len(){
   let mut entry=ready.pop_front().unwrap();let reply=entry.reply.take().unwrap();
   match reply.try_deliver(){
    Ok(_)=>{
     if let Some(receipt)=entry.receipt.take(){receipt.commit();}
     if let Some(receipt)=entry.reference.take(){drop(receipt.commit());}
     if let Some(receipt)=entry.start.take(){receipt.commit();handle.wake();}
     if let Some(receipt)=entry.watch.take(){receipt.commit();handle.wake();}
     if let Some(receipt)=entry.link_exit.take(){receipt.commit();handle.wake();}
    },
    Err((WaitError::BufferFull,reply))=>{entry.reply=Some(reply);ready.push_back(entry);},
    Err(_)=>{},
   }
  }
  if let Some(job)=command{
   let catalog=Arc::clone(&crate::lock(&handle.shared.catalog));
   if !job.effect.is_pending(){job.effect.cancel_wait();continue;}
   let Some(owner)=owner.upgrade() else{job.effect.cancel_wait();break;};
   if let Err((fault,effect))=route(&owner,&catalog,mailbox,job,&mut pending,&mut waiting,&mut signals,&mut children,&mut edges,&mut ready,&mut references){handle.failure(fault.clone());effect.fail(fault);}
   // New replies were encoded after this turn's delivery sweep. Schedule
   // the next sweep immediately instead of waiting for the idle timer.
   if !ready.is_empty(){handle.wake();}
   // No Owner Arc survives the next blocking receive. Drop may close this
   // driver on its own thread; Driver::drop deliberately avoids self-join.
  }
  if let Some(owner)=owner.upgrade(){
   let catalog=Arc::clone(&crate::lock(&handle.shared.catalog));
   if catalog.plans().values().any(|plan|plan.is_shared_cell()){owner.resources.enable();}
   match owner.collect_shared(){Ok(Some(references_live))=>references.prune_shared_replies(&references_live),Ok(None)=>{},Err(fault)=>handle.failure(fault)}
  }
 }
 handle.close();
 for entry in pending{entry.call.cancel();handle.collect(entry.call.report());if let Some(effect)=entry.effect{effect.cancel_wait();}}
 for entry in waiting{entry.effect.cancel_wait();}
 for entry in signals{entry.effect.cancel_wait();}
 for entry in children{entry.effect.cancel_wait();}
 for command in receiver.try_iter(){if let Command::Job(job)=command{job.effect.cancel_wait();}}
 ready.clear();drop(references);
 if let Some(node)=&node{let _=node.endpoint.handle().flush_monitor_events(Duration::from_millis(250));}
}
