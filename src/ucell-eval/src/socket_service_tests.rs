use super::*;
use std::{io::{Read,Write},net::TcpListener,time::{Duration,Instant}};
fn config()->resident::Config{let mut config=resident::Config::default();config.runtime.io=Some(ucell_nested_vm::std_io::Config::default());config}
fn value(session:&mut resident::Session,source:&str)->ucellc_mir::sum_layout::Value{let result=session.request(source).unwrap();assert_eq!(result.outcome.error,None);result.outcome.reply.unwrap()}
#[test]
fn cer_service_socket_handles_are_vm_scoped_and_actor_stop_closes_owned_listener(){
 use ucellc_mir::sum_layout::Value;
 let source=r#"actor SocketOwner{async on Open()->u64{case await std::net::tcp_listen("127.0.0.1:0") of Ok(socket) -> begin return socket; end; Err(error) -> begin return 0; end end}}
 actor Control{state{owner:Option<ActorRef<SocketOwner>>=None}
 async on Open()->u64{owner:ActorRef<SocketOwner>=await spawn(SocketOwner);state.owner=Some(owner);return await call(owner,SocketOwner::Open());}
 async on Address(socket:u64)->Result<String,String>{return await std::net::tcp_local_addr(socket);}
 async on Stop(){case clone(state.owner) of Some(owner) -> begin await stop(owner,SocketOwner);state.owner=None; end; None -> begin end end}}"#;
 let mut a=resident::Plan::compile(source,"Control",config()).unwrap().start().unwrap();let mut b=resident::Plan::compile(source,"Control",config()).unwrap().start().unwrap();
 let Value::U64(handle)=value(&mut a,"Open()")else{panic!("handle")};assert_ne!(handle,0);
 let Value::U64(other)=value(&mut b,"Open()")else{panic!("handle")};assert_ne!(other,handle);
 assert!(matches!(value(&mut b,&format!("Address({handle})")),Value::Err(_)));
 let Value::Ok(address)=value(&mut a,&format!("Address({handle})"))else{panic!("address")};let Value::Text(address)=*address else{panic!("String")};
 let result=a.request("Stop()").unwrap();assert_eq!(result.outcome.error,None);
 let until=Instant::now()+Duration::from_secs(1);loop{match TcpListener::bind(&address){Ok(listener)=>{drop(listener);break;},Err(_)=>{assert!(Instant::now()<until,"stopped owner leaked listener");std::thread::sleep(Duration::from_millis(2));}}}
 assert!(matches!(value(&mut a,&format!("Address({handle})")),Value::Err(_)));a.shutdown();b.shutdown();
}
#[test]
fn cer_service_existing_file_and_exchange_effects_share_the_socket_driver(){
 use ucellc_mir::sum_layout::Value;
 let root=std::env::temp_dir().join(format!("ucell-cer-service-{}-{}",std::process::id(),std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));std::fs::create_dir(&root).unwrap();
 let mut config=config();config.runtime.io.as_mut().unwrap().root=root.clone();
 let source=r#"actor Io{
 async on Save()->Result<String,String>{await std::fs::write_text("message.txt","kept");return await std::fs::read_text("message.txt",64);}
 async on Exchange(address:String)->Result<Binary,String>{return await std::net::tcp_exchange(address,<<112,105,110,103>>,64);}}"#;
 let mut session=resident::Plan::compile(source,"Io",config).unwrap().start().unwrap();assert_eq!(value(&mut session,"Save()"),Value::Ok(Box::new(Value::Text("kept".into()))));
 let listener=TcpListener::bind("127.0.0.1:0").unwrap();let address=listener.local_addr().unwrap();let peer=std::thread::spawn(move||{let(mut socket,_)=listener.accept().unwrap();socket.set_read_timeout(Some(Duration::from_secs(2))).unwrap();let mut bytes=vec![];socket.read_to_end(&mut bytes).unwrap();assert_eq!(bytes,b"ping");socket.write_all(b"pong").unwrap();});
 assert_eq!(value(&mut session,&format!("Exchange(\"{address}\")")),Value::Ok(Box::new(Value::Bytes(b"pong".to_vec().into()))));peer.join().unwrap();session.shutdown();std::fs::remove_file(root.join("message.txt")).unwrap();std::fs::remove_dir(root).unwrap();
}
