//! VM-scoped persistent sockets, owned by one nonblocking poll thread.
//! Handles are never reused; a cancelled/partial stream operation closes its
//! stream, so a caller cannot unknowingly repeat consumed bytes or writes.
use std::{collections::{HashMap,HashSet,VecDeque},io::{self,Read,Write},net::SocketAddr,sync::{Arc,atomic::{AtomicU64,Ordering}},time::{Duration,Instant}};
use mio::{Poll,Events,Interest,Token,Waker,net::{TcpListener,TcpStream}};
use ucell_tls::{ServerConfig,TlsStream};
use crate::exchange::WakeHandle;
const WAKE:Token=Token(0);
const TURN_BYTES:usize=64*1024;
const TURN_CALLS:usize=32;
/// A TLS connection that cannot finish its handshake in this window is closed.
/// Without a bound, half-open handshakes would hold slots forever.
const HANDSHAKE_TIMEOUT:Duration=Duration::from_secs(10);
/// A pending Connect is re-checked on this cadence instead of waiting for a
/// writability edge: on Windows that edge can be delivered before the socket is
/// registered, which would leave the connect waiting forever.
const CONNECT_RETRY:Duration=Duration::from_millis(2);
pub const MAX_BYTES:usize=512*1024;
static NEXT_HANDLE:AtomicU64=AtomicU64::new(1);
fn invalid(message:&str)->io::Error{io::Error::new(io::ErrorKind::InvalidInput,message)}
fn closed()->io::Error{io::Error::new(io::ErrorKind::Interrupted,"socket closed or operation cancelled")}
#[derive(Debug)]
pub enum Request{Listen(SocketAddr),TlsListen(SocketAddr,String,String),TlsConnect(SocketAddr,String,Option<String>),Connect(SocketAddr),Accept(u64),Read(u64,usize),ReadExact(u64,usize),ReadFrame(u64,usize),ReadLine(u64,usize),ReadUntil(u64,usize,Vec<u8>),Write(u64,Vec<u8>),WriteFrame(u64,Vec<u8>),WriteLine(u64,Vec<u8>),Close(u64),LocalAddr(u64),PeerAddr(u64)}
#[derive(Debug)]
pub enum Value{Handle(u64),Bytes(Vec<u8>),Frame(Option<Vec<u8>>),Count(u64),Closed(bool),Address(String)}
pub struct Completion{pub id:u64,pub result:io::Result<Value>}
enum Mode{Raw,Exact,Frame{header:[u8;4],used:usize,length:Option<usize>},Line,Until(Vec<u8>)}
enum Work{Connect,Accept,Read{limit:usize,mode:Mode,bytes:Vec<u8>},Write{bytes:Vec<u8>,offset:usize,reported:usize}}
struct Pending{id:u64,deadline:Option<Instant>,work:Work}
enum Progress{Complete(Value),Blocked,More}
enum Socket{Listener(TcpListener),Stream(TcpStream),Tls(Box<TlsStream<TcpStream>>)}
struct Resource{token:Token,socket:Socket,tls:Option<Arc<ServerConfig>>,handshake:Option<Instant>,accepts:VecDeque<Pending>,read:Option<Pending>,write:Option<Pending>,buffer:VecDeque<u8>}
impl Resource{fn pending(&self)->impl Iterator<Item=&Pending>{self.accepts.iter().chain(self.read.iter()).chain(self.write.iter())}}
pub struct Reactor{poll:Poll,events:Events,waker:Arc<Waker>,capacity:usize,inflight:usize,handshake:Duration,next:usize,resources:HashMap<u64,Resource>,tokens:HashMap<Token,u64>,ids:HashMap<u64,u64>,dirty:VecDeque<u64>,queued:HashSet<u64>,completed:Vec<Completion>}
impl Reactor{
 pub fn new(capacity:usize,inflight:usize)->io::Result<Self>{
  if capacity==0||capacity>4096||inflight==0||inflight>128{return Err(invalid("invalid persistent socket capacities"));}
  let poll=Poll::new()?;let waker=Arc::new(Waker::new(poll.registry(),WAKE)?);
  Ok(Self{poll,events:Events::with_capacity(256),waker,capacity,inflight,handshake:HANDSHAKE_TIMEOUT,next:1,resources:HashMap::new(),tokens:HashMap::new(),ids:HashMap::new(),dirty:VecDeque::new(),queued:HashSet::new(),completed:vec![]})
 }
 /// Shortens the handshake window; used by tests that must not wait ten seconds.
 #[cfg(test)]
 pub(crate) fn with_handshake_timeout(mut self,window:Duration)->Self{self.handshake=window;self}
 pub fn waker(&self)->WakeHandle{WakeHandle(Arc::clone(&self.waker))}
 pub fn resources(&self)->usize{self.resources.len()}
 pub fn contains(&self,handle:u64)->bool{self.resources.contains_key(&handle)}
 pub fn is_idle(&self,handle:u64)->bool{self.resources.get(&handle).is_some_and(|resource|resource.accepts.is_empty()&&resource.read.is_none()&&resource.write.is_none())}
 /// Interrupt only work still waiting on the socket. Already completed
 /// packets keep their completion, and an active write is never truncated.
 pub fn interrupt_for_shutdown(&mut self,id:u64)->bool{
  let Some(handle)=self.ids.get(&id).copied()else{return false;};
  let Some(resource)=self.resources.get(&handle)else{return false;};
  if resource.accepts.iter().any(|pending|pending.id==id)||resource.read.as_ref().is_some_and(|pending|pending.id==id)&&resource.write.is_none(){self.cancel(id)}else{false}
 }
 fn insert(&mut self,mut socket:Socket,tls:Option<Arc<ServerConfig>>)->io::Result<u64>{
  if self.resources.len()>=self.capacity{return Err(io::Error::new(io::ErrorKind::WouldBlock,"socket capacity reached"));}
  let handle=NEXT_HANDLE.fetch_update(Ordering::Relaxed,Ordering::Relaxed,|id|id.checked_add(1)).map_err(|_|io::Error::other("socket handle exhausted"))?;
  let token=Token(self.next);self.next=self.next.checked_add(1).ok_or_else(||io::Error::other("socket token exhausted"))?;
  match &mut socket{
   Socket::Listener(socket)=>self.poll.registry().register(socket,token,Interest::READABLE)?,
   Socket::Stream(socket)=>{let _=socket.set_nodelay(true);self.poll.registry().register(socket,token,Interest::READABLE.add(Interest::WRITABLE))?;},
   Socket::Tls(session)=>{let _=session.tcp().set_nodelay(true);self.poll.registry().register(session.tcp(),token,Interest::READABLE.add(Interest::WRITABLE))?;},
  }
  let handshake=matches!(socket,Socket::Tls(_)).then(||Instant::now()+self.handshake);
  self.tokens.insert(token,handle);self.resources.insert(handle,Resource{token,socket,tls,handshake,accepts:VecDeque::new(),read:None,write:None,buffer:VecDeque::new()});Ok(handle)
 }
 fn done(&mut self,id:u64,result:io::Result<Value>){self.ids.remove(&id);self.completed.push(Completion{id,result});}
 fn queue(&mut self,handle:u64){if self.resources.contains_key(&handle)&&self.queued.insert(handle){self.dirty.push_back(handle);}}
 fn address(&self,handle:u64,peer:bool)->io::Result<SocketAddr>{
  match &self.resources.get(&handle).ok_or_else(||invalid("unknown or stale socket handle"))?.socket{
   Socket::Listener(socket)if !peer=>socket.local_addr(),
   Socket::Stream(socket)=>if peer{socket.peer_addr()}else{socket.local_addr()},
   Socket::Tls(session)=>if peer{session.transport().peer_addr()}else{session.transport().local_addr()},
   _=>Err(invalid("listener has no peer address")),
  }
 }
 pub fn submit(&mut self,id:u64,request:Request,deadline:Instant)->io::Result<()>{
  self.submit_inner(id,request,Some(deadline))
 }
 /// Only a service's shutdown-aware listener may wait without a deadline.
 /// Capacity, cancellation and TLS handshake deadlines still apply.
 pub fn accept_unbounded(&mut self,id:u64,listener:u64)->io::Result<()>{self.submit_inner(id,Request::Accept(listener),None)}
 fn submit_inner(&mut self,id:u64,request:Request,deadline:Option<Instant>)->io::Result<()>{
  if self.ids.contains_key(&id)||self.completed.iter().any(|done|done.id==id)||self.ids.len()+self.completed.len()>=self.inflight{return Err(io::Error::new(io::ErrorKind::WouldBlock,"socket operation capacity or identity conflict"));}
  if deadline.is_some_and(|at|at<=Instant::now()){return Err(io::Error::new(io::ErrorKind::TimedOut,"socket deadline elapsed"));}
  match request{
   Request::Listen(address)=>{let handle=self.insert(Socket::Listener(TcpListener::bind(address)?),None)?;self.done(id,Ok(Value::Handle(handle)));},
   Request::TlsListen(address,certificate,key)=>{
    let config=ucell_tls::server_config(certificate.as_bytes(),key.as_bytes()).map_err(io::Error::other)?;
    let handle=self.insert(Socket::Listener(TcpListener::bind(address)?),Some(config))?;self.done(id,Ok(Value::Handle(handle)));
   },
   Request::Close(handle)=>{let existed=self.close(handle);self.done(id,Ok(Value::Closed(existed)));},
   Request::LocalAddr(handle)|Request::PeerAddr(handle)=>{let peer=matches!(request,Request::PeerAddr(_));let address=self.address(handle,peer)?;self.done(id,Ok(Value::Address(address.to_string())));},
   request=>{
    let frame_write=matches!(&request,Request::WriteFrame(..));let line_write=matches!(&request,Request::WriteLine(..));
    if let Request::ReadUntil(_,_,delimiter)=&request{if delimiter.is_empty()||delimiter.len()>8{return Err(invalid("read delimiter must be 1..8 bytes"));}}
    let(handle,work)=match request{
     Request::TlsConnect(address,server_name,ca)=>{
      let config=match ca.as_deref(){Some(pem)=>ucell_tls::client_config_with_ca(pem.as_bytes()),None=>ucell_tls::client_config_public()}.map_err(io::Error::other)?;
      let session=ucell_tls::connect(&config,&server_name,TcpStream::connect(address)?).map_err(io::Error::other)?;
      (self.insert(Socket::Tls(Box::new(session)),None)?,Work::Connect)
     },
     Request::Connect(address)=>{let handle=self.insert(Socket::Stream(TcpStream::connect(address)?),None)?;(handle,Work::Connect)},
     Request::Accept(handle)=>(handle,Work::Accept),
     Request::Read(handle,limit)|Request::ReadExact(handle,limit)|Request::ReadFrame(handle,limit)|Request::ReadLine(handle,limit)|Request::ReadUntil(handle,limit,_)=>{
      if limit==0||limit>MAX_BYTES{return Err(invalid("read size must be 1..512KiB"));}
      let mode=match request{Request::ReadExact(..)=>Mode::Exact,Request::ReadFrame(..)=>Mode::Frame{header:[0;4],used:0,length:None},Request::ReadLine(..)=>Mode::Line,Request::ReadUntil(_,_,delimiter)=>Mode::Until(delimiter),_=>Mode::Raw};
      (handle,Work::Read{limit,mode,bytes:Vec::new()})
     },
     Request::Write(handle,bytes)|Request::WriteFrame(handle,bytes)|Request::WriteLine(handle,bytes)=>{
      if bytes.len()>MAX_BYTES{return Err(invalid("write exceeds 512KiB"));}let reported=bytes.len();
      let bytes=if frame_write{let mut framed=(reported as u32).to_be_bytes().to_vec();framed.extend(bytes);framed}
       else if line_write{if bytes.contains(&b'\n'){return Err(invalid("line payload contains LF"));}let mut framed=bytes;framed.push(b'\n');framed}
       else{bytes};
      (handle,Work::Write{bytes,offset:0,reported})
     },_=>unreachable!(),
    };
    let resource=self.resources.get_mut(&handle).ok_or_else(||invalid("unknown or stale socket handle"))?;
    let pending=Pending{id,deadline,work};
    match(&resource.socket,&pending.work){
     (Socket::Listener(_),Work::Accept)=>resource.accepts.push_back(pending),
     (Socket::Stream(_)|Socket::Tls(_),Work::Connect|Work::Write{..})if resource.write.is_none()=>resource.write=Some(pending),
     (Socket::Stream(_)|Socket::Tls(_),Work::Read{..})if resource.read.is_none()&&!resource.write.as_ref().is_some_and(|pending|matches!(pending.work,Work::Connect))=>resource.read=Some(pending),
     _=>return Err(invalid("wrong socket kind or operation direction already busy")),
    }
    self.ids.insert(id,handle);self.queue(handle);
   },
  }Ok(())
 }
 pub fn close(&mut self,handle:u64)->bool{
  let Some(mut resource)=self.resources.remove(&handle)else{return false};self.tokens.remove(&resource.token);self.queued.remove(&handle);
  match &mut resource.socket{
   Socket::Listener(socket)=>{let _=self.poll.registry().deregister(socket);},
   Socket::Stream(socket)=>{let _=self.poll.registry().deregister(socket);},
   Socket::Tls(session)=>{let _=self.poll.registry().deregister(session.tcp());},
  }
  for pending in resource.accepts.into_iter().chain(resource.read).chain(resource.write){self.done(pending.id,Err(closed()));}true
 }
 /// Explicit cancellation has no completion for its own ID; other pending
 /// directions of the retired stream receive a closed result.
 pub fn cancel(&mut self,id:u64)->bool{
  if let Some(index)=self.completed.iter().position(|completion|completion.id==id){
   let completion=self.completed.remove(index);
   if let Ok(Value::Handle(handle))=completion.result{self.close(handle);}
   return true;
  }
  let Some(handle)=self.ids.remove(&id)else{return false;};
  let Some(mut resource)=self.resources.remove(&handle)else{return false;};
  let mut removed=false;let mut stream=false;
  if let Some(index)=resource.accepts.iter().position(|pending|pending.id==id){resource.accepts.remove(index);removed=true;}
  if resource.read.as_ref().is_some_and(|pending|pending.id==id){resource.read=None;removed=true;stream=true;}
  if resource.write.as_ref().is_some_and(|pending|pending.id==id){resource.write=None;removed=true;stream=true;}
  self.resources.insert(handle,resource);
  if !removed{return false;}
  // A cancelled read or write leaves the stream in an unknown position, so the
  // stream is closed instead of being handed back for a repeat.
  if stream{self.close(handle);}
  true
 }
 pub fn poll(&mut self,timeout:Duration)->io::Result<Vec<Completion>>{
  let now=Instant::now();
  // Retire stalled handshakes before anything else so a half-open connection
  // cannot hold a slot, an fd or a peer's patience indefinitely.
  let stalled=self.resources.iter().filter(|(_,resource)|resource.handshake.is_some_and(|at|at<=now)).map(|(handle,_)|*handle).collect::<Vec<_>>();
  for handle in stalled{self.close(handle);}
  let expired=self.resources.values().flat_map(Resource::pending).filter(|pending|pending.deadline.is_some_and(|at|at<=now)).map(|pending|pending.id).collect::<Vec<_>>();
  for id in expired{if self.cancel(id){self.done(id,Err(io::Error::new(io::ErrorKind::TimedOut,"socket deadline elapsed")));}}
  let connecting=self.resources.values().any(|resource|resource.write.as_ref().is_some_and(|pending|matches!(pending.work,Work::Connect)));
  let until=self.resources.values().flat_map(Resource::pending).filter_map(|pending|pending.deadline)
   .chain(self.resources.values().filter_map(|resource|resource.handshake))
   .map(|at|at.saturating_duration_since(now)).min().unwrap_or(timeout);
  let until=if connecting{until.min(CONNECT_RETRY)}else{until};
  let timeout=if self.completed.is_empty()&&self.dirty.is_empty(){timeout.min(until)}else{Duration::ZERO};
  match self.poll.poll(&mut self.events,Some(timeout)){Ok(())=>{},Err(error)if error.kind()==io::ErrorKind::Interrupted=>{},Err(error)=>return Err(error)}
  let ready=self.events.iter().filter_map(|event|self.tokens.get(&event.token()).copied()).collect::<Vec<_>>();for handle in ready{self.queue(handle);}
  // A connect that has not reported yet is retried on the next turn; blocking
  // on an edge that may never arrive would strand the caller.
  if connecting{
   let pending=self.resources.iter().filter(|(_,resource)|resource.write.as_ref().is_some_and(|pending|matches!(pending.work,Work::Connect))).map(|(handle,_)|*handle).collect::<Vec<_>>();
   for handle in pending{self.queue(handle);}
  }
  for _ in 0..self.dirty.len().min(128){let Some(handle)=self.dirty.pop_front()else{break};self.queued.remove(&handle);self.service(handle);}
  Ok(std::mem::take(&mut self.completed))
 }
 fn service(&mut self,handle:u64){
  let Some(mut resource)=self.resources.remove(&handle)else{return};let mut again=false;let mut fatal=false;let mut handshake_done=false;
  match &mut resource.socket{
   Socket::Listener(listener)=>{
    let mut blocked=false;let tls=resource.tls.clone();
    for _ in 0..TURN_CALLS{
     let Some(pending)=resource.accepts.pop_front()else{break};
     if pending.deadline.is_some_and(|at|at<=Instant::now()){self.done(pending.id,Err(io::Error::new(io::ErrorKind::TimedOut,"accept deadline elapsed")));continue;}
     if self.resources.len()+1>=self.capacity{self.done(pending.id,Err(io::Error::new(io::ErrorKind::WouldBlock,"socket capacity reached")));continue;}
     match listener.accept(){
      Ok((socket,_))=>{let result=accept_socket(self,socket,tls.as_ref());self.done(pending.id,result);},
      Err(error)if error.kind()==io::ErrorKind::WouldBlock=>{resource.accepts.push_front(pending);blocked=true;break;},
      Err(error)if error.kind()==io::ErrorKind::Interrupted=>{resource.accepts.push_front(pending);},
      Err(error)=>self.done(pending.id,Err(error)),
     }
    }
    again=!blocked&&!resource.accepts.is_empty();
   },
   Socket::Stream(stream)=>{
    if resource.write.as_ref().is_some_and(|pending|matches!(pending.work,Work::Connect)){
     if let Some(pending)=resource.write.take(){
      let progress=if pending.deadline.is_some_and(|at|at<=Instant::now()){Err(io::Error::new(io::ErrorKind::TimedOut,"socket deadline elapsed"))}else{connect_progress(stream)};
      match progress{Ok(Progress::Complete(_))=>self.done(pending.id,Ok(Value::Handle(handle))),Ok(progress)=>{again|=matches!(progress,Progress::More);resource.write=Some(pending);},Err(error)=>{self.done(pending.id,Err(error));fatal=true;}}
     }
    }
    if !fatal{let(more,failed)=service_io(self,handle,&mut resource.write,&mut resource.read,&mut resource.buffer,stream);again|=more;fatal|=failed;}
   },
   Socket::Tls(session)=>{
    // A client socket is still dialling while its write slot holds Connect:
    // the TLS session exists but nothing has been exchanged yet.
    if resource.write.as_ref().is_some_and(|pending|matches!(pending.work,Work::Connect)){
     if let Some(pending)=resource.write.take(){
      let progress=if pending.deadline.is_some_and(|at|at<=Instant::now()){Err(io::Error::new(io::ErrorKind::TimedOut,"socket deadline elapsed"))}else{
       match connect_progress(session.tcp()){
        // TCP is up, but "connected" would be a lie until the handshake is
        // done, so the handshake is driven to completion here. A certificate
        // or protocol failure therefore surfaces on connect, not on the first
        // write, and an idle client cannot be killed by the handshake window.
        Ok(Progress::Complete(_))=>match session.flush(){
         Ok(())=>if session.is_handshaking(){Ok(Progress::Blocked)}else{Ok(Progress::Complete(Value::Count(0)))},
         Err(error)if matches!(error.kind(),io::ErrorKind::WouldBlock|io::ErrorKind::NotConnected)=>Ok(Progress::Blocked),
         Err(error)=>Err(error),
        },
        other=>other,
       }
      };
      match progress{
       Ok(Progress::Complete(_))=>self.done(pending.id,Ok(Value::Handle(handle))),
       Ok(progress)=>{again|=matches!(progress,Progress::More);resource.write=Some(pending);},
       Err(error)=>{self.done(pending.id,Err(error));fatal=true;},
      }
     }
    }
    if !fatal{let(more,failed)=service_io(self,handle,&mut resource.write,&mut resource.read,&mut resource.buffer,session);again|=more;fatal|=failed;}
    handshake_done= !session.is_handshaking();
   },
  }
  // Once the handshake finished the window no longer applies: an idle
  // connection is the caller's business, not ours.
  if handshake_done{resource.handshake=None;}
  self.resources.insert(handle,resource);
  if fatal{self.close(handle);}else if again{self.queue(handle);}
 }
}
fn connect_progress(stream:&mut TcpStream)->io::Result<Progress>{
 match stream.take_error(){
  Ok(Some(error))=>Err(error),Err(error)=>Err(error),
  Ok(None)=>match stream.peer_addr(){Ok(_)=>{let _=stream.set_nodelay(true);Ok(Progress::Complete(Value::Count(0)))},Err(error)if matches!(error.kind(),io::ErrorKind::WouldBlock|io::ErrorKind::NotConnected)=>Ok(Progress::Blocked),Err(error)=>Err(error)},
 }
}
fn accept_socket(reactor:&mut Reactor,socket:TcpStream,tls:Option<&Arc<ServerConfig>>)->io::Result<Value>{
 match tls{
  Some(config)=>ucell_tls::accept(config,socket).map_err(io::Error::other).and_then(|session|reactor.insert(Socket::Tls(Box::new(session)),None)).map(Value::Handle),
  None=>reactor.insert(Socket::Stream(socket),None).map(Value::Handle),
 }
}
fn service_io<I:Read+Write>(reactor:&mut Reactor,_handle:u64,write_slot:&mut Option<Pending>,read_slot:&mut Option<Pending>,buffer:&mut VecDeque<u8>,io:&mut I)->(bool,bool){
 let mut again=false;let mut fatal=false;
 // Connect is driven by the caller's own readiness check, never by the
 // read/write pump; taking it here would fail with "unsupported write work".
 if write_slot.as_ref().is_some_and(|pending|matches!(pending.work,Work::Write{..})){
  let mut pending=write_slot.take().unwrap();
  let progress=if pending.deadline.is_some_and(|at|at<=Instant::now()){Err(io::Error::new(io::ErrorKind::TimedOut,"socket deadline elapsed"))}else{match &mut pending.work{
   Work::Write{bytes,offset,reported}=>if *offset==bytes.len(){
    // The session accepted every plaintext byte; only the wire may lag, and a
    // blocked flush must stay pending instead of being reported as delivered.
    match io.flush(){Ok(())=>Ok(Progress::Complete(Value::Count(*reported as u64))),Err(error)if matches!(error.kind(),io::ErrorKind::WouldBlock|io::ErrorKind::Interrupted)=>Ok(Progress::Blocked),Err(error)=>Err(error)}
   }else{write(io,bytes,offset,*reported)},
   _=>Err(invalid("unsupported write work on this socket")),
  }};
  match progress{
   Ok(Progress::Complete(value))=>reactor.done(pending.id,Ok(value)),
   Ok(progress)=>{again|=matches!(progress,Progress::More);*write_slot=Some(pending);},
   Err(error)=>{reactor.done(pending.id,Err(error));fatal=true;},
  }
 }
 if !fatal{if let Some(mut pending)=read_slot.take(){
  let Work::Read{limit,mode,bytes}=&mut pending.work else{unreachable!()};
  let progress=if pending.deadline.is_some_and(|at|at<=Instant::now()){Err(io::Error::new(io::ErrorKind::TimedOut,"socket deadline elapsed"))}else{read(io,buffer,*limit,mode,bytes)};
  match progress{Ok(Progress::Complete(value))=>reactor.done(pending.id,Ok(value)),Ok(progress)=>{again|=matches!(progress,Progress::More);*read_slot=Some(pending);},Err(error)=>{reactor.done(pending.id,Err(error));fatal=true;}}
 }}
 (again,fatal)
}
fn write<W:Write>(stream:&mut W,bytes:&[u8],offset:&mut usize,reported:usize)->io::Result<Progress>{
 let start=*offset;
 for _ in 0..TURN_CALLS{
  if *offset==bytes.len(){return Ok(Progress::Complete(Value::Count(reported as u64)));}
  if *offset-start>=TURN_BYTES{return Ok(Progress::More);}
  let end=bytes.len().min(start+TURN_BYTES);
  match stream.write(&bytes[*offset..end]){Ok(0)=>return Err(io::Error::new(io::ErrorKind::WriteZero,"socket write returned zero")),Ok(count)=>*offset+=count,Err(error)if matches!(error.kind(),io::ErrorKind::WouldBlock|io::ErrorKind::NotConnected)=>return Ok(Progress::Blocked),Err(error)if error.kind()==io::ErrorKind::Interrupted=>{},Err(error)=>return Err(error)}
 }Ok(Progress::More)
}
fn read<R:Read>(stream:&mut R,buffer:&mut VecDeque<u8>,limit:usize,mode:&mut Mode,bytes:&mut Vec<u8>)->io::Result<Progress>{
 let mut processed=0usize;let mut scratch=[0u8;8192];
 loop{
  match &*mode{
   Mode::Raw|Mode::Exact if bytes.len()==limit=>return Ok(Progress::Complete(Value::Bytes(std::mem::take(bytes)))),
   Mode::Frame{length:Some(length),..}if bytes.len()==*length=>return Ok(Progress::Complete(Value::Frame(Some(std::mem::take(bytes))))),_=>{},
  }
  if processed>=TURN_BYTES{return Ok(Progress::More);}
  if buffer.is_empty(){match stream.read(&mut scratch){
   Ok(0)=>{
    let clean=bytes.is_empty()&&matches!(mode,Mode::Raw|Mode::Line|Mode::Until(_)|Mode::Frame{used:0,..});
    if !clean{return Err(io::Error::new(io::ErrorKind::UnexpectedEof,"EOF inside a framed or exact read"));}
    return Ok(Progress::Complete(if matches!(mode,Mode::Raw){Value::Bytes(vec![])}else{Value::Frame(None)}));
   },
   Ok(count)=>buffer.extend(&scratch[..count]),
   Err(error)if error.kind()==io::ErrorKind::WouldBlock=>return Ok(Progress::Blocked),
   Err(error)if error.kind()==io::ErrorKind::Interrupted=>continue,
   Err(error)=>return Err(error),
  }}
  match &mut *mode{
   Mode::Frame{header,used,length}if length.is_none()=>{
    let count=(4-*used).min(buffer.len());
    for byte in &mut header[*used..*used+count]{*byte=buffer.pop_front().unwrap();}
    *used+=count;processed+=count;
    if *used==4{let size=u32::from_be_bytes(*header)as usize;if size>limit{return Err(io::Error::new(io::ErrorKind::InvalidData,"frame length exceeds max_bytes"));}*length=Some(size);}
   },
   Mode::Until(delimiter)=>{
    let count=buffer.len().min(TURN_BYTES-processed);let mut taken=0;
    while taken<count{
     let byte=buffer.pop_front().unwrap();bytes.push(byte);taken+=1;
     if bytes.len()>limit{return Err(io::Error::new(io::ErrorKind::InvalidData,"delimiter read exceeds max_bytes"));}
     if bytes.ends_with(&delimiter[..]){return Ok(Progress::Complete(Value::Frame(Some(std::mem::take(bytes)))));}
    }
    processed+=taken;
   },
   Mode::Line=>{
    let newline=buffer.iter().position(|byte|*byte==b'\n');let count=newline.unwrap_or(buffer.len()).min(TURN_BYTES-processed);
    if bytes.len()+count>limit{return Err(io::Error::new(io::ErrorKind::InvalidData,"line exceeds max_bytes"));}bytes.extend(buffer.drain(..count));processed+=count;
    if newline==Some(count){buffer.pop_front();return Ok(Progress::Complete(Value::Frame(Some(std::mem::take(bytes)))));}
   },
   mode=>{
    let desired=match mode{Mode::Frame{length:Some(length),..}=>*length,_=>limit};
    let count=(desired-bytes.len()).min(buffer.len()).min(TURN_BYTES-processed);bytes.extend(buffer.drain(..count));processed+=count;
    if matches!(mode,Mode::Raw){return Ok(Progress::Complete(Value::Bytes(std::mem::take(bytes))));}
   },
  }
 }
}
#[cfg(test)]
#[path="sockets_tests.rs"] mod tests;
