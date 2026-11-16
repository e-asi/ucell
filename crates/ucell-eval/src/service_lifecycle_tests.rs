use super::*;
use std::sync::{Arc,atomic::AtomicBool};
use ucellc_mir::sum_layout::Value;

#[test]
fn service_lifecycle_arguments_and_shutdown_are_service_scoped_without_io(){
 let context=ucell_nested_vm::process::Context::new(vec!["hello world".into(),"你好".into(),"--json".into()],Arc::new(AtomicBool::new(false))).unwrap();
 let other=ucell_nested_vm::process::Context::default();
 let mut runtime=Runtime::default();runtime.process=context.clone();
 let source=r#"actor Signal{async on @id(1) Notify(){await std::time::sleep_ms(5);await std::process::request_shutdown();}}
 async fn main()->Vec<String>{let values:Vec<String>=await std::env::args();let signal:ActorRef<Signal>=await spawn(Signal);
 await send(signal,Signal::Notify());await std::process::wait_shutdown();assert(await std::process::shutdown_requested());await stop(signal,Signal);return values;}"#;
 let result=evaluate_with_runtime(source,Mode::Program,Options::default(),runtime).unwrap();
 assert_eq!(result.outcome.error,None);assert_eq!(result.outcome.reply,Some(Value::Vector{elements:vec![Value::Text("hello world".into()),Value::Text("你好".into()),Value::Text("--json".into())],capacity:3}));
 assert!(context.requested());assert!(!other.requested());
 assert!(ucell_nested_vm::process::Context::new(vec!["\0".into()],Arc::new(AtomicBool::new(false))).is_err());
 assert!(ucell_nested_vm::process::Context::new(vec!["x".repeat(4097)],Arc::new(AtomicBool::new(false))).is_err());
}
#[test]
fn service_lifecycle_only_controller_can_transfer_and_final_owner_exit_releases_socket(){
 let source=r#"actor Holder{
 async on @id(1) Open()->u64{match await std::net::tcp_listen("127.0.0.1:0"){Ok(socket)=>{return socket;},Err(error)=>{return 0;}}}
 async on @id(2) Give(target:ActorRef<Holder>,socket:u64)->Result<bool,String>{return await controlling_process(target,Holder,socket);}}
 async fn main()->String{
 let first:ActorRef<Holder>=await spawn(Holder);let second:ActorRef<Holder>=await spawn(Holder);let gone:ActorRef<Holder>=await spawn(Holder);
 let socket:u64=await call(first,Holder::Open());assert(socket!=0);
 match await controlling_process(second,Holder,socket){Ok(changed)=>{assert(false);},Err(error)=>{assert(str_contains(error,"current socket controller"));}}
 match await call(first,Holder::Give(second,socket)){Ok(changed)=>{assert(changed);},Err(error)=>{assert(false);}}
 await stop(first,Holder);
 let address:String="";match await std::net::tcp_local_addr(socket){Ok(value)=>{address=value;},Err(error)=>{assert(false);}}
 await stop(gone,Holder);
 match await call(second,Holder::Give(gone,socket)){Ok(changed)=>{assert(false);},Err(error)=>{}}
 await stop(second,Holder);await std::time::sleep_ms(25);
 match await std::net::tcp_local_addr(socket){Ok(value)=>{assert(false);},Err(error)=>{}}
 return address;}"#;
 let mut runtime=Runtime::default();runtime.io=Some(Default::default());
 let result=evaluate_with_runtime(source,Mode::Program,Options::default(),runtime).unwrap();
 assert_eq!(result.outcome.error,None);
 let Some(Value::Text(address))=result.outcome.reply else{panic!("address")};
 let listener=std::net::TcpListener::bind(address).unwrap();drop(listener);
 // Capability/I/O checks still run before VM creation.
 assert!(evaluate(source,Mode::Program,Options::default()).err().unwrap().iter().any(|d|d.code=="E_IO_DISABLED"));
}
