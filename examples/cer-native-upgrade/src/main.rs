//! End-to-end SOURCE-ONLY .cer V1/V2 native guest upgrade demonstration.
//! Uses a publicly known DEVELOPMENT signing key; no production security claim.
//! Run only with trusted libraries produced by ucellc actor-build.
use std::collections::{BTreeMap,HashMap};
use std::env;
use std::fs;
use std::io::{BufRead,BufReader,Write};
use std::net::{TcpListener,TcpStream};
use std::path::Path;
use std::sync::{Arc,atomic::{AtomicU64,Ordering}};
use std::thread;
use std::time::Duration;
use ed25519_dalek::SigningKey;
use ucell_app::{self,VersionedActorRef};
use ucell_arb::{sign,verify,Bundle,Entry};
use ucell_wire::{MessageCatalog,WireRegistry};
use ucell_release::ReleaseManager;
use ucell_schema::{decode,Field,Kind,Schema,Value};
type Result<T>=std::result::Result<T,String>;
fn schema(version:u32)->Schema{
 let mut fields=vec![Field{id:1,name:"gold".into(),kind:Kind::I64,default:Some(Value::I64(0))}];
 if version==2{
  fields.push(Field{id:2,name:"energy".into(),kind:Kind::U64,default:Some(Value::U64(100))});
 }
 // Must match compiler deterministic Actor type ID.
 let mut h=sha2::Sha256::new();
 use sha2::Digest;
 h.update(b"ucell.Actor.type_id.v1\0");
 h.update(b"game\0Player");
 let digest:[u8;32]=h.finalize().into();
 let type_id=u128::from_le_bytes(digest[..16].try_into().expect("sha256"));
 Schema{type_id,version,fields}
}
static NEXT_REQUEST:AtomicU64=AtomicU64::new(1);
fn send_wire(
 actor:&VersionedActorRef,registry:&Arc<WireRegistry>,
 actor_type_id:u128,version:u32,handler_id:u32,args:&[Value]
)->Result<Value>{
 let parameters=Value::Record(args.iter().enumerate()
  .map(|(i,value)|((i+1) as u32,value.clone())).collect());
 let request_id=NEXT_REQUEST.fetch_add(1,Ordering::Relaxed) as u128;
 let wire=registry.prepare(actor_type_id,version,handler_id,request_id,parameters)
  .map_err(|e|format!("wire prepare: {e:?}"))?;
 actor.call_wire(wire,registry.clone(),Duration::from_secs(2))
  .map_err(|e|format!("wire dispatch: {e:?}"))
}
fn trusted_catalog(
 signed:&[u8],keys:&HashMap<String,ed25519_dalek::VerifyingKey>,
 counter:u64
)->Result<MessageCatalog>{
 let verified=verify(signed,keys,counter).map_err(|e|format!("verify: {e:?}"))?;
 let entry=verified.bundle().entries.get("metadata/message-catalog.bin")
  .ok_or_else(||"signed package has no message-catalog.bin".to_string())?;
 if entry.kind!=2{return Err("message catalog must be a resource entry".into());}
 let catalog=MessageCatalog::decode(&entry.bytes)
  .map_err(|e|format!("message catalog: {e:?}"))?;
 if catalog.version as u64!=counter{return Err("message version / release counter mismatch".into());}
 Ok(catalog)
}
fn sign_guest(path:&Path,catalog_path:&Path,version:u32,key:&SigningKey,target:&str)->Result<Vec<u8>>{
 let entry=if cfg!(windows){"native/player.dll"}else{"native/player.so"};
 let bytes=fs::read(path).map_err(|e|e.to_string())?;
 let catalog=fs::read(catalog_path).map_err(|e|e.to_string())?;
 sign(&Bundle{
  manifest:format!("app=Player\nversion={version}\n").into_bytes(),
  target:target.into(),abi_major:1,
  entries:BTreeMap::from([
   (entry.into(),Entry{kind:1,bytes}),
   ("metadata/message-catalog.bin".into(),Entry{kind:2,bytes:catalog}),
  ]),
 },key,"EXAMPLE-CER-ONLY",version as u64).map_err(|e|format!("{e:?}"))
}
fn server(listener:TcpListener,actor:VersionedActorRef,
 registry:Arc<WireRegistry>,type_id:u128)->Result<()>{
 let (mut stream,_)=listener.accept().map_err(|e|e.to_string())?;
 let mut input=BufReader::new(stream.try_clone().map_err(|e|e.to_string())?);
 loop{
  let mut line=String::new();
  if input.read_line(&mut line).map_err(|e|e.to_string())?==0{break;}
  let command=line.trim();
  if command=="QUIT"{break;}
  let response=if command=="VERSION"{Ok(Value::I64(actor.version() as i64))}
  else if command=="GOLD"{send_wire(&actor,&registry,type_id,1,2,&[])}
  else if command=="ENERGY"{send_wire(&actor,&registry,type_id,2,3,&[])}
  else if let Some(amount)=command.strip_prefix("ADD "){
   let n=amount.parse::<i64>().map_err(|e|e.to_string())?;
   send_wire(&actor,&registry,type_id,1,1,&[Value::I64(n)])
  }else{Err("invalid command".into())};
  let result=match response{
   Ok(Value::I64(value))=>value.to_string(),
   Ok(Value::U64(value))=>value.to_string(),
   Ok(other)=>format!("{other:?}"),
   Err(error)=>format!("ERROR {error}"),
  };
  stream.write_all(format!("{result}\n").as_bytes()).map_err(|e|e.to_string())?;
 }
 Ok(())
}
fn roundtrip(stream:&mut TcpStream,input:&mut BufReader<TcpStream>,command:&str)->Result<String>{
 stream.write_all(format!("{command}\n").as_bytes()).map_err(|e|e.to_string())?;
 let mut line=String::new();
 if input.read_line(&mut line).map_err(|e|e.to_string())?==0{
  return Err("TCP unexpectedly closed".into());
 }
 Ok(line.trim().into())
}
fn main_impl()->Result<()>{
 let args:Vec<String>=env::args().collect();
 if args.len()!=6 {
  return Err("Usage: cer-native-upgrade V1_LIBRARY V2_LIBRARY V1_INITIAL_STATE.bin V1_MESSAGE_CATALOG.bin V2_MESSAGE_CATALOG.bin".into());
 }
 let signer=SigningKey::from_bytes(&[83;32]);
 let target=format!("{}-{}",env::consts::ARCH,env::consts::OS);
 let cache=env::temp_dir().join(format!("ucell-cer-demo-{}",std::process::id()));
 let trusted=HashMap::from([
  ("EXAMPLE-CER-ONLY".to_string(),signer.verifying_key())
 ]);
 let manager=ReleaseManager::open(&cache,trusted.clone(),target.clone(),1,4)
  .map_err(|e|format!("{e:?}"))?;
 let entry=if cfg!(windows){"native/player.dll"}else{"native/player.so"};
 let data1=sign_guest(Path::new(&args[1]),Path::new(&args[4]),1,&signer,&target)?;
 let data2=sign_guest(Path::new(&args[2]),Path::new(&args[5]),2,&signer,&target)?;
 let first_catalog=trusted_catalog(&data1,&trusted,1)?;
 let second_catalog=trusted_catalog(&data2,&trusted,2)?;
 let type_id=schema(1).type_id;
 if first_catalog.actor_type_id!=type_id||
    second_catalog.actor_type_id!=type_id{
  return Err("signed wire Actor type does not match expected native schema".into());
 }
 let registry=Arc::new(WireRegistry::from_catalogs(&[first_catalog,second_catalog])
  .map_err(|e|format!("catalog compatibility: {e:?}"))?);
 let release1=manager.prepare(&data1,entry,1,schema(1))
  .map_err(|e|format!("prepare v1: {e:?}"))?;
 let first=manager.activate(release1).map_err(|e|format!("activate v1: {e:?}"))?;
 let initial=decode(&fs::read(&args[3]).map_err(|e|e.to_string())?)
  .map_err(|e|format!("decode initial state: {e:?}"))?;
 let runtime=ucell_runtime::Runtime::new(2,32).map_err(|e|format!("{e:?}"))?;
 let actor=ucell_app::spawn(&runtime,1024,first,initial)
  .map_err(|e|format!("spawn: {e:?}"))?;
 let listener=TcpListener::bind("127.0.0.1:0").map_err(|e|e.to_string())?;
 let addr=listener.local_addr().map_err(|e|e.to_string())?;
 let remote=actor.clone();
 let wire_registry=registry.clone();
 let worker=thread::spawn(move||server(listener,remote,wire_registry,type_id));
 let mut client=TcpStream::connect(addr).map_err(|e|e.to_string())?;
 client.set_read_timeout(Some(Duration::from_secs(5))).map_err(|e|e.to_string())?;
 let mut reader=BufReader::new(client.try_clone().map_err(|e|e.to_string())?);
 assert_eq!(roundtrip(&mut client,&mut reader,"ADD 50")?,"50");
 assert_eq!(roundtrip(&mut client,&mut reader,"GOLD")?,"50");
 assert_eq!(roundtrip(&mut client,&mut reader,"VERSION")?,"1");
 let release2=manager.prepare(&data2,entry,2,schema(2))
  .map_err(|e|format!("prepare v2: {e:?}"))?;
 manager.activate(release2).map_err(|e|format!("activate v2: {e:?}"))?;
 manager.migrate_actor(&actor,release2).map_err(|e|format!("migrate: {e:?}"))?;
 assert_eq!(roundtrip(&mut client,&mut reader,"VERSION")?,"2");
 assert_eq!(roundtrip(&mut client,&mut reader,"GOLD")?,"50");
 assert_eq!(roundtrip(&mut client,&mut reader,"ENERGY")?,"100");
 assert_eq!(roundtrip(&mut client,&mut reader,"ADD 5")?,"55");
 client.write_all(b"QUIT\n").map_err(|e|e.to_string())?;
 worker.join().map_err(|_|"server panicked")??;
 // Retention depends on outstanding GuestProgram and CodeImage strong pins.
 let removed=manager.retire_unused();
 println!("cer native upgrade OK; same TCP; gold=55 energy=100; retired={}",removed.len());
 Ok(())
}
fn main(){if let Err(error)=main_impl(){eprintln!("{error}");std::process::exit(1);}}
