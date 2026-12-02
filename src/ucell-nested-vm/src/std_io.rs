//! Opt-in standard I/O driver for scheduled Owned async Actors. Files run on
//! a bounded blocking pool; TCP exchanges and persistent sockets share one
//! I/O owner thread with bounded Mio readiness turns.
//! No filesystem calls, DNS resolution, socket I/O or sleeps run on an Actor
//! worker. All completed replies retain their operation permit until admitted
//! or fenced out; registry backpressure never re-executes an operation.
mod active;
mod protocols;
use std::collections::{BTreeMap,HashMap,VecDeque};
use std::fs::{File,OpenOptions};
use std::io::{self,Read,Seek,SeekFrom,Write};
use std::net::{SocketAddr,ToSocketAddrs};
use std::path::{Path,PathBuf,Component};
use std::sync::{Arc,Weak,Mutex,MutexGuard,mpsc::{self,SyncSender,Receiver,TrySendError}};
use std::sync::atomic::{AtomicBool,AtomicU64,AtomicUsize,Ordering};
use std::thread::{self,JoinHandle};
use std::time::{Duration,Instant};
use ucell_effects_executor::EffectExecutor;
use ucell_net::exchange::WakeHandle;
use ucell_net::sockets;
use ucellc_async_mir::builtins;
use ucellc_mir::sum_layout::{Value,ValueShape};
use crate::{Fault,scheduled_actor::{Effect,Reply,ScheduledActor},wait_registry::WaitError};

