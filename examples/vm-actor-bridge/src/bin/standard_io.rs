//! File and raw TCP Actor embedding. This development batch compiles this
//! source, without running it, writing data files or starting a server.
use std::sync::Arc;
use std::time::{Duration,SystemTime,UNIX_EPOCH};
use std::io::{Read,Write};
use std::net::TcpListener;
use ucell_code_lifetime::CodeImage;
use ucell_nested_vm::{async_actor::Plan,scheduled_actor::{Service,Config,Call},std_io};
use ucell_runtime::Vm;
use ucellc_mir::sum_layout::Value;

fn receive(plan:&Plan,id:u32,call:Call)->Value{
 let wire=call.receiver().recv_timeout(Duration::from_secs(5)).unwrap().unwrap();
 let shape=plan.contract().handlers.iter().find(|handler|handler.id==id).unwrap().output.as_ref().unwrap();
 ucellc_actor::nested_contract::decode_typed(shape,&wire).unwrap()
}
fn main(){
 let ast=ucellc_parser::parse(include_str!("../../../async-io/main.cer")).unwrap();
 let plan=Arc::new(Plan::compile(&ast,"IoService",1).unwrap());
 let suffix=SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
 let root=std::env::temp_dir().join(format!("ucell-io-{}-{suffix}",std::process::id()));
 std::fs::create_dir(&root).unwrap();
 let mut vm=Vm::new(2,4).unwrap();
 let service=Service::attach_with_io(&vm,Config::default(),std_io::Config{root:root.clone(),..Default::default()}).unwrap();
 let actor=service.spawn(Arc::clone(&plan),Arc::new(CodeImage::new(1,[84;32],1,())),8).unwrap();
 let saved=actor.try_call(1,vec![Value::Text("message.txt".into()),Value::Text("hello".into())]).unwrap();
 assert_eq!(receive(&plan,1,saved),Value::Ok(Box::new(Value::U64(5))));
 let loaded=actor.try_call(2,vec![Value::Text("message.txt".into())]).unwrap();
 assert_eq!(receive(&plan,2,loaded),Value::Ok(Box::new(Value::Text("hello".into()))));

 // The protocol writes the whole request, half-closes the write direction,
 // then reads the peer response through EOF. No framing or DNS is implied.
 let listener=TcpListener::bind("127.0.0.1:0").unwrap();let address=listener.local_addr().unwrap();
 let peer=std::thread::spawn(move||{
  let (mut stream,_)=listener.accept().unwrap();
  stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
  stream.set_write_timeout(Some(Duration::from_secs(5))).unwrap();
  let mut request=Vec::new();stream.read_to_end(&mut request).unwrap();assert_eq!(request,b"ping");
  stream.write_all(b"pong").unwrap();
 });
 let exchanged=actor.try_call(3,vec![Value::Text(address.to_string()),Value::Bytes(b"ping".to_vec().into())]).unwrap();
 assert_eq!(receive(&plan,3,exchanged),Value::Ok(Box::new(Value::Bytes(b"pong".to_vec().into()))));
 peer.join().unwrap();assert_eq!(actor.snapshot().0,3);
 vm.shutdown();
 std::fs::remove_file(root.join("message.txt")).unwrap();std::fs::remove_dir(root).unwrap();
}
