//! Diagnostic only: fixed-size echo, isolating blocking TCP and Mio readiness.
use std::{io::{Read,Write},net::{TcpListener,TcpStream},sync::{Arc,Barrier},thread,time::{Duration,Instant}};
use mio::{Events,Interest,Poll,Token};
struct Socket {plain:TcpStream, reactor:Option<(mio::net::TcpStream,Poll,Events)>, _clones:Vec<TcpStream>}
impl Socket {
 fn new(plain:TcpStream,mode:usize)->Self {
  plain.set_nodelay(true).unwrap();
  let clones=if mode==2{(0..3).map(|_|plain.try_clone().unwrap()).collect()}else{vec![]};
  let reactor=if mode>0{plain.set_nonblocking(true).unwrap();let mut socket=mio::net::TcpStream::from_std(plain.try_clone().unwrap());let poll=Poll::new().unwrap();poll.registry().register(&mut socket,Token(1),Interest::READABLE).unwrap();Some((socket,poll,Events::with_capacity(8)))}else{None};
  Self{plain,reactor,_clones:clones}
 }
 fn read(&mut self,mut data:&mut[u8])->bool {
  while !data.is_empty(){
   let result=if let Some((socket,_,_))=&mut self.reactor{socket.read(data)}else{self.plain.read(data)};
   match result{Ok(0)=>return false,Ok(n)=>data=&mut data[n..],Err(e)if e.kind()==std::io::ErrorKind::WouldBlock=>{let (_,poll,events)=self.reactor.as_mut().unwrap();poll.poll(events,Some(Duration::from_secs(2))).unwrap();},Err(e)if e.kind()==std::io::ErrorKind::Interrupted=>{},Err(e)=>panic!("{e}")}
  }true
 }
 fn write(&mut self,data:&[u8])->u128{let start=Instant::now();self.plain.write_all(data).unwrap();start.elapsed().as_nanos()}
}
fn main(){for round in 1..=2{for mode in 0..3{
 let listen=TcpListener::bind("127.0.0.1:0").unwrap();let address=listen.local_addr().unwrap();let barrier=Arc::new(Barrier::new(2));let other=barrier.clone();
 let server=thread::spawn(move||{let mut socket=Socket::new(listen.accept().unwrap().0,mode);other.wait();let mut count=0;let mut nanos=0;let mut data=[0;256];while socket.read(&mut data){nanos+=socket.write(&data);count+=1;}(count,nanos)});
 let mut socket=Socket::new(TcpStream::connect(address).unwrap(),mode);barrier.wait();let start=Instant::now();let mut count=0;let mut nanos=0;let mut data=[0x5a;256];
 while start.elapsed()<Duration::from_millis(1500){data[..8].copy_from_slice(&(count as u64).to_le_bytes());nanos+=socket.write(&data);let mut reply=[0;256];assert!(socket.read(&mut reply));assert_eq!(reply,data);count+=1;}
 let seconds=start.elapsed().as_secs_f64();socket.plain.shutdown(std::net::Shutdown::Both).unwrap();let(sc,sn)=server.join().unwrap();assert_eq!(sc,count);
 println!("{{\"round\":{round},\"mode\":{mode},\"completed\":{count},\"per_second\":{},\"client_write_us\":{},\"server_write_us\":{}}}",count as f64/seconds,nanos as f64/count as f64/1000.,sn as f64/count as f64/1000.);
}}}
