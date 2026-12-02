//! Explicit multi-entry service and bounded deployment commands.
use std::{collections::{BTreeMap,BTreeSet},path::{Path,PathBuf},time::{Duration,Instant},io::Write};
use crate::{resident::{self,PublicationGroup,CohortMember,RemoteContinuation},release_agent::ReleaseAgent};
use ucell_distributed::{node::{NodeName,NodeIdentity},rpc::{self,Incoming,IncomingKind,Answer},release::{self,Action,Phase,Reply,CoordinatorPhase},manager::{NodeManager,ManagerConfig,PeerLease},discovery::DiscoveryClient,cookie::Cookie,transport::PeerConnection};
type Result<T>=std::result::Result<T,String>;
#[path="publish_config.rs"] mod config;
#[path="publish_host.rs"] mod host;
#[path="publish_client.rs"] mod client;
const HELP:&str="ucell publish serve NODE.conf [--check] [--max-atoms N]\nucell publish apply BATCH.conf [--check]\nucell publish request BATCH.conf NODE EXPORT ENTRY 'Handler(constants)' --bundle FILE.arb --schema-version N\n\nNode config: UCELL-PUBLISH-NODE-1 header, node/coordinator/discovery/cookie_env/scope/bundle/candidate, repeated trust=ID|PUBFILE and entry=ENTRY|EXPORT|INSTANCES.\nBatch config: UCELL-PUBLISH-BATCH-1 header, node/discovery/cookie_env/bundle, repeated trust=ID|PUBFILE and participant=NODE|SCOPE|DISCOVERY. Paths are relative to the config file.\nAll output is NDJSON. --check validates signatures and plans without VMs, credentials or sockets.";
fn diagnostics(errors:Vec<crate::Diagnostic>)->String{errors.into_iter().map(|error|format!("{}: {}",error.code,error.message)).collect::<Vec<_>>().join("; ")}
fn emit(event:&str,fields:&[(&str,String)])->Result<()>{
 let mut json=super::Json::new();json.raw("{\"event\":").map_err(|_|"output limit")?;json.string(event).map_err(|_|"output limit")?;
 for(key,value)in fields{json.raw(",").map_err(|_|"output limit")?;json.string(key).map_err(|_|"output limit")?;json.raw(":").map_err(|_|"output limit")?;json.string(value).map_err(|_|"output limit")?;}
 json.raw("}").map_err(|_|"output limit")?;let mut out=std::io::stdout().lock();writeln!(out,"{}",json.text).and_then(|()|out.flush()).map_err(|error|error.to_string())
}
fn manager(config:&config::Common,peer_discovery:Option<std::net::SocketAddr>)->Result<NodeManager>{
 let identity=NodeIdentity::fresh(NodeName::parse(&config.node).map_err(|error|error.to_string())?).map_err(|error|error.to_string())?;
 let cookie=cookie(config)?;
 let mut settings=ManagerConfig::shared_secret(identity,cookie,config.listen).map_err(|error|error.to_string())?;
 settings.advertise=config.advertise;settings.connect_timeout=config.setup;settings.accept_timeout=config.setup;
 let discovery=DiscoveryClient::with_timeout(config.discovery,config.setup).map_err(|error|error.to_string())?;
 let peers=DiscoveryClient::for_queries(peer_discovery.unwrap_or(config.discovery),config.setup).map_err(|error|error.to_string())?;
 NodeManager::bind_with_peer_discovery(settings,discovery,peers).map_err(|error|error.to_string())
}
fn cookie(config:&config::Common)->Result<Cookie>{let mut secret=std::env::var(&config.cookie_env).map_err(|_|"cookie environment variable missing or not UTF-8")?.into_bytes();let cookie=Cookie::new(&secret);secret.fill(0);cookie.map_err(|_|"cookie must contain 16..512 bytes".into())}
pub(super) fn apply_upgrade(config: &Path, bundle: PathBuf, release: [u8;32]) -> Result<()> {
 let mut batch = config::Batch::load(config)?;
 batch.common.bundle = bundle;
 client::apply(batch, false, Some(release))
}
pub(super) fn run(args:&[String])->i32{
 if args.is_empty()||args.iter().any(|argument|argument=="--help"){println!("{HELP}");return 0;}
 let result=(||{
  let command=args.first().map(String::as_str).unwrap();let file=args.get(1).ok_or(HELP)?;
  match command{
   "serve"|"apply"=>{
    let mut check=false;let mut limit=None;let mut flags=args[2..].iter();
    while let Some(flag)=flags.next(){
     match flag.as_str(){
      "--check" if !check=>check=true,
      "--max-atoms" if command=="serve"&&limit.is_none()=>{
       let number=flags.next().ok_or("--max-atoms requires a positive integer")?.parse::<usize>().map_err(|_|"invalid --max-atoms")?;
       ucellc_mir::atom::validate_limit(number).map_err(|e|e.to_string())?;limit=Some(number);
      },
      _=>return Err(HELP.into()),
     }
    }
    if let Some(limit)=limit{ucellc_mir::atom::configure_limit(limit).map_err(|e|e.to_string())?;}
    if command=="serve"{host::run(config::Node::load(Path::new(file))?,check)}else{client::apply(config::Batch::load(Path::new(file))?,check,None)}
   },
   "request"=>client::request(args),_=>Err(HELP.into()),
  }
 })();
 match result{Ok(())=>0,Err(message)=>{let _=emit("error",&[("message",message)]);1}}
}
