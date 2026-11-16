use super::*;
use ucellc_mir::sum_layout::Value;

#[test]
fn operation_wait_selects_heterogeneous_refs_without_consuming_other_replies(){
 let source=r#"actor A{async on @id(1) Number(ms:u64)->u64{await std::process::wait_shutdown();return 7;}on @id(2) Text()->String{return "ready";}}
 async fn main()->u64{
 let a=await spawn(A);let b=await spawn(A);let slow=await request(a,A::Number(80));
 match await wait_any(vec_from([slow]),0){Ok(value)=>{match value{Some(index)=>{assert(false);},None=>{}}},Err(error)=>{assert(false);}}
 let fast=await request(b,A::Text());
 let refs:Vec<Ref>=vec_from([slow,fast]);
 match await wait_any(clone(refs),1000){Ok(value)=>{match value{Some(index)=>{assert(index==1);},None=>{assert(false);}}},Err(error)=>{assert(false);}}
 match await wait_any(refs,0){Ok(value)=>{match value{Some(index)=>{assert(index==1);},None=>{assert(false);}}},Err(error)=>{assert(false);}}
 match await receive(fast,A::Text,0){Ok(value)=>{match value{Some(text)=>{assert(str_eq(text,"ready"));},None=>{assert(false);}}},Err(error)=>{assert(false);}}
 assert(await cancel_request(slow));assert(!await cancel_request(slow));
 await std::process::request_shutdown();await std::time::sleep_ms(30);
 match await wait_any(vec_from([slow]),0){Ok(value)=>{match value{Some(index)=>{assert(false);},None=>{}}},Err(error)=>{assert(false);}}
 let empty:Vec<Ref>=vec_new();match await wait_any_or_shutdown(empty,10000){Ok(value)=>{match value{Some(index)=>{assert(false);},None=>{}}},Err(error)=>{assert(false);}}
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
 let listener:u64=0;match await std::net::tcp_listen_timeout("127.0.0.1:0",500){{Ok(value)=>{{listener=value;}},Err(error)=>{{assert(false);}}}}
 match await std::net::tcp_accept_timeout(listener,10){{Ok(value)=>{{assert(false);}},Err(error)=>{{}}}}
 match await std::net::tcp_local_addr_timeout(listener,500){{Ok(value)=>{{}},Err(error)=>{{assert(false);}}}}
 let socket:u64=0;match await std::net::tcp_connect_timeout("{address}",500){{Ok(value)=>{{socket=value;}},Err(error)=>{{assert(false);}}}}
 match await std::net::tcp_read_frame_timeout(socket,64,20){{Ok(value)=>{{assert(false);}},Err(error)=>{{}}}}
 match await std::net::tcp_peer_addr(socket){{Ok(value)=>{{assert(false);}},Err(error)=>{{}}}}
 await std::net::tcp_close(listener);return true;}}"#);
 let mut runtime=Runtime::default();runtime.io=Some(Default::default());
 let result=evaluate_with_runtime(&source,Mode::Program,Options::default(),runtime).unwrap();
 assert_eq!(result.outcome.error,None);assert_eq!(result.outcome.reply,Some(Value::Bool(true)));thread.join().unwrap();
}

#[test]
fn operation_wait_expired_file_operation_never_starts_and_regular_file_dns_paths_work(){
 let root=std::env::temp_dir().join(format!("ucell-operation-wait-{}",std::process::id()));std::fs::create_dir_all(&root).unwrap();
 let source=r#"async fn main()->bool{
 match await std::fs::write_text_timeout("never.txt","unwritten",0){Ok(value)=>{assert(false);},Err(error)=>{}}
 match await std::fs::write_text_timeout("message.txt","你好",500){Ok(count)=>{assert(count==6);},Err(error)=>{assert(false);}}
 match await std::fs::read_text_timeout("message.txt",64,500){Ok(text)=>{assert(str_eq(text,"你好"));},Err(error)=>{assert(false);}}
 match await std::net::resolve_timeout("localhost",1234,500){Ok(values)=>{assert(len(values)>0);},Err(error)=>{assert(false);}}
 return true;}"#;
 let mut runtime=Runtime::default();runtime.io=Some(ucell_nested_vm::std_io::Config{root:root.clone(),..Default::default()});
 let result=evaluate_with_runtime(source,Mode::Program,Options::default(),runtime).unwrap();
 assert_eq!(result.outcome.error,None);assert_eq!(result.outcome.reply,Some(Value::Bool(true)));
 assert!(!root.join("never.txt").exists());std::fs::remove_file(root.join("message.txt")).unwrap();std::fs::remove_dir(root).unwrap();
}
