//! Static embedding example. It compiles plans only: no node/VM is started.
use ucell_eval::{Runtime,Mode,Options,evaluate_with_runtime,resident};
fn main()->Result<(),String>{
 let node=ucell_distributed::rpc_node::Config{
  name:"alpha@127.0.0.1".into(),peer:"beta@127.0.0.1".into(),accept:false,
  discovery:"127.0.0.1:45369".parse().unwrap(),local_dev:false,cookie_env:Some("UCELL_RPC_CHECK_ONLY_UNSET".into()),
  setup_timeout:std::time::Duration::from_secs(30),
  listen:"127.0.0.1:0".parse().unwrap(),advertise:None,peer_discovery:None,
  liveness:ucell_distributed::rpc::LivenessConfig::default(),
  discovery_recovery:ucell_distributed::rpc_node::DiscoveryRecovery::default(),
  reconnect:Default::default(),credit:Default::default(),batch:Default::default(),
 };
 node.validate()?;
 let execution=evaluate_with_runtime(include_str!("../../../examples/remote-ref/client.cer"),Mode::Program,Options::default(),Runtime{check_only:true,node:Some(node),..Default::default()})
  .map_err(|errors|format!("{errors:?}"))?;
 if !execution.checked_only{return Err("expected a static result".into());}
 let mut lan=ucell_distributed::rpc_node::Config::new("alpha@host-a","beta@host-b");
 lan.cookie_env=Some("UCELL_RPC_CHECK_ONLY_UNSET".into());
 lan.listen="0.0.0.0:0".parse().unwrap();
 lan.advertise=Some("192.0.2.10:0".parse().unwrap());
 lan.peer_discovery=Some("198.51.100.20:45369".parse().unwrap());
 lan.validate()?;
 let execution=evaluate_with_runtime(include_str!("../../../examples/remote-ref/client-lan.cer"),Mode::Program,Options::default(),Runtime{check_only:true,node:Some(lan),..Default::default()})
  .map_err(|errors|format!("{errors:?}"))?;
 if !execution.checked_only{return Err("LAN configuration must remain check-only".into());}
 let plan=resident::Plan::compile(include_str!("../../../examples/remote-ref/service.cer"),"Counter",resident::Config{
  runtime:Runtime{check_only:true,..Default::default()},..Default::default()
 }).map_err(|errors|format!("{errors:?}"))?;
 if plan.contract().handlers.len()!=5{return Err("expected five typed Handler contracts".into());}
 let client=resident::Plan::compile(include_str!("../../../examples/remote-ref/client.cer"),"Counter",resident::Config{
  runtime:Runtime{check_only:true,..Default::default()},..Default::default()
 }).map_err(|errors|format!("{errors:?}"))?;
 if client.contract().directory_hash!=plan.contract().directory_hash{return Err("client/server Actor contracts differ".into());}
 let linked=resident::Plan::compile(include_str!("../../../examples/remote-link/controller.cer"),"Worker",resident::Config{
  runtime:Runtime{check_only:true,..Default::default()},..Default::default()
 }).map_err(|errors|format!("{errors:?}"))?;
 let target=resident::Plan::compile(include_str!("../../../examples/remote-link/target.cer"),"Worker",resident::Config{
  runtime:Runtime{check_only:true,..Default::default()},..Default::default()
 }).map_err(|errors|format!("{errors:?}"))?;
 if linked.contract().directory_hash!=target.contract().directory_hash{return Err("linked Worker contracts differ".into());}
 println!("remote Ref source and resident schema checked; no node started");
 Ok(())
}
