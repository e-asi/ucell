//! Multi-Actor host lifecycle example. Source only in this development batch.
use std::sync::Arc;
use std::time::{Duration,Instant};
use ucell_code_lifetime::CodeImage;
use ucell_nested_vm::{local_actor::Catalog,scheduled_actor::{Service,Config}};
use ucell_runtime::Vm;
fn main(){
 let ast=ucellc_parser::parse(include_str!("../../../local-actors/main.cer")).unwrap();
 let prepared=ucellc_actor::local_actor::prepare(&ast).unwrap();
 let image=Arc::new(CodeImage::new(1,[86;32],1,()));
 let catalog=Arc::new(Catalog::compile(&prepared,Arc::clone(&image)).unwrap());
 let launcher=Arc::clone(&catalog.plans()["Launcher"]);
 let mut vm=Vm::new(2,16).unwrap();
 let mut config=Config{max_actors:16,..Default::default()};
 let deadline=Instant::now()+Duration::from_secs(5);config.frame.deadline=Some(deadline);
 let service=Service::attach_local(&vm,config,catalog,16,None).unwrap();
 let root=service.spawn(launcher,image,8).unwrap();
 let call=root.try_call(1,Vec::new()).unwrap();
 assert!(call.receiver().recv_timeout(Duration::from_secs(5)).unwrap().is_ok());
 // Keep the owner alive while admitted fire-and-forget messages settle.
 // A real host can retain this Service and admit further calls explicitly.
 while service.pending()>0||service.local_stats().unwrap().inflight>0{
  assert!(Instant::now()<deadline);std::thread::sleep(Duration::from_millis(5));
 }
 let (report,stats)=service.shutdown_local_report(call.report()).unwrap();
 assert_eq!(report.output,b"add;7");assert_eq!(stats.failures,0);
 vm.shutdown();
}
