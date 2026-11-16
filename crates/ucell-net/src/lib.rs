//! Portable nonblocking TCP echo/event-loop spike via mio.
//! The readiness-based server remains Mio-driven. Windows also exposes
//! a separate low-level, full-duplex IOCP overlapped send/receive
//! transport; it is not yet the default EchoServer/Wire backend.
// Reactor and IOCP entry points take the full transport context (socket,
// buffers, token, deadline, budgets) in ABI order. Passing it as one struct
// would hide which limit applies to which syscall, so the argument-count
// lint is allowed for this crate only.
#![allow(clippy::too_many_arguments)]
use mio::net::{TcpListener,TcpStream};
use mio::{Events,Interest,Poll,Token,Waker};
use std::collections::{HashMap,VecDeque};
use std::io::{self,Read,Write};
use std::net::{SocketAddr,ToSocketAddrs};
use std::sync::atomic::{AtomicBool,Ordering};
use std::sync::Arc;
use std::time::Duration;
#[cfg(windows)]
pub use ucell_io::windows_iocp::{
    IocpWriter,IocpTransport,IocpEvent,IoDirection,
    SocketId as IocpSocketId,DrainFailure as IocpDrainFailure,
};
#[cfg(windows)]
pub use ucell_io::windows_acceptex::{
    IocpAcceptor,AcceptToken,AcceptedConnection,AcceptOutcome,
    AcceptStats,AcceptDrainFailure,
};
#[cfg(windows)]
pub mod iocp_accept;
#[cfg(windows)]
pub mod iocp_server;
#[cfg(windows)]
pub use iocp_server::{IocpServerPump,PumpEvent};
#[cfg(windows)]
pub mod iocp_actor;
#[cfg(target_os="linux")]
pub mod linux_epoll;
#[cfg(target_os="linux")]
pub mod epoll_actor;
#[cfg(target_os="linux")]
pub mod linux_stream;
#[cfg(target_os="linux")]
pub mod linux_accept;
#[cfg(target_os="linux")]
pub mod linux_server;
#[cfg(target_os="linux")]
pub use linux_accept::{EpollAcceptor,AcceptedSocket as EpollAcceptedSocket};
#[cfg(target_os="linux")]
pub use linux_server::{LinuxServerPump,ServerAccept};

#[cfg(target_os="linux")]
pub use linux_epoll::{
    EpollReactor,EpollToken,EpollInterest,EpollReady,EpollError,
    EpollSocketLease,
};
pub mod write_reactor;
pub mod read_reactor;
pub mod exchange;
pub mod sockets;
pub mod wire_frames;
pub mod wire_replies;
pub mod wire_canonical_replies;
pub mod wire_routed;
pub mod routed_inbox;
pub mod wire_calls;
pub mod wire_client;
pub mod wire_response;
pub mod wire_ingress;
pub mod wire_retry;
pub mod wire_service;
const LISTENER:Token=Token(0);
const WAKE:Token=Token(usize::MAX);
const MAX_BATCH:usize=1024;
const SCRATCH:usize=8192;