fn lock<T>(mutex:&Mutex<T>)->MutexGuard<'_,T>{mutex.lock().unwrap_or_else(|p|p.into_inner())}
fn invalid(message:impl Into<String>)->Fault{Fault::InvalidValue(message.into())}
fn input(message:&str)->io::Error{io::Error::new(io::ErrorKind::InvalidInput,message)}
pub(crate) const TRANSFER:&str="__ucell_socket_transfer";
pub(crate) const ADOPT:&str="__ucell_socket_adopt_scoped";
/// Opt-in limits for file, DNS, exchange, and persistent socket effects.
#[derive(Clone,Debug)]
pub struct Config{
 /// Relative .cer file paths resolve below this existing directory.
 pub root:PathBuf,
 /// Number of threads for blocking file and DNS operations, 1–8.
 pub file_workers:usize,
 /// Capacity for outstanding operations, including replies waiting for delivery, 1–128.
 pub max_inflight:usize,
 /// Maximum request payload or declared read length in bytes, 1–512 KiB.
 pub max_bytes:usize,
 /// Total admitted request bytes, 1–64 MiB. Operations reserve size before I/O.
 pub request_budget:usize,
 /// Maximum number of live persistent listeners and connections, 1–4096.
 pub max_sockets:usize,
}
impl Default for Config{
 fn default()->Self{Self{root:PathBuf::from("."),file_workers:2,max_inflight:64,
  max_bytes:512*1024,request_budget:16*1024*1024,max_sockets:128}}
}
/// A point-in-time view of driver activity, capacity reservations and totals.
#[derive(Clone,Copy,Debug)]
pub struct Stats{
 /// Outstanding operation permits.
 pub inflight:usize,
 /// Outstanding business permits used by service drain accounting.
 pub business_inflight:usize,
 /// Total request bytes reserved by outstanding operations.
 pub request_bytes:usize,
 /// Operations admitted to the driver.
 pub submitted:u64,
 /// Replies published to their wait registries.
 pub delivered:u64,
 /// Replies retired without delivery.
 pub discarded:u64,
 /// Whether the driver has stopped accepting submissions.
 pub closed:bool,
 /// Number of persistent resources in the latest reactor snapshot.
 pub sockets:usize,
}
pub enum ObserverResource {
 Socket{ id:u64, owner:u64, socket:sockets::SocketInfo },
 Port{ id:u64, owner:Option<u64>, protocol:&'static str, parent:Option<u64> },
}
struct ObserverQuery {ports:bool, after:Option<u64>, limit:usize, reply:tokio::sync::oneshot::Sender<Option<Vec<ObserverResource>>>}
struct Budget{inflight:usize,business:usize,bytes:usize,actors:HashMap<u64,usize>}
struct Shared{
 observer:SyncSender<ObserverQuery>,
 sender:Mutex<Option<SyncSender<Job>>>,waker:WakeHandle,closed:AtomicBool,budget:Mutex<Budget>,
 config:Config,process:crate::process::Context,submitted:AtomicU64,delivered:AtomicU64,discarded:AtomicU64,
 abandoned:Mutex<Vec<u64>>,retiring:Mutex<Vec<(u64,Arc<AtomicBool>)>>,sockets:AtomicUsize,
}
struct Reservation{shared:Arc<Shared>,bytes:usize,actor:u64,business:bool}
impl Drop for Reservation{fn drop(&mut self){let mut budget=lock(&self.shared.budget);budget.inflight-=1;if self.business{budget.business-=1;}budget.bytes-=self.bytes;if let Some(count)=budget.actors.get_mut(&self.actor){*count-=1;if *count==0{budget.actors.remove(&self.actor);}}}}
#[derive(Clone)]
struct Permit{shared:Arc<Shared>,_reservation:Arc<Reservation>}
struct Job{effect:Effect,permit:Permit,socket_handle:Option<u64>,target:Option<Weak<ScheduledActor>>,deadline:Instant,unbounded_accept:bool}
struct Blocking{job:Job,cancel:Arc<AtomicBool>}
struct BlockingDone{id:u64,result:Result<Value,String>,_permit:Permit}
struct Completed{protocol:Option<protocols::Context>,reply:Option<Reply>,_permit:Permit,socket:Option<u64>,resource:Option<u64>,adopted:Vec<u64>}
impl Drop for Completed{
 fn drop(&mut self){if let Some(reply)=&self.reply{reply.cancel_wait();}
if let Some(handle)=self.socket.take(){self.adopted.push(handle);}
if !self.adopted.is_empty(){lock(&self._permit.shared.abandoned).extend(self.adopted.drain(..));let _=self._permit.shared.waker.wake();}}
}
#[derive(Clone)]
pub(crate) struct Handle{shared:Arc<Shared>}
impl Handle{
 /// An asynchronous fence: acknowledgement follows actual OS socket close
 /// on the I/O owner, not merely removal from the Actor registry.
 pub(crate) fn retire_actor(&self,id:u64)->Arc<AtomicBool>{
  let done=Arc::new(AtomicBool::new(false));lock(&self.shared.retiring).push((id,Arc::clone(&done)));let _=self.shared.waker.wake();done
 }
 pub(crate) fn stats(&self)->Stats{self.read_stats(&lock(&self.shared.budget))}
 pub(crate) fn observer_stats(&self)->Option<(Stats,&Config)>{Some((self.read_stats(&*self.shared.budget.try_lock().ok()?),&self.shared.config))}
 pub(crate) async fn observer_page(&self,ports:bool,after:Option<u64>,limit:usize)->Option<Vec<ObserverResource>>{
  let (reply,rx)=tokio::sync::oneshot::channel();
  self.shared.observer.try_send(ObserverQuery{ports,after,limit:limit.min(65),reply}).ok()?;
  self.shared.waker.wake().ok()?; tokio::time::timeout(Duration::from_millis(250),rx).await.ok()?.ok()?
 }
 fn read_stats(&self,budget:&Budget)->Stats{
  Stats{inflight:budget.inflight,business_inflight:budget.business,request_bytes:budget.bytes,submitted:self.shared.submitted.load(Ordering::Relaxed),
   delivered:self.shared.delivered.load(Ordering::Relaxed),discarded:self.shared.discarded.load(Ordering::Relaxed),
   closed:self.shared.closed.load(Ordering::Acquire),sockets:self.shared.sockets.load(Ordering::Acquire)}
 }
 #[allow(clippy::result_large_err)] // Admission returns the original linear effect on backpressure.
 pub(crate) fn try_submit(&self,effect:Effect)->Result<(),(Fault,Effect)>{
  self.submit(effect,None)
 }
 #[expect(clippy::result_large_err)] // Admission must return the original effect on backpressure.
 pub(crate) fn try_transfer(&self,mut effect:Effect,socket:u64,target:Weak<ScheduledActor>)->Result<(),(Fault,Effect)>{
  effect.transfer_request(socket);self.submit(effect,Some(target))
 }
 #[expect(clippy::result_large_err)] // Admission must return the original effect on backpressure.
 pub(crate) fn try_adopt(&self,mut effect:Effect,source:Weak<ScheduledActor>)->Result<(),(Fault,Effect)>{effect.adopt_request();self.submit(effect,Some(source))}
 #[allow(clippy::result_large_err)]
 fn submit(&self,mut effect:Effect,target:Option<Weak<ScheduledActor>>)->Result<(),(Fault,Effect)>{
  let deadline=match effect.io_deadline(){Ok(at)=>at,Err(fault)=>return Err((fault,effect))};
  let bytes=match admission(&effect,&self.shared.config){Ok(bytes)=>bytes,Err(fault)=>return Err((fault,effect))};
  let actor=effect.socket_owner().upgrade().map_or(0,|actor|actor.id());
  let business=!effect.execution_options().shared.is_some_and(|budget|budget.is_control());
  {
   let mut budget=lock(&self.shared.budget);
   if self.shared.closed.load(Ordering::Acquire){return Err((Fault::Cancelled,effect));}
   let Some(total)=budget.bytes.checked_add(bytes).filter(|bytes|*bytes<=self.shared.config.request_budget) else{
    return Err((invalid("standard I/O request budget reached"),effect));
   };
   if budget.inflight>=self.shared.config.max_inflight{return Err((invalid("standard I/O capacity reached"),effect));}
   budget.inflight+=1;if business{budget.business+=1;}budget.bytes=total;*budget.actors.entry(actor).or_default()+=1;
  }
  let socket_handle=if builtins::is_socket(&effect.request().callee)||effect.request().callee==TRANSFER{match effect.request().arguments.first(){Some(Value::U64(handle))=>Some(*handle),_=>None}}else{None};
  let permit=Permit{shared:Arc::clone(&self.shared),_reservation:Arc::new(Reservation{shared:Arc::clone(&self.shared),bytes,actor,business})};
  let unbounded_accept=effect.unbounded_service_accept();
  let job=Job{effect,permit,socket_handle,target,deadline,unbounded_accept};
  let result={let sender=lock(&self.shared.sender);match sender.as_ref(){
   Some(sender)=>sender.try_send(job),None=>Err(TrySendError::Disconnected(job)),
  }};
  match result{
   Ok(())=>{self.shared.submitted.fetch_add(1,Ordering::Relaxed);let _=self.shared.waker.wake();Ok(())},
   Err(TrySendError::Full(job))|Err(TrySendError::Disconnected(job))=>{
    let Job{effect,permit,..}=job;drop(permit);Err((invalid("standard I/O admission closed or full"),effect))
   },
  }
 }
 fn close(&self){
  self.shared.closed.store(true,Ordering::Release);lock(&self.shared.sender).take();let _=self.shared.waker.wake();
 }
}
pub(crate) struct Driver{handle:Handle,thread:Option<JoinHandle<()>>}
impl Driver{
 pub(crate) fn start(mut config:Config,process:crate::process::Context)->io::Result<Self>{
  if !(1..=128).contains(&config.max_inflight)||!(1..=8).contains(&config.file_workers)||
   config.max_bytes==0||config.max_bytes>512*1024||config.request_budget==0||config.request_budget>64*1024*1024||config.max_sockets==0||config.max_sockets>4096{
   return Err(input("invalid standard I/O capacities"));
  }
  config.root=config.root.canonicalize()?;
  if !config.root.is_dir(){return Err(input("standard I/O root must be a directory"));}
  let sockets=sockets::Reactor::new(config.max_sockets,config.max_inflight)?;
  let pool=EffectExecutor::new(config.file_workers,config.max_inflight).map_err(input)?;
  let (sender,receiver)=mpsc::sync_channel(config.max_inflight);
  let (observer,queries)=mpsc::sync_channel(4);
  let shared=Arc::new(Shared{observer,sender:Mutex::new(Some(sender)),waker:sockets.waker(),closed:AtomicBool::new(false),
   budget:Mutex::new(Budget{inflight:0,business:0,bytes:0,actors:HashMap::new()}),config,process,submitted:AtomicU64::new(0),delivered:AtomicU64::new(0),discarded:AtomicU64::new(0),abandoned:Mutex::new(vec![]),retiring:Mutex::new(vec![]),sockets:AtomicUsize::new(0)});
  let handle=Handle{shared:Arc::clone(&shared)};
  let thread=thread::Builder::new().name("ucell-standard-io".into()).spawn(move||run(shared,receiver,sockets,pool,queries))?;
  Ok(Self{handle,thread:Some(thread)})
 }
 pub(crate) fn handle(&self)->Handle{self.handle.clone()}
}
impl Drop for Driver{
 fn drop(&mut self){self.handle.close();if let Some(thread)=self.thread.take(){let _=thread.join();}}
}
fn admission(effect:&Effect,config:&Config)->Result<usize,Fault>{
 if builtins::protocol_signature(&effect.request().callee).is_some(){return protocols::admission(effect,config);}
 if effect.request().callee==ADOPT{return if effect.request().result_shape.is_none()&&effect.request().arguments.is_empty(){Ok(128)}else{Err(invalid("invalid scoped resource adoption"))};}
 if builtins::is_socket(&effect.request().callee)||effect.request().callee==TRANSFER{return socket_admission(effect,config);}
 if effect.request().callee==builtins::DNS_RESOLVE{
  if effect.request().result_shape!=Some(ValueShape::Result(Box::new(ValueShape::Vector(Box::new(ValueShape::HeapText))),Box::new(ValueShape::HeapText))){return Err(invalid("DNS reply signature mismatch"));}
  return match effect.request().arguments.as_slice(){[Value::Text(host),Value::U64(port)]if !host.is_empty()&&host.len()<=253&&host.is_ascii()&&!host.bytes().any(|byte|byte.is_ascii_control()||byte==b' '||byte==b'\0')&&*port>0&&*port<=65535=>Ok(host.len()+4096),_=>Err(invalid("DNS requires host up to 253 ASCII bytes and port 1..65535"))};
 }
 let request=effect.request();let text=ValueShape::HeapText;
 let output=match request.callee.as_str(){
  builtins::FS_READ|builtins::FS_READ_RANGE|builtins::TCP_EXCHANGE=>ValueShape::Binary,
  builtins::FS_READ_TEXT=>text.clone(),builtins::FS_WRITE|builtins::FS_WRITE_TEXT|builtins::FS_APPEND|builtins::FS_APPEND_TEXT|builtins::FS_SIZE=>ValueShape::U64,
  _=>return Err(invalid("unknown standard I/O function")),
 };
 if request.result_shape!=Some(ValueShape::Result(Box::new(output),Box::new(text))){return Err(invalid("standard I/O reply signature mismatch"));}
 let (path,payload,limit)=match (request.callee.as_str(),request.arguments.as_slice()){
  (builtins::FS_READ|builtins::FS_READ_TEXT,[Value::Text(path),Value::U64(limit)])=>(path,0,Some(*limit)),
  (builtins::FS_SIZE,[Value::Text(path)])=>(path,0,None),
  (builtins::FS_READ_RANGE,[Value::Text(path),Value::U64(_),Value::U64(limit)])=>(path,0,Some(*limit)),
  (builtins::FS_APPEND|builtins::FS_WRITE,[Value::Text(path),Value::Bytes(bytes)])=>(path,bytes.len(),None),
  (builtins::FS_APPEND_TEXT|builtins::FS_WRITE_TEXT,[Value::Text(path),Value::Text(text)])=>(path,text.len(),None),
  (builtins::TCP_EXCHANGE,[Value::Text(address),Value::Bytes(bytes),Value::U64(limit)])=>(address,bytes.len(),Some(*limit)),
  _=>return Err(invalid("standard I/O argument signature mismatch")),
 };
 if path.len()>4096||path.contains('\0')||payload>config.max_bytes||limit.is_some_and(|limit|limit==0||limit>config.max_bytes as u64){
  return Err(invalid("standard I/O path, payload or read limit exceeds configured bounds"));
 }
 let read_reservation=if request.callee==builtins::FS_READ_RANGE{limit.unwrap_or(0) as usize}else{0};
 Ok(path.len()+payload+read_reservation+128)
}
fn live(shared:&Shared,effect:&Effect)->bool{!shared.closed.load(Ordering::Acquire)&&effect.is_pending()}
fn shutdown_socket_result(callee:&str)->Result<Value,String>{
 if matches!(callee,builtins::TCP_RAW_SHUTDOWN|builtins::TCP_ACCEPT_SHUTDOWN|builtins::TCP_EXACT_SHUTDOWN){Err("service is shutting down".into())}else{Ok(Value::None)}
}
fn socket_admission(effect:&Effect,config:&Config)->Result<usize,Fault>{
 let request=effect.request();let output=match request.callee.as_str(){
  builtins::TCP_READ|builtins::TCP_RAW_SHUTDOWN|builtins::TCP_READ_EXACT|builtins::TCP_EXACT_SHUTDOWN=>ValueShape::Binary,
  builtins::TCP_READ_FRAME|builtins::TCP_READ_FRAME2|builtins::TCP_READ_LINE|builtins::TCP_READ_UNTIL|builtins::TCP_FRAME_SHUTDOWN|builtins::TCP_FRAME2_SHUTDOWN|builtins::TCP_LINE_SHUTDOWN|builtins::TCP_UNTIL_SHUTDOWN=>ValueShape::Option(Box::new(ValueShape::Binary)),
  builtins::TCP_CLOSE|builtins::TCP_ACTIVE|builtins::TCP_NODELAY|builtins::TCP_SET_NODELAY|TRANSFER=>ValueShape::Bool,builtins::TCP_LOCAL_ADDR|builtins::TCP_PEER_ADDR=>ValueShape::HeapText,
  _=>ValueShape::U64,
 };
 if request.result_shape!=Some(ValueShape::Result(Box::new(output),Box::new(ValueShape::HeapText))){return Err(invalid("socket reply signature mismatch"));}
 let bytes=match(request.callee.as_str(),request.arguments.as_slice()){
  (builtins::TCP_LISTEN|builtins::TCP_CONNECT,[Value::Text(address)])if address.len()<=128&&!address.contains('\0')=>address.len(),
  (builtins::TLS_LISTEN,[Value::Text(address),Value::Text(certificate),Value::Text(key)])if address.len()<=128&&!address.contains('\0')&&certificate.len()<=65536&&key.len()<=65536=>address.len()+certificate.len()+key.len(),
  (builtins::TLS_CONNECT,[Value::Text(address),Value::Text(name)])if address.len()<=128&&!address.contains('\0')&&name.len()<=253&&!name.contains('\0')=>address.len()+name.len(),
  (builtins::TLS_CONNECT_CA,[Value::Text(address),Value::Text(name),Value::Text(ca)])if address.len()<=128&&!address.contains('\0')&&name.len()<=253&&!name.contains('\0')&&ca.len()<=65536=>address.len()+name.len()+ca.len(),
  (builtins::TCP_ACCEPT|builtins::TCP_ACCEPT_SHUTDOWN|builtins::TCP_CLOSE|builtins::TCP_LOCAL_ADDR|builtins::TCP_PEER_ADDR|builtins::TCP_NODELAY|TRANSFER,[Value::U64(_)])=>0,
  (builtins::TCP_READ|builtins::TCP_RAW_SHUTDOWN|builtins::TCP_READ_EXACT|builtins::TCP_EXACT_SHUTDOWN|builtins::TCP_READ_FRAME|builtins::TCP_READ_FRAME2|builtins::TCP_READ_LINE|builtins::TCP_FRAME_SHUTDOWN|builtins::TCP_FRAME2_SHUTDOWN|builtins::TCP_LINE_SHUTDOWN,[Value::U64(_),Value::U64(limit)])if *limit>0&&*limit<=config.max_bytes as u64=>*limit as usize,
  (builtins::TCP_READ_UNTIL|builtins::TCP_UNTIL_SHUTDOWN,[Value::U64(_),Value::Bytes(delimiter),Value::U64(limit)])if !delimiter.is_empty()&&delimiter.len()<=8&&*limit>0&&*limit<=config.max_bytes as u64=>*limit as usize,
  (builtins::TCP_ACTIVE,[Value::U64(_),Value::U64(_),Value::U64(_),Value::U64(packet),Value::U64(limit)]) if matches!(packet,0|1|2|4)&&*limit>0&&*limit<=config.max_bytes as u64=>0,
  (builtins::TCP_SET_NODELAY,[Value::U64(_),Value::Bool(_)])=>0,
  (builtins::TCP_WRITE|builtins::TCP_WRITE_FRAME|builtins::TCP_WRITE_LINE,[Value::U64(_),Value::Bytes(bytes)])if bytes.len()<=config.max_bytes=>bytes.len()+4,
  (builtins::TCP_WRITE_VECTORED,[Value::U64(_),Value::Vector{elements,..}]) if elements.len()<=256=>{
   let mut total=0usize;
   for item in elements{
    let Value::Bytes(bytes)=item else{return Err(invalid("vectored write chunks must be Binary"))};
    total=total.saturating_add(bytes.len());
    if total>config.max_bytes{return Err(invalid("vectored write exceeds byte limit"));}
   }
   total+4
  },
  (builtins::TCP_WRITE_FRAME2,[Value::U64(_),Value::Bytes(bytes)])if bytes.len()<=config.max_bytes=>bytes.len()+2,
  _=>return Err(invalid("invalid socket arguments or byte limits")),
 };Ok(bytes+128)
}
fn socket_request(effect:&mut Effect)->io::Result<sockets::Request>{
 let name=effect.request().callee.clone();let mut args=effect.take_arguments().into_iter();
 if name==builtins::TLS_LISTEN{
  let(Some(Value::Text(address)),Some(Value::Text(certificate)),Some(Value::Text(key)))=(args.next(),args.next(),args.next()) else{return Err(input("TLS listener needs address, certificate and key"))};
  let address=address.parse::<SocketAddr>().map_err(|_|input("TLS listener address must be numeric IP:port"))?;
  return Ok(sockets::Request::TlsListen(address,certificate,key));
 }
 if matches!(name.as_str(),builtins::TLS_CONNECT|builtins::TLS_CONNECT_CA){
  let(Some(Value::Text(address)),Some(Value::Text(server_name)))=(args.next(),args.next())else{return Err(input("TLS client needs address and server name"))};
  let address=address.parse::<SocketAddr>().map_err(|_|input("TLS client address must be numeric IP:port"))?;
  let ca=if name==builtins::TLS_CONNECT_CA{let Some(Value::Text(ca))=args.next()else{return Err(input("TLS client trust anchor missing"))};Some(ca)}else{None};
  return Ok(sockets::Request::TlsConnect(address,server_name,ca));
 }
 if matches!(name.as_str(),builtins::TCP_LISTEN|builtins::TCP_CONNECT){
  let Some(Value::Text(address))=args.next()else{return Err(input("socket address missing"))};
  let address=address.parse::<SocketAddr>().map_err(|_|input("socket address must be numeric IP:port"))?;
  return Ok(if name==builtins::TCP_LISTEN{sockets::Request::Listen(address)}else{sockets::Request::Connect(address)});
 }
 let Some(Value::U64(handle))=args.next()else{return Err(input("socket handle missing"))};
 Ok(match name.as_str(){
  builtins::TCP_ACCEPT|builtins::TCP_ACCEPT_SHUTDOWN=>sockets::Request::Accept(handle),builtins::TCP_CLOSE=>sockets::Request::Close(handle),
  builtins::TCP_NODELAY=>sockets::Request::NoDelay(handle),
  builtins::TCP_SET_NODELAY=>{let Some(Value::Bool(enabled))=args.next() else{return Err(input("missing TCP_NODELAY value"))};sockets::Request::SetNoDelay(handle,enabled)},
  builtins::TCP_LOCAL_ADDR=>sockets::Request::LocalAddr(handle),builtins::TCP_PEER_ADDR=>sockets::Request::PeerAddr(handle),
  builtins::TCP_READ|builtins::TCP_RAW_SHUTDOWN|builtins::TCP_READ_EXACT|builtins::TCP_EXACT_SHUTDOWN=>{let Some(Value::U64(limit))=args.next()else{return Err(input("socket read limit missing"))};if matches!(name.as_str(),builtins::TCP_READ|builtins::TCP_RAW_SHUTDOWN){sockets::Request::Read(handle,limit as usize)}else{sockets::Request::ReadExact(handle,limit as usize)}},
  builtins::TCP_READ_FRAME|builtins::TCP_READ_LINE|builtins::TCP_FRAME_SHUTDOWN|builtins::TCP_LINE_SHUTDOWN=>{let Some(Value::U64(limit))=args.next()else{return Err(input("frame read limit missing"))};if matches!(name.as_str(),builtins::TCP_READ_FRAME|builtins::TCP_FRAME_SHUTDOWN){sockets::Request::ReadFrame(handle,limit as usize)}else{sockets::Request::ReadLine(handle,limit as usize)}},
  builtins::TCP_READ_FRAME2|builtins::TCP_FRAME2_SHUTDOWN=>{
   let Some(Value::U64(limit))=args.next()else{return Err(input("frame read limit missing"));};
   sockets::Request::ReadFrame2(handle,limit as usize)
  },
  builtins::TCP_READ_UNTIL|builtins::TCP_UNTIL_SHUTDOWN=>{let Some(Value::Bytes(delimiter))=args.next()else{return Err(input("socket read delimiter missing"))};let Some(Value::U64(limit))=args.next()else{return Err(input("socket read limit missing"))};sockets::Request::ReadUntil(handle,limit as usize,delimiter.into_vec())},
  builtins::TCP_WRITE=>{let Some(Value::Bytes(bytes))=args.next()else{return Err(input("socket write bytes missing"))};sockets::Request::Write(handle,bytes.into_vec())},
  builtins::TCP_WRITE_VECTORED=>{
   let Some(Value::Vector{elements,..})=args.next()else{return Err(input("socket vectored write chunks missing"))};
   let mut chunks=Vec::with_capacity(elements.len());
   for item in elements{
    let Value::Bytes(bytes)=item else{return Err(input("vectored write chunk must be Binary"))};
    chunks.push(bytes.into_vec());
   }
   sockets::Request::WriteVectored(handle,chunks)
  },
  builtins::TCP_WRITE_FRAME|builtins::TCP_WRITE_LINE=>{let Some(Value::Bytes(bytes))=args.next()else{return Err(input("frame write bytes missing"))};if name==builtins::TCP_WRITE_FRAME{sockets::Request::WriteFrame(handle,bytes.into_vec())}else{sockets::Request::WriteLine(handle,bytes.into_vec())}},
  builtins::TCP_WRITE_FRAME2=>{
   let Some(Value::Bytes(bytes))=args.next()else{return Err(input("frame write bytes missing"));};
   sockets::Request::WriteFrame2(handle,bytes.into_vec())
  },
  _=>return Err(input("unknown socket operation")),
 })
}
struct SocketOwner{actor:Weak<ScheduledActor>,actor_id:u64,scope:Option<(Weak<crate::owned_async::SharedBudget>,Option<Instant>)>}
impl SocketOwner{
 fn for_effect(effect:&Effect,actor:Weak<ScheduledActor>)->Self{
  let options=effect.execution_options();
  let actor_id=actor.upgrade().map_or(0,|actor|actor.id());
  Self{actor,actor_id,scope:options.shared.filter(|budget|budget.is_request()).map(|budget|(Arc::downgrade(&budget),options.deadline))}
 }
 fn expired(&self)->bool{
  self.actor.upgrade().is_none_or(|actor|actor.is_closed())||self.scope.as_ref().is_some_and(|(budget,deadline)|budget.upgrade().is_none_or(|budget|budget.failure().is_some())||deadline.is_some_and(|at|Instant::now()>=at))
 }
}
fn socket_completion(job:Job,result:io::Result<sockets::Value>,sockets:&mut sockets::Reactor,replies:&mut VecDeque<Completed>,owners:&mut BTreeMap<u64,SocketOwner>){
 let owner=SocketOwner::for_effect(&job.effect,job.effect.socket_owner());
 let mut created=None;let result=result.map(|value|match value{
  sockets::Value::Handle(handle)=>{created=Some(handle);Value::U64(handle)},sockets::Value::Count(count)=>Value::U64(count),
  sockets::Value::Closed(flag)|sockets::Value::OptionValue(flag)=>Value::Bool(flag),sockets::Value::Address(address)=>Value::Text(address),sockets::Value::Bytes(bytes)=>Value::Bytes(bytes.into()),
  sockets::Value::Frame(bytes)=>bytes.map(|bytes|Value::Some(Box::new(Value::Bytes(bytes.into())))).unwrap_or(Value::None),
 }).map_err(|error|error.to_string());
 if let Some(mut completed)=complete(job,result){if let Some(handle)=created{owners.insert(handle,owner);}completed.socket=created;replies.push_back(completed);}else if let Some(handle)=created{sockets.close(handle);}
}
fn complete(job:Job,result:Result<Value,String>)->Option<Completed>{
 let Job{effect,permit,socket_handle,..}=job;
 if !live(&permit.shared,&effect){effect.cancel_wait();return None;}
 let value=if effect.request().callee==ADOPT{match result{Ok(_)=>None,Err(message)=>{effect.fail(invalid(message));return None;}}}else{Some(match result{Ok(value)=>Value::Ok(Box::new(value)),Err(error)=>Value::Err(Box::new(Value::Text(error.chars().take(1024).collect())))})};
 match effect.encode_result(value){
  Ok(reply)=>Some(Completed{protocol:None,reply:Some(reply),_permit:permit,socket:None,resource:socket_handle,adopted:vec![]}),
  Err((_,effect,_))=>{effect.cancel_wait();None},
 }
}
fn run(shared:Arc<Shared>,receiver:Receiver<Job>,mut sockets:sockets::Reactor,pool:EffectExecutor,queries:Receiver<ObserverQuery>){
 let dns=match EffectExecutor::new(2,shared.config.max_inflight){Ok(pool)=>pool,Err(_)=>{Handle{shared:Arc::clone(&shared)}.close();return;}};
 let (sender,completed)=mpsc::sync_channel::<BlockingDone>(shared.config.max_inflight);
 let mut replies=VecDeque::<Completed>::new();let mut network=HashMap::<u64,Job>::new();let mut persistent=HashMap::<u64,Job>::new();let mut next=1u64;
 let mut active=active::Subscriptions::default();
 let mut protocols=protocols::Driver::new(sockets.slots());
 let mut owners=BTreeMap::<u64,SocketOwner>::new();
 let mut blocking=HashMap::<u64,Blocking>::new();
 while !shared.closed.load(Ordering::Acquire){
  if let Ok(q)=queries.try_recv(){
   if !q.reply.is_closed(){
    use std::ops::Bound::{Excluded,Unbounded};
    let page=if q.ports{protocols.observer_page(q.after,q.limit)}else{
     Some(owners.range((q.after.map_or(Unbounded,Excluded),Unbounded)).take(q.limit).filter_map(|(&id,o)|Some(ObserverResource::Socket{id,owner:o.actor_id,socket:sockets.observer_socket(id)?})).collect())
    };
    let _=q.reply.send(page);
   }
  }
  for handle in std::mem::take(&mut *lock(&shared.abandoned)){sockets.close(handle);}
  let now = Instant::now();
  let retired = owners.iter().filter_map(|(&handle, owner)| {
   let retire = !sockets.contains(handle) || owner.expired();
   active.check_scope(handle, now, retire);
   retire.then_some(handle)
  }).collect::<Vec<_>>();
  for handle in retired{sockets.close(handle);owners.remove(&handle);}
  for _ in 0..64{
   let Ok(mut job)=receiver.try_recv() else{break;};
   if !live(&shared,&job.effect){job.effect.cancel_wait();continue;}
   if !job.unbounded_accept&&job.deadline<=Instant::now(){
    if job.effect.submission_started()||job.effect.begin_submission(){if let Some(reply)=complete(job,Err("operation timed out".into())){replies.push_back(reply);}}
    continue;
   }
   if builtins::protocol_signature(&job.effect.request().callee).is_some(){
    protocols.submit(job,&mut replies);
   }else if job.effect.request().callee==ADOPT{
    let source=job.target.as_ref().and_then(Weak::upgrade);let target=job.effect.socket_owner();
    let handles=owners.iter().filter(|(_,owner)|source.as_ref().zip(owner.actor.upgrade().as_ref()).is_some_and(|(source,owner)|Arc::ptr_eq(source,owner))).map(|(handle,_)|*handle).collect::<Vec<_>>();
    for handle in &handles{owners.insert(*handle,SocketOwner::for_effect(&job.effect,target.clone()));}
    let protocol=source.as_ref().map(|actor|protocols.adopt(actor.id(),SocketOwner::for_effect(&job.effect,target)));
    if let Some(mut reply)=complete(job,Ok(Value::Bool(true))){reply.adopted=handles;reply.protocol=protocol;replies.push_back(reply);}else{for handle in handles{sockets.close(handle);}}
   }else if job.effect.request().callee==builtins::TCP_ACTIVE{
    if !job.effect.begin_submission(){continue;}
    let result=active.configure(&job.effect,&owners,&mut sockets,&shared.config);
    if let Some(reply)=complete(job,result){replies.push_back(reply);}
   }else if job.effect.request().callee==TRANSFER{
    let handle=job.socket_handle.unwrap();
    let controller=owners.get(&handle).and_then(|owner|owner.actor.upgrade());
    let caller=job.effect.socket_owner().upgrade();let target=job.target.as_ref().and_then(Weak::upgrade);
    let result=if !job.effect.submission_started(){Err("socket transfer was not admitted".into())}
     else if !sockets.contains(handle){Err("unknown or stale socket handle".into())}
     else if !controller.as_ref().zip(caller.as_ref()).is_some_and(|(owner,caller)|Arc::ptr_eq(owner,caller)){Err("only the current socket controller may transfer ownership".into())}
     else if target.as_ref().is_none_or(|target|target.is_closed()){Err("socket target Actor is closed".into())}
     else if active.busy(handle)||!sockets.is_idle(handle)||persistent.values().any(|job|job.socket_handle==Some(handle))||replies.iter().any(|reply|reply.resource==Some(handle)){Err("socket has pending operations or unpublished completions".into())}
     else{owners.insert(handle,SocketOwner::for_effect(&job.effect,Arc::downgrade(target.as_ref().unwrap())));Ok(Value::Bool(true))};
    let transferred=result.is_ok();
    if let Some(mut reply)=complete(job,result){
     // Until acknowledgement publication, cancellation must not strand a
     // socket unknown to its new controller. Reuse creation's custody guard.
     if transferred{reply.socket=Some(handle);}replies.push_back(reply);
    }else if transferred{sockets.close(handle);}
   }else if builtins::is_socket(&job.effect.request().callee){
    if !job.effect.begin_submission(){continue;}
    if job.socket_handle.is_some_and(|h|active.busy(h))&&job.effect.request().callee.starts_with("std::net::tcp_read"){
     if let Some(reply)=complete(job,Err("passive read requires active mode to be disabled".into())){replies.push_back(reply);}continue;
    }
    if shared.process.requested()&&builtins::observes_shutdown(&job.effect.request().callee)&&
     (job.effect.request().callee==builtins::TCP_ACCEPT_SHUTDOWN||job.socket_handle.is_some_and(|handle|sockets.is_idle(handle))){
     if job.effect.request().callee!=builtins::TCP_ACCEPT_SHUTDOWN{if let Some(handle)=job.socket_handle{sockets.close(handle);}}
     let result=shutdown_socket_result(&job.effect.request().callee);
     if let Some(reply)=complete(job,result){replies.push_back(reply);}continue;
    }
    let id=next;let Some(after)=next.checked_add(1)else{job.effect.cancel_wait();continue};next=after;
    let result=socket_request(&mut job.effect).and_then(|request|if job.unbounded_accept{match request{sockets::Request::Accept(listener)=>sockets.accept_unbounded(id,listener),_=>Err(input("unbounded service operation must be accept"))}}else{sockets.submit(id,request,job.deadline)});
    match result{Ok(())=>{persistent.insert(id,job);},Err(error)=>{if let Some(reply)=complete(job,Err(error.to_string())){replies.push_back(reply);}}}
   }else if job.effect.request().callee==builtins::TCP_EXCHANGE{
    if !job.effect.begin_submission(){continue;}
    let arguments=job.effect.take_arguments();
    let mut arguments=arguments.into_iter();
    let (Some(Value::Text(address)),Some(Value::Bytes(bytes)),Some(Value::U64(limit)))=(arguments.next(),arguments.next(),arguments.next()) else{
     job.effect.cancel_wait();continue;
    };
    let id=next;let Some(after)=next.checked_add(1) else{job.effect.cancel_wait();continue;};next=after;
    let result=address.parse::<SocketAddr>().map_err(|_|input("tcp_exchange needs a numeric IP:port address"))
     .and_then(|address|sockets.submit_exchange(id,address,bytes.into_vec(),limit as usize,job.deadline));
    match result{Ok(())=>{network.insert(id,job);},Err(error)=>{if let Some(reply)=complete(job,Err(error.to_string())){replies.push_back(reply);}}}
   }else{
    if !job.effect.begin_submission(){continue;}
    let id=next;let Some(after)=next.checked_add(1)else{job.effect.cancel_wait();continue;};next=after;
    let callee=job.effect.request().callee.clone();let arguments=job.effect.take_arguments();
    let deadline=job.deadline;let cancel=Arc::new(AtomicBool::new(false));let signal=Arc::clone(&cancel);
    let state=Arc::clone(&shared);let completed=sender.clone();let permit=job.permit.clone();
    let selected=if callee==builtins::DNS_RESOLVE{dns.handle()}else{pool.handle()};
    blocking.insert(id,Blocking{job,cancel});
    let accepted=selected.try_submit(move||{
     let result=if signal.load(Ordering::Acquire)||state.closed.load(Ordering::Acquire)||Instant::now()>=deadline{Err("operation timed out or cancelled before execution".into())}
      else if callee==builtins::DNS_RESOLVE{resolve(arguments).map_err(|error|error.to_string())}
      else{file_operation(&state,&callee,arguments,&signal,deadline).map_err(|error|error.to_string())};
     let _=completed.try_send(BlockingDone{id,result,_permit:permit});let _=state.waker.wake();
    });
    if accepted.is_err(){if let Some(entry)=blocking.remove(&id){if let Some(reply)=complete(entry.job,Err("blocking I/O queue is full".into())){replies.push_back(reply);}}}
   }
  }
  for _ in 0..shared.config.max_inflight{match completed.try_recv(){
   Ok(done)=>if let Some(entry)=blocking.remove(&done.id){
    let result=if Instant::now()>=entry.job.deadline{Err("operation timed out".into())}else{done.result};
    if let Some(reply)=complete(entry.job,result){replies.push_back(reply);}
   },Err(_)=>break,
  }}
  let expired=blocking.iter().filter(|(_,entry)|!live(&shared,&entry.job.effect)||Instant::now()>=entry.job.deadline).map(|(id,_)|*id).collect::<Vec<_>>();
  for id in expired{if let Some(entry)=blocking.remove(&id){entry.cancel.store(true,Ordering::Release);if let Some(reply)=complete(entry.job,Err("operation timed out".into())){replies.push_back(reply);}}}
  let expired=network.iter().filter(|(_,job)|Instant::now()>=job.deadline).map(|(id,_)|*id).collect::<Vec<_>>();
  for id in expired{sockets.cancel_exchange(id);if let Some(job)=network.remove(&id){if let Some(reply)=complete(job,Err("operation timed out".into())){replies.push_back(reply);}}}
  let expired=persistent.iter().filter(|(_,job)|!job.unbounded_accept&&Instant::now()>=job.deadline).map(|(id,_)|*id).collect::<Vec<_>>();
  for id in expired{sockets.cancel(id);if let Some(job)=persistent.remove(&id){if let Some(reply)=complete(job,Err("operation timed out".into())){replies.push_back(reply);}}}
  protocols.poll(&mut replies);
  for _ in 0..replies.len(){
   let mut completed=replies.pop_front().unwrap();let reply=completed.reply.take().unwrap();
   match reply.try_deliver(){
    Ok(_)=>{if let Some(context)=&mut completed.protocol{context.publish();}completed.socket=None;completed.adopted.clear();shared.delivered.fetch_add(1,Ordering::Relaxed);},
    Err((WaitError::BufferFull,reply))=>{completed.reply=Some(reply);replies.push_back(completed);continue;},
    Err((_,_))=>{shared.discarded.fetch_add(1,Ordering::Relaxed);},
   }
  }
  let deferred_replies=replies.len();
  if shared.process.requested(){
   let stopping=persistent.iter().filter(|(_,job)|builtins::observes_shutdown(&job.effect.request().callee)).map(|(id,_)|*id).collect::<Vec<_>>();
   for id in stopping{if sockets.interrupt_for_shutdown(id){if let Some(job)=persistent.remove(&id){
    let result=shutdown_socket_result(&job.effect.request().callee);
    if let Some(reply)=complete(job,result){replies.push_back(reply);}
   }}}
  }
  let cancelled=network.iter().filter(|(_,job)|!live(&shared,&job.effect)).map(|(id,_)|*id).collect::<Vec<_>>();
  for id in cancelled{sockets.cancel_exchange(id);if let Some(job)=network.remove(&id){job.effect.cancel_wait();}}
  let cancelled=persistent.iter().filter(|(_,job)|!live(&shared,&job.effect)).map(|(id,_)|*id).collect::<Vec<_>>();
  for id in cancelled{sockets.cancel(id);if let Some(job)=persistent.remove(&id){job.effect.cancel_wait();}}
  active.poll(&mut sockets,&mut next,&shared.process,shared.config.max_inflight);
  // Publish new replies on the next turn. When only backpressured replies
  // remain, keep the bounded wait instead of spinning on the full mailbox.
  let timeout=if replies.len()>deferred_replies{Duration::ZERO}else{Duration::from_millis(10)};
  match sockets.poll(timeout){
   Ok(results)=>for result in results{if active.has_read(result.id){active.complete(result.id,result.result);}else if let Some(job)=persistent.remove(&result.id){socket_completion(job,result.result,&mut sockets,&mut replies,&mut owners);}},Err(_)=>break,
  }
  for result in sockets.take_exchange_completions(){
   if let Some(job)=network.remove(&result.id){
    if let Some(reply)=complete(job,result.result.map(Value::bytes).map_err(|error|error.to_string())){replies.push_back(reply);}
   }
  }
  let retirements=std::mem::take(&mut *lock(&shared.retiring));
  for(id,done)in retirements{
   protocols.retire(id);
   let handles=owners.iter().filter(|(_,owner)|owner.actor_id==id||owner.expired()).map(|(handle,_)|*handle).collect::<Vec<_>>();
   for handle in handles{active.check_scope(handle,Instant::now(),true);sockets.close(handle);owners.remove(&handle);}
   // Detached filesystem work keeps its reservation until the physical
   // worker/receipt releases it. It cannot be mistaken for retired work.
   if lock(&shared.budget).actors.contains_key(&id){lock(&shared.retiring).push((id,done));}else{done.store(true,Ordering::Release);}
  }
  shared.sockets.store(sockets.resources()+protocols.len(),Ordering::Release);
 }
 Handle{shared:Arc::clone(&shared)}.close();
 for (_,entry) in blocking{entry.cancel.store(true,Ordering::Release);entry.job.effect.cancel_wait();}
 for (_,job) in network{job.effect.cancel_wait();}
 for (_,job) in persistent{job.effect.cancel_wait();}
 for job in receiver.try_iter(){job.effect.cancel_wait();}
 drop(replies);
 for reply in completed.try_iter(){drop(reply);}
 drop(sockets);shared.sockets.store(0,Ordering::Release);
 // A blocked filesystem syscall retains its closure/buffer on its worker;
 // it cannot delay VM shutdown or free data still used by that syscall.
 pool.shutdown_detached();
 dns.shutdown_detached();
}
fn resolve(arguments:Vec<Value>)->io::Result<Value>{
 let mut args=arguments.into_iter();let(Some(Value::Text(host)),Some(Value::U64(port)))=(args.next(),args.next())else{return Err(input("invalid DNS arguments"))};
 let mut seen=std::collections::HashSet::new();let mut addresses=vec![];
 for address in (host.as_str(),port as u16).to_socket_addrs()?{if seen.insert(address){addresses.push(Value::Text(address.to_string()));if addresses.len()==16{break;}}}
 if addresses.is_empty(){return Err(io::Error::new(io::ErrorKind::NotFound,"DNS returned no addresses"));}let capacity=addresses.len();Ok(Value::Vector{elements:addresses,capacity})
}
fn reject_relative_symlinks(root:&Path,relative:&Path)->io::Result<()>{
 let mut cur=root.to_path_buf();
 for part in relative.components(){
  if matches!(part,Component::CurDir){continue;}
  cur.push(part);
  match cur.symlink_metadata(){
   Ok(meta)=>{
    if meta.file_type().is_symlink(){
     return Err(input("symbolic links are forbidden in standard file I/O"));
    }
   }
   Err(e) if e.kind()==io::ErrorKind::NotFound=>break,
   Err(e)=>return Err(e),
  }
 }
 Ok(())
}
fn path(root:&Path,name:&str,write:bool)->io::Result<PathBuf>{
 let relative=Path::new(name);
 if name.is_empty()||name.contains('\0')||relative.components().any(|part|!matches!(part,Component::Normal(_)|Component::CurDir)){
  return Err(input("file path must be relative without parent traversal"));
 }
 reject_relative_symlinks(root,relative)?;
 let candidate=root.join(relative);
 let resolved=match candidate.canonicalize(){
  Ok(path)=>path,
  Err(error) if write&&error.kind()==io::ErrorKind::NotFound=>{
   // Do not treat a dangling final symlink as a new file: opening it
   // would create the symlink target rather than the requested path.
   match candidate.symlink_metadata(){
    Ok(_)=>return Err(error),Err(missing) if missing.kind()==io::ErrorKind::NotFound=>{},Err(error)=>return Err(error),
   }
   let parent=candidate.parent().ok_or_else(||input("file parent missing"))?.canonicalize()?;
   parent.join(candidate.file_name().ok_or_else(||input("file name missing"))?)
  },
  Err(error)=>return Err(error),
 };
 if !resolved.starts_with(root){return Err(input("file path resolves outside configured root"));}
 match resolved.metadata(){
  Ok(metadata) if !metadata.is_file()=>return Err(input("standard file I/O requires a regular file")),
  Ok(_)=>{},Err(error) if write&&error.kind()==io::ErrorKind::NotFound=>{},Err(error)=>return Err(error),
 }
 Ok(resolved)
}
fn check(shared:&Shared,cancel:&AtomicBool,deadline:Instant)->io::Result<()>{
 if !shared.closed.load(Ordering::Acquire)&&!cancel.load(Ordering::Acquire)&&Instant::now()<deadline{Ok(())}else{Err(io::Error::new(io::ErrorKind::Interrupted,"file operation cancelled or expired"))}
}
fn file_operation(shared:&Shared,callee:&str,arguments:Vec<Value>,cancel:&AtomicBool,deadline:Instant)->io::Result<Value>{
 let mut arguments=arguments.into_iter();
 let Some(Value::Text(name))=arguments.next() else{return Err(input("file path missing"));};
 let append=matches!(callee,builtins::FS_APPEND|builtins::FS_APPEND_TEXT);
 let write=append||matches!(callee,builtins::FS_WRITE|builtins::FS_WRITE_TEXT);
 check(shared,cancel,deadline)?;let path=path(&shared.config.root,&name,write)?;check(shared,cancel,deadline)?;
 if callee==builtins::FS_SIZE{return Ok(Value::U64(path.metadata()?.len()));}
 let data=arguments.next().ok_or_else(||input("file data/limit missing"))?;
 if write{
  let bytes=match data{Value::Bytes(bytes)=>bytes,Value::Text(text)=>text.into_bytes().into(),_=>return Err(input("write data missing"))};
  let pre_meta=path.symlink_metadata().ok();
  if let Some(ref pre)=pre_meta{
   if pre.file_type().is_symlink()||!pre.file_type().is_file(){
    return Err(input("standard file I/O requires a regular non-symlink file"));
   }
  }
  let mut file=OpenOptions::new().write(true).create(true).append(append).truncate(!append).open(&path)?;
  let post_meta=file.metadata()?;
  if !post_meta.is_file(){return Err(input("opened file is not a regular file"));}
  #[cfg(unix)]
  if let Some(ref pre)=pre_meta{
   use std::os::unix::fs::MetadataExt;
   if pre.dev()!=post_meta.dev()||pre.ino()!=post_meta.ino(){
    return Err(input("file changed concurrently during open"));
   }
  }
  for chunk in bytes.chunks(16*1024){check(shared,cancel,deadline)?;file.write_all(chunk)?;}
  check(shared,cancel,deadline)?;file.flush()?;Ok(Value::U64(bytes.len() as u64))
 }else{
  let Value::U64(first)=data else{return Err(input("read limit or offset missing"));};
  let pre_meta=path.symlink_metadata()?;
  if pre_meta.file_type().is_symlink()||!pre_meta.file_type().is_file(){
   return Err(input("standard file I/O requires a regular non-symlink file"));
  }
  let mut file=File::open(&path)?;
  let post_meta=file.metadata()?;
  if !post_meta.is_file(){return Err(input("opened file is not a regular file"));}
  #[cfg(unix)]
  {
   use std::os::unix::fs::MetadataExt;
   if pre_meta.dev()!=post_meta.dev()||pre_meta.ino()!=post_meta.ino(){
    return Err(input("file changed concurrently during open"));
   }
  }
  let ranged=callee==builtins::FS_READ_RANGE;
  let limit=if ranged{
   let Some(Value::U64(limit))=arguments.next() else{return Err(input("range limit missing"));};
   if first>=file.metadata()?.len(){return Ok(Value::Bytes(vec![].into()));}
   file.seek(SeekFrom::Start(first))?;
   limit
  }else{first} as usize;
  let mut bytes=Vec::new();let mut scratch=[0u8;16384];
  loop{
   check(shared,cancel,deadline)?;
   let remaining=limit-bytes.len();
   if ranged&&remaining==0{break;}
   let count=scratch.len().min(remaining+usize::from(!ranged));
   match file.read(&mut scratch[..count]){
    Ok(0)=>break,Ok(count)=>{
     if count>limit-bytes.len(){return Err(io::Error::new(io::ErrorKind::InvalidData,"file exceeds max_bytes"));}
     bytes.extend_from_slice(&scratch[..count]);
    },
    Err(error) if error.kind()==io::ErrorKind::Interrupted=>continue,Err(error)=>return Err(error),
   }
  }
  if callee==builtins::FS_READ_TEXT{String::from_utf8(bytes).map(Value::Text).map_err(|_|io::Error::new(io::ErrorKind::InvalidData,"file is not valid UTF-8"))}
  else{Ok(Value::Bytes(bytes.into()))}
 }
}
