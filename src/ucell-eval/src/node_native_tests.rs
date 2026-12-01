use super::*;
use std::path::PathBuf;
fn node()->ucell_distributed::rpc_node::Config{
 let mut node=ucell_distributed::rpc_node::Config::new("alpha@127.0.0.1","beta@127.0.0.1");
 node.cookie_env=Some("UCELL_F4_CHECK_ONLY_UNSET".into());node
}
fn directory(name:&str)->PathBuf{PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("../../target/f4-static-{}-{name}",std::process::id()))}
#[test]
fn frozen_node_native_owned_and_attached_residents_check_without_credentials_or_artifacts(){
 let source="actor Context{on Name()->String{return node_name();}}";
 for attached in [false,true]{
  let path=directory(if attached{"attached"}else{"owned"});assert!(!path.exists());
  let mut config=resident::Config{attached_node:attached,..Default::default()};config.runtime.check_only=true;
  config.runtime.native=Some(ucell_nested_vm::native_segments::Config::new(path.clone()));
  if !attached{config.runtime.node=Some(node());}
  let plan=resident::Plan::compile(source,"Context",config).unwrap();assert!(plan.check_only());assert!(!path.exists());
 }
}
#[test]
fn frozen_node_reference_service_optional_remote_branch_checks_local_and_node_native(){
 for connected in [false,true]{
  let path=directory(if connected{"http-node"}else{"http-local"});let mut runtime=Runtime{check_only:true,io:Some(Default::default()),service:Some(ServiceConfig{control_handlers:vec!["Server::Run".into(),"Worker::Run".into()],..Default::default()}),..Default::default()};
  runtime.native=Some(ucell_nested_vm::native_segments::Config::new(path.clone()));if connected{runtime.node=Some(node());runtime.schema_version=2;}
  let checked=evaluate_with_runtime(include_str!("../../../examples/http-service/main.cer"),Mode::Program,Options::default(),runtime).unwrap();
  assert!(checked.checked_only);assert!(!path.exists());
 }
 let plain=evaluate_with_runtime(include_str!("../../../examples/http-service/main.cer"),Mode::Program,Options::default(),Runtime{check_only:true,io:Some(Default::default()),..Default::default()}).unwrap();assert!(plain.checked_only);
 // Finite programs still require explicit transport configuration.
 let errors=evaluate_with_runtime("actor Echo{on Ping()->u64{return 1;}}fn main(){remote(Echo,\"beta@127.0.0.1\",\"echo\");}",Mode::Program,Options::default(),Runtime{check_only:true,..Default::default()}).err().unwrap();
 assert!(errors.iter().any(|e|e.code=="E_NODE_DISABLED"));
}
#[test]
fn frozen_node_native_export_rejects_nested_shared_and_function_values(){
 for source in [
  "actor Target{on Ping()->u64{return 1;}}struct Envelope{value:Option<ActorRef<Target>>}actor Leaky{on Echo(value:Envelope)->Envelope{return value;}}",
  "actor Leaky{on Echo(value:Fn<u64,u64>)->Fn<u64,u64>{return value;}}",
 ]{
  let mut config=resident::Config{attached_node:true,..Default::default()};config.runtime.check_only=true;
  config.runtime.native=Some(ucell_nested_vm::native_segments::Config::new(directory("capabilities")));
  let plan=resident::Plan::compile(source,"Leaky",config).unwrap();
  let errors=asynchronous::validate_remote_handler(plan.contract(),1).unwrap_err();
  assert!(errors.iter().any(|e|e.code=="E_REMOTE_CAPABILITY"));
 }
}