/// A thread-safe handle for immediate event-loop shutdown, including
/// when Poll is blocked waiting for OS readiness.
#[derive(Clone)]
pub struct ServerControl{
 stopped:Arc<AtomicBool>,
 waker:Arc<Waker>,
}
impl ServerControl{
 pub fn stop(&self)->io::Result<()>{
  self.stopped.store(true,Ordering::Release);
  self.waker.wake()
 }
 pub fn is_stopped(&self)->bool{self.stopped.load(Ordering::Acquire)}
}
struct Connection{
 stream:TcpStream,
 queued:VecDeque<u8>,
 closed_by_peer:bool,
}
pub struct EchoServer{
 poll:Poll,
 control:ServerControl,
 listener:TcpListener,
 sessions:HashMap<Token,Connection>,
 next_token:usize,
 max_connections:usize,
 max_queued_bytes:usize,
}
impl EchoServer{
 pub fn bind<A:ToSocketAddrs>(addr:A,max_connections:usize,max_queued_bytes:usize)
 ->io::Result<Self>{
  if max_connections==0||max_queued_bytes==0{
   return Err(io::Error::new(io::ErrorKind::InvalidInput,"capacity cannot be zero"));
  }
  let address=addr.to_socket_addrs()?.next()
   .ok_or_else(||io::Error::new(io::ErrorKind::InvalidInput,"no address"))?;
  let poll=Poll::new()?;
  let mut listener=TcpListener::bind(address)?;
  poll.registry().register(&mut listener,LISTENER,Interest::READABLE)?;
  let waker=Arc::new(Waker::new(poll.registry(),WAKE)?);
  let control=ServerControl{stopped:Arc::new(AtomicBool::new(false)),waker};
  Ok(Self{poll,control,listener,sessions:HashMap::new(),next_token:1,
   max_connections,max_queued_bytes})
 }
 pub fn local_addr(&self)->io::Result<SocketAddr>{self.listener.local_addr()}
 pub fn control(&self)->ServerControl{self.control.clone()}
 pub fn connections(&self)->usize{self.sessions.len()}
 fn accept(&mut self)->io::Result<()>{
  loop{
   let (mut stream,_peer)=match self.listener.accept(){
    Ok(v)=>v,
    Err(e) if e.kind()==io::ErrorKind::WouldBlock=>return Ok(()),
    Err(e)=>return Err(e),
   };
   if self.sessions.len()>=self.max_connections{continue;}
   if self.next_token==usize::MAX{
    return Err(io::Error::other("token exhaustion; generation-safe reuse required"));
   }
   let token=Token(self.next_token);self.next_token+=1;
   stream.set_nodelay(true)?;
   self.poll.registry().register(&mut stream,token,Interest::READABLE)?;
   self.sessions.insert(token,Connection{stream,queued:VecDeque::new(),closed_by_peer:false});
  }
 }
 fn service(&mut self,token:Token,readable:bool,writable:bool)->io::Result<()>{
  let Some(conn)=self.sessions.get_mut(&token) else{return Ok(());};
  let mut close=false;
  if readable&&!conn.closed_by_peer{
   let mut scratch=[0u8;SCRATCH];
   loop{
    match conn.stream.read(&mut scratch){
     Ok(0)=>{conn.closed_by_peer=true;break;}
     Ok(n)=>{
      if conn.queued.len().checked_add(n).is_none_or(|len|len>self.max_queued_bytes){
       // fail closed on exceeded budget; never grow memory without bound
       close=true;break;
      }
      conn.queued.extend(&scratch[..n]);
      // Mio readiness is potentially edge-triggered. Drain a readable
      // stream through WouldBlock rather than leaving pending bytes
      // unobserved after a short successful read.
     }
     Err(e) if e.kind()==io::ErrorKind::WouldBlock=>break,
     Err(e) if e.kind()==io::ErrorKind::Interrupted=>continue,
     Err(_)=>{close=true;break;}
    }
   }
  }
  if !close&&(writable||!conn.queued.is_empty()){
   while !conn.queued.is_empty(){
    let bytes=conn.queued.make_contiguous();
    match conn.stream.write(bytes){
     Ok(0)=>{close=true;break;}
     Ok(n)=>{conn.queued.drain(..n);},
     Err(e) if e.kind()==io::ErrorKind::WouldBlock=>break,
     Err(e) if e.kind()==io::ErrorKind::Interrupted=>continue,
     Err(_)=>{close=true;break;}
    }
   }
  }
  if !close&&conn.closed_by_peer&&conn.queued.is_empty(){close=true;}
  if close{
   if let Some(mut conn)=self.sessions.remove(&token){
    self.poll.registry().deregister(&mut conn.stream)?;
   }
  }else{
   let interest=if conn.queued.is_empty(){Interest::READABLE}
    else{Interest::READABLE.add(Interest::WRITABLE)};
   self.poll.registry().reregister(&mut conn.stream,token,interest)?;
  }
  Ok(())
 }
 /// Runs with the explicit control handle, using a blocking OS poll
 /// instead of timer-based stop checks. ServerControl::stop() wakes it.
 pub fn run(&mut self)->io::Result<()>{
  self.event_loop(None)
 }
 /// Compatibility API for applications with an existing external flag.
 /// The flag has no Waker, so a short timeout still bounds stop latency.
 pub fn run_until(&mut self,stop:&AtomicBool)->io::Result<()>{
  self.event_loop(Some(stop))
 }
 fn event_loop(&mut self,external_stop:Option<&AtomicBool>)->io::Result<()>{
  let mut events=Events::with_capacity(MAX_BATCH);
  while !self.control.is_stopped()&&
   !external_stop.is_some_and(|flag|flag.load(Ordering::Acquire)){
   let timeout=external_stop.map(|_|Duration::from_millis(50));
   self.poll.poll(&mut events,timeout)?;
   for event in events.iter(){
    if event.token()==WAKE{continue;}
    if event.token()==LISTENER{self.accept()?;}
    else{self.service(event.token(),event.is_readable(),event.is_writable())?;}
   }
  }
  for (_token,mut conn) in self.sessions.drain(){
   let _=self.poll.registry().deregister(&mut conn.stream);
  }
  Ok(())
 }
}
#[cfg(test)]
mod tests{
 use super::*;
 use std::{net::TcpStream as StdStream,sync::Arc,thread};
 #[test]
 fn control_handle_wakes_idle_blocking_poller(){
  let mut server=EchoServer::bind("127.0.0.1:0",2,4096).unwrap();
  let control=server.control();
  let worker=thread::spawn(move||server.run());
  control.stop().unwrap();
  worker.join().unwrap().unwrap();
  assert!(control.is_stopped());
 }
 #[test]
 fn echo_and_shutdown(){
  let mut server=EchoServer::bind("127.0.0.1:0",10,65536).unwrap();
  let addr=server.local_addr().unwrap();
  let stop=Arc::new(AtomicBool::new(false));let flag=stop.clone();
  let worker=thread::spawn(move||server.run_until(&flag));
  let mut socket=StdStream::connect(addr).unwrap();
  socket.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
  socket.write_all(b"test").unwrap();
  let mut reply=[0;4];socket.read_exact(&mut reply).unwrap();
  assert_eq!(&reply,b"test");
  stop.store(true,Ordering::Release);
  worker.join().unwrap().unwrap();
 }
}
