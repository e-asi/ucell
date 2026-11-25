use super::*;
use ucellc_mir::sum_layout::Value;
#[test]
fn frozen_service_exact_body_read_shutdown_is_recoverable_and_closes_both_paths(){
 use std::{net::TcpListener,io::{Read,Write},time::Duration,sync::{Arc,atomic::AtomicBool}};
 let listener=TcpListener::bind("127.0.0.1:0").unwrap();let address=listener.local_addr().unwrap();
 let context=ucell_nested_vm::process::Context::new(vec![],Arc::new(AtomicBool::new(false))).unwrap();
 let signal=context.clone();
 let peer=std::thread::spawn(move||{
  let(mut first,_)=listener.accept().unwrap();let(mut second,_)=listener.accept().unwrap();let(third,_)=listener.accept().unwrap();
  third.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
  for socket in [&mut first,&mut second]{socket.set_read_timeout(Some(Duration::from_secs(3))).unwrap();socket.write_all(b"a").unwrap();}
  std::thread::sleep(Duration::from_millis(50));signal.request_shutdown();
  for mut socket in [first,second,third]{let mut data=[0;1];match socket.read(&mut data){Ok(0)=>{},Err(e)if matches!(e.kind(),std::io::ErrorKind::ConnectionReset|std::io::ErrorKind::ConnectionAborted)=>{},other=>panic!("shutdown did not close the stream: {other:?}")}}
 });
 let source=format!(r#"fn main()->Result<bool,String>{{
 first=std::net::tcp_connect("{address}")?;second=std::net::tcp_connect("{address}")?;third=std::net::tcp_connect("{address}")?;
 case std::net::tcp_read_exact_or_shutdown_timeout(first,4,5000) of Ok(bytes) -> begin assert(false); end; Err(error) -> begin assert(str_contains(error,"shutting down")); end end
 case std::net::tcp_peer_addr(first) of Ok(address) -> begin assert(false); end; Err(error) -> begin end end
 case std::net::tcp_read_exact_or_shutdown_timeout(second,4,5000) of Ok(bytes) -> begin assert(false); end; Err(error) -> begin assert(str_contains(error,"shutting down")); end end
 case std::net::tcp_read_or_shutdown_timeout(third,4,5000) of Ok(bytes) -> begin assert(false); end; Err(error) -> begin assert(str_contains(error,"shutting down")); end end
 case std::net::tcp_peer_addr(second) of Ok(address) -> begin assert(false); end; Err(error) -> begin end end
 return Ok(true);}}"#);
 let runtime=Runtime{io:Some(Default::default()),process:context,..Default::default()};
 let result=evaluate_with_runtime(&source,Mode::Program,Options::default(),runtime).unwrap();
 assert_eq!(result.outcome.error,None,"{:?}",result.outcome);assert_eq!(result.outcome.reply,Some(Value::Ok(Box::new(Value::Bool(true)))));peer.join().unwrap();
}

#[test]
fn operation_wait_selects_heterogeneous_refs_without_consuming_other_replies(){
 let source=r#"actor A{async on Number(ms:u64)->u64{await std::process::wait_shutdown();return 7;}on Text()->String{return "ready";}}
 async fn main()->u64{
 a=await spawn(A);b=await spawn(A);slow=await request(a,A::Number(80));
 case await wait_any(vec_from([slow]),0) of Ok(value) -> begin case value of Some(index) -> begin assert(false); end; None -> begin end end end; Err(error) -> begin assert(false); end end
 fast=await request(b,A::Text());
 refs:Vec<Ref>=vec_from([slow,fast]);
 case await wait_any(clone(refs),1000) of Ok(value) -> begin case value of Some(index) -> begin assert(index==1); end; None -> begin assert(false); end end end; Err(error) -> begin assert(false); end end
 case await wait_any(refs,0) of Ok(value) -> begin case value of Some(index) -> begin assert(index==1); end; None -> begin assert(false); end end end; Err(error) -> begin assert(false); end end
 case await receive(fast,A::Text,0) of Ok(value) -> begin case value of Some(text) -> begin assert(str_eq(text,"ready")); end; None -> begin assert(false); end end end; Err(error) -> begin assert(false); end end
 assert(await cancel_request(slow));assert(not await cancel_request(slow));
 await std::process::request_shutdown();await std::time::sleep_ms(30);
 case await wait_any(vec_from([slow]),0) of Ok(value) -> begin case value of Some(index) -> begin assert(false); end; None -> begin end end end; Err(error) -> begin assert(false); end end
 empty:Vec<Ref>=vec_new();case await wait_any_or_shutdown(empty,10000) of Ok(value) -> begin case value of Some(index) -> begin assert(false); end; None -> begin end end end; Err(error) -> begin assert(false); end end
 await stop(a,A);await stop(b,A);return 1;}"#;
 let result=evaluate(source,Mode::Program,Options::default()).unwrap();
 assert_eq!(result.outcome.error,None);assert_eq!(result.outcome.reply,Some(Value::U64(1)));
}

