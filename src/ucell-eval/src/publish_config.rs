use super::*;
use std::net::SocketAddr;
pub(super) struct Common{pub node:String,pub discovery:SocketAddr,pub listen:SocketAddr,pub advertise:Option<SocketAddr>,pub cookie_env:String,pub setup:Duration,pub bundle:PathBuf,pub trusted:Vec<(String,PathBuf)>,pub minimum:u64}
pub(super) struct Entry{pub key:String,pub export:String,pub instances:usize}
pub(super) struct Node{pub common:Common,pub coordinator:NodeName,pub coordinator_discovery:SocketAddr,pub scope:String,pub candidate:PathBuf,pub entries:Vec<Entry>,pub exit_after:Option<u64>}
pub(super) struct Participant{pub node:NodeName,pub scope:String,pub discovery:SocketAddr}
pub(super) struct Batch{pub common:Common,pub participants:Vec<Participant>,pub drain:Duration,pub request:Duration,pub total:Duration}
fn valid(value:&str)->bool{!value.is_empty()&&value.len()<=128&&!value.chars().any(char::is_control)}
fn identifier(value:&str)->bool{valid(value)&&value.bytes().all(|byte|byte.is_ascii_alphanumeric()||matches!(byte,b'_'|b'-'))}
struct Fields{values:BTreeMap<String,Vec<String>>,base:PathBuf}
impl Fields{
 fn load(file:&Path,header:&str)->Result<Self>{
  let bytes=crate::spawn::bounded_file(file,64*1024).map_err(diagnostics)?;let text=std::str::from_utf8(&bytes).map_err(|_|"config must be UTF-8")?;
  let mut lines=text.trim_start_matches('\u{feff}').lines();if lines.next()!=Some(header){return Err(format!("expected {header} header"));}
  let mut values=BTreeMap::<String,Vec<String>>::new();
  for(index,line)in lines.enumerate(){let line=line.trim();if line.is_empty()||line.starts_with('#'){continue;}let(key,value)=line.split_once('=').ok_or_else(||format!("config line {} requires key=value",index+2))?;
   let(key,value)=(key.trim(),value.trim());if key.is_empty()||value.is_empty(){return Err("empty config key/value".into());}values.entry(key.into()).or_default().push(value.into());
  }Ok(Self{values,base:file.parent().unwrap_or(Path::new(".")).into()})
 }
 fn many(&mut self,key:&str)->Vec<String>{self.values.remove(key).unwrap_or_default()}
 fn optional(&mut self,key:&str)->Result<Option<String>>{let mut values=self.many(key);if values.len()>1{return Err(format!("duplicate {key}"));}Ok(values.pop())}
 fn one(&mut self,key:&str)->Result<String>{self.optional(key)?.ok_or_else(||format!("missing {key}"))}
 fn number(&mut self,key:&str,default:u64,max:u64)->Result<u64>{let value=self.optional(key)?.map_or(Ok(default),|value|value.parse::<u64>().map_err(|_|format!("invalid {key}")))?;if value==0||value>max{return Err(format!("{key} must be 1..{max}"));}Ok(value)}
 fn file(&mut self,key:&str)->Result<PathBuf>{let value=self.one(key)?;Ok(self.base.join(value))}
 fn finish(self)->Result<()>{if let Some(key)=self.values.keys().next(){Err(format!("unknown config key {key}"))}else{Ok(())}}
 fn common(&mut self)->Result<Common>{
  let node=self.one("node")?;NodeName::parse(&node).map_err(|error|error.to_string())?;
  let discovery=self.optional("discovery")?.unwrap_or_else(||"127.0.0.1:45369".into()).parse::<SocketAddr>().map_err(|_|"invalid discovery")?;
  DiscoveryClient::with_timeout(discovery,Duration::from_secs(1)).map_err(|error|error.to_string())?;
  let listen=self.optional("listen")?.unwrap_or_else(||"127.0.0.1:0".into()).parse::<SocketAddr>().map_err(|_|"invalid listen")?;
  ucell_distributed::discovery::validate_endpoint(listen,true,true).map_err(|error|error.to_string())?;
  let advertise=self.optional("advertise")?.map(|value|value.parse::<SocketAddr>().map_err(|_|"invalid advertise")).transpose()?;
  if let Some(address)=advertise{ucell_distributed::discovery::validate_endpoint(address,false,true).map_err(|error|error.to_string())?;if listen.is_ipv4()!=address.is_ipv4(){return Err("listen/advertise address families differ".into());}}
  else if listen.ip().is_unspecified(){return Err("wildcard listener requires advertise".into());}
  let cookie_env=self.one("cookie_env")?;if !identifier(&cookie_env){return Err("invalid cookie_env variable name".into());}
  let setup=Duration::from_millis(self.number("setup_ms",30000,60000)?);let minimum=self.number("minimum_counter",1,u64::MAX)?;
  let bundle=self.file("bundle")?;let mut trusted=vec![];let mut keys=BTreeSet::new();
  for value in self.many("trust"){let(id,file)=value.split_once('|').ok_or("trust requires ID|PUBFILE")?;if !identifier(id)||!keys.insert(id.to_string()){return Err("invalid or duplicate trust ID".into());}trusted.push((id.into(),self.base.join(file)));}
  if trusted.is_empty()||trusted.len()>16{return Err("requires 1..16 trust keys".into());}
  Ok(Common{node,discovery,listen,advertise,cookie_env,setup,bundle,trusted,minimum})
 }
}
impl Node{
 pub fn load(file:&Path)->Result<Self>{
  let mut fields=Fields::load(file,"UCELL-PUBLISH-NODE-1")?;let common=fields.common()?;let coordinator=NodeName::parse(&fields.one("coordinator")?).map_err(|error|error.to_string())?;
  if coordinator.as_str()==common.node{return Err("coordinator must be another node".into());}
  let coordinator_discovery=fields.optional("coordinator_discovery")?.map(|value|value.parse::<SocketAddr>().map_err(|_|"invalid coordinator_discovery")).transpose()?.unwrap_or(common.discovery);
  DiscoveryClient::for_queries(coordinator_discovery,common.setup).map_err(|error|error.to_string())?;
  let scope=fields.one("scope")?;if !valid(&scope){return Err("invalid scope".into());}let candidate=fields.file("candidate")?;
  let mut entries=vec![];let mut keys=BTreeSet::new();let mut exports=BTreeSet::new();let mut total=0;
  for value in fields.many("entry"){let parts=value.split('|').collect::<Vec<_>>();if parts.len()!=3||!identifier(parts[0])||!valid(parts[1]){return Err("entry requires ENTRY|EXPORT|INSTANCES".into());}
   let instances=parts[2].parse::<usize>().map_err(|_|"invalid instances")?;if instances==0||instances>64||!keys.insert(parts[0].to_string()){return Err("invalid instances or duplicate entry".into());}
   for index in 0..instances{let name=if instances==1{parts[1].to_string()}else{format!("{}.{}",parts[1],index+1)};if !valid(&name)||!exports.insert(name){return Err("duplicate or overlong generated export".into());}}
   total+=instances;entries.push(Entry{key:parts[0].into(),export:parts[1].into(),instances});
  }
  if entries.is_empty()||entries.len()>16||total>64{return Err("requires 1..16 entries, at most 64 total instances".into());}
  let exit_after=fields.optional("exit_after_releases")?.map(|value|value.parse::<u64>().map_err(|_|"invalid exit_after_releases")).transpose()?;if exit_after==Some(0){return Err("exit_after_releases must be positive".into());}
  fields.finish()?;Ok(Self{common,coordinator,coordinator_discovery,scope,candidate,entries,exit_after})
 }
}
impl Batch{
 pub fn load(file:&Path)->Result<Self>{
  let mut fields=Fields::load(file,"UCELL-PUBLISH-BATCH-1")?;let common=fields.common()?;let mut participants=vec![];let mut names=BTreeSet::new();
  for value in fields.many("participant"){let parts=value.split('|').collect::<Vec<_>>();if parts.len()!=3||!valid(parts[1]){return Err("participant requires NODE|SCOPE|DISCOVERY".into());}
   let node=NodeName::parse(parts[0]).map_err(|error|error.to_string())?;let discovery=parts[2].parse::<SocketAddr>().map_err(|_|"invalid participant discovery")?;DiscoveryClient::for_queries(discovery,common.setup).map_err(|error|error.to_string())?;
   if node.as_str()==common.node||!names.insert(node.clone()){return Err("duplicate or self participant".into());}participants.push(Participant{node,scope:parts[1].into(),discovery});
  }if participants.is_empty()||participants.len()>16{return Err("requires 1..16 distinct participant nodes".into());}
  let drain=Duration::from_millis(fields.number("drain_ms",30000,3600000)?);let request=Duration::from_millis(fields.number("request_ms",1000,60000)?);let total=Duration::from_millis(fields.number("total_ms",60000,86400000)?);
  if total<drain+request{return Err("total_ms must cover drain_ms + request_ms".into());}fields.finish()?;Ok(Self{common,participants,drain,request,total})
 }
}
#[cfg(test)]
mod tests{
 use super::*;
 struct File(PathBuf);
 impl File{fn new(text:&str)->Self{let reference=release::Reference::fresh().unwrap();let path=std::env::temp_dir().join(format!("ucell-publish-config-{:x}-{}.conf",reference.parts()[0],reference.parts()[2]));std::fs::write(&path,text).unwrap();Self(path)}}
 impl Drop for File{fn drop(&mut self){let _=std::fs::remove_file(&self.0);}}
 fn common()->String{"node=deployer@localhost\ncookie_env=COOKIE\nbundle=releases/new.arb\ntrust=publisher|keys/public.key\n".into()}
 #[test]
 fn publish_config_batch_resolves_relative_paths_and_rejects_ambiguous_fields(){
  let valid=format!("UCELL-PUBLISH-BATCH-1\n{}participant=beta@localhost|services|127.0.0.1:45369\n",common());let file=File::new(&valid);let batch=Batch::load(&file.0).unwrap();
  assert_eq!(batch.common.bundle,file.0.parent().unwrap().join("releases/new.arb"));assert_eq!(batch.participants.len(),1);
  for extra in ["unknown=1\n","node=other@localhost\n","participant=beta@localhost|different|127.0.0.1:45369\n","total_ms=1\n","participant=deployer@localhost|self|127.0.0.1:45369\n"]{let bad=File::new(&(valid.clone()+extra));assert!(Batch::load(&bad.0).is_err(),"{extra}");}
 }
 #[test]
 fn publish_config_multi_entry_rejects_export_collisions_and_capacity(){
  let valid="UCELL-PUBLISH-NODE-1\nnode=beta@localhost\ncoordinator=deployer@localhost\ncookie_env=COOKIE\nbundle=old.arb\ncandidate=new.arb\ntrust=publisher|public.key\nscope=services\nentry=counter|workers|2\nentry=ledger|ledger|1\n";
  let file=File::new(valid);assert_eq!(Node::load(&file.0).unwrap().entries.len(),2);
  for extra in ["entry=other|workers.1|1\n","entry=counter|more|1\n","entry=other|extra|64\n","exit_after_releases=0\n"]{let bad=File::new(&(valid.to_string()+extra));assert!(Node::load(&bad.0).is_err(),"{extra}");}
 }
}