#[test]
fn operation_wait_socket_timeout_is_recoverable_accept_survives_and_partial_stream_closes(){
 use std::{net::TcpListener,io::{Read,Write},time::Duration};
 let peer=TcpListener::bind("127.0.0.1:0").unwrap();let address=peer.local_addr().unwrap();
 let thread=std::thread::spawn(move||{
  let(mut socket,_)=peer.accept().unwrap();socket.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
  socket.write_all(&[0,0]).unwrap();let mut byte=[0];assert_eq!(socket.read(&mut byte).unwrap(),0);
 });
 let source=format!(r#"async fn main()->bool{{
 listener:u64=0;case await std::net::tcp_listen_timeout("127.0.0.1:0",500) of Ok(value) -> begin listener=value; end; Err(error) -> begin assert(false); end end
 case await std::net::tcp_accept_timeout(listener,10) of Ok(value) -> begin assert(false); end; Err(error) -> begin end end
 case await std::net::tcp_local_addr_timeout(listener,500) of Ok(value) -> begin end; Err(error) -> begin assert(false); end end
 socket:u64=0;case await std::net::tcp_connect_timeout("{address}",500) of Ok(value) -> begin socket=value; end; Err(error) -> begin assert(false); end end
 case await std::net::tcp_set_nodelay_timeout(socket,false,500) of Ok(changed) -> begin assert(changed); end; Err(error) -> begin assert(false); end end
 case await std::net::tcp_nodelay(socket) of Ok(enabled) -> begin assert(not enabled); end; Err(error) -> begin assert(false); end end
 case await std::net::tcp_nodelay(listener) of Ok(enabled) -> begin assert(false); end; Err(error) -> begin end end
 case await std::net::tcp_read_frame_timeout(socket,64,20) of Ok(value) -> begin assert(false); end; Err(error) -> begin end end
 case await std::net::tcp_peer_addr(socket) of Ok(value) -> begin assert(false); end; Err(error) -> begin end end
 await std::net::tcp_close(listener);return true;}}"#);
 let runtime=Runtime{io:Some(Default::default()),..Default::default()};
 let result=evaluate_with_runtime(&source,Mode::Program,Options::default(),runtime).unwrap();
 assert_eq!(result.outcome.error,None);assert_eq!(result.outcome.reply,Some(Value::Bool(true)));thread.join().unwrap();
}

#[test]
fn operation_wait_expired_file_operation_never_starts_and_regular_file_dns_paths_work(){
 let root=std::env::temp_dir().join(format!("ucell-operation-wait-{}",std::process::id()));std::fs::create_dir_all(&root).unwrap();
 let source=r#"import std_fs;
async fn main()->bool{
 case await std::fs::write_text_timeout("never.txt","unwritten",0) of Ok(value) -> begin assert(false); end; Err(error) -> begin end end
 case await std::fs::write_text_timeout("message.txt","你好",500) of Ok(count) -> begin assert(count==6); end; Err(error) -> begin assert(false); end end
 case await std_fs:read_text("message.txt") of Ok(text) -> begin assert(str_eq(text,"你好")); end; Err(error) -> begin assert(false); end end
 case await std_fs:read("message.txt") of Ok(bytes) -> begin assert(len(bytes)==6); end; Err(error) -> begin assert(false); end end
 case await std::fs::size_timeout("message.txt",500) of Ok(count) -> begin assert(count==6); end; Err(error) -> begin assert(false); end end
 case await std::fs::read_text_timeout("message.txt",64,500) of Ok(text) -> begin assert(str_eq(text,"你好")); end; Err(error) -> begin assert(false); end end
 case await std::fs::append_text("message.txt","!") of Ok(count) -> begin assert(count==1); end; Err(error) -> begin assert(false); end end
 case await std::fs::append_timeout("message.txt",<<0,255>>,500) of Ok(count) -> begin assert(count==2); end; Err(error) -> begin assert(false); end end
 case await std::fs::read_range("message.txt",6,2) of Ok(part) -> begin assert(len(part)==2); assert(part[0]==33); assert(part[1]==0); end; Err(error) -> begin assert(false); end end
 case await std::fs::read_range_timeout("message.txt",8,4,500) of Ok(part) -> begin assert(len(part)==1); assert(part[0]==255); end; Err(error) -> begin assert(false); end end
 case await std::fs::read_range("message.txt",12,4) of Ok(part) -> begin assert(len(part)==0); end; Err(error) -> begin assert(false); end end
 case await std::fs::size("../other") of Ok(count) -> begin assert(false); end; Err(error) -> begin end end
 start=await std::time::monotonic_us();
 assert((await std::time::monotonic_us())>=start);
 assert((await std::time::unix_ms())>0);
 case await std::net::resolve_timeout("localhost",1234,500) of Ok(values) -> begin assert(len(values)>0); end; Err(error) -> begin assert(false); end end
 return true;}"#;
 let runtime=Runtime{io:Some(ucell_nested_vm::std_io::Config{root:root.clone(),..Default::default()}),..Default::default()};
 let result=evaluate_with_runtime(source,Mode::Program,Options::default(),runtime).unwrap();
 assert_eq!(result.outcome.error,None);assert_eq!(result.outcome.reply,Some(Value::Bool(true)));
 assert!(!root.join("never.txt").exists());std::fs::remove_file(root.join("message.txt")).unwrap();std::fs::remove_dir(root).unwrap();
}
