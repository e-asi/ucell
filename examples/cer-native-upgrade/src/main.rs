//! End-to-end SOURCE-ONLY .cer V1/V2 native guest upgrade demonstration.
//! Uses a publicly known DEVELOPMENT signing key; no production security claim.
//! Run only with trusted libraries produced by ucellc actor-build.
use std::collections::{BTreeMap,HashMap};
use std::env;
use std::fs;
use std::io::{BufRead,BufReader,Write};
use std::net::{TcpListener,TcpStream};
use std::path::Path;
use std::sync::Arc;
use std::thread;
use std::time::Duration;
use ed25519_dalek::SigningKey;
use ucell_app::{self,VersionedActorRef};
use ucell_arb::{sign,Bundle,Entry};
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
fn message(name:&str,args:&[Value])->Value{
 let mut record=BTreeMap::from([(0,Value::Text(name.to_string()))]);
 for (index,value) in args.iter().enumerate(){
  record.insert((index+1) as u32,value.clone());
 }
 Value::Record(record)
}
fn sign_guest(path:&Path,version:u32,key:&SigningKey,target:&str)->Result<Vec<u8>>{
 let entry=if cfg!(windows){"native/player.dll"}else{"native/player.so"};
 let bytes=fs::read(path).map_err(|e|e.to_string())?;
 sign(&Bundle{
  manifest:format!("app=Player\nversion={version}\n").into_bytes(),
  target:target.into(),abi_major:1,
  entries:BTreeMap::from([(entry.into(),Entry{kind:1,bytes})]),
 },key,"EXAMPLE-CER-ONLY",version as u64).map_err(|e|format!("{e:?}"))
}
fn server(listener:TcpListener,actor:VersionedActorRef)->Result<()>{
 let (mut stream,_)=listener.accept().map_err(|e|e.to_string())?;
 let mut input=BufReader::new(stream.try_clone().map_err(|e|e.to_string())?);
 loop{
  let mut line=String::new();
  if input.read_line(&mut line).map_err(|e|e.to_string())?==0{break;}
  let command=line.trim();
  if command=="QUIT"{break;}
  let response=if command=="VERSION"{Ok(Value::I64(actor.version() as i64))}
  else if command=="GOLD"{actor.call(message("GetGold",&[]),Duration::from_secs(2))
   .map_err(|e|format!("{e:?}"))}
  else if command=="ENERGY"{actor.call(message("GetEnergy",&[]),Duration::from_secs(2))
   .map_err(|e|format!("{e:?}"))}
  else if let Some(amount)=command.strip_prefix("ADD "){
   let n=amount.parse::<i64>().map_err(|e|e.to_string())?;
   actor.call(message("Deposit",&[Value::I64(n)]),Duration::from_secs(2))
    .map_err(|e|format!("{e:?}"))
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
 if args.len()!=4 {
  return Err("Usage: cer-native-upgrade V1_LIBRARY V2_LIBRARY V1_INITIAL_STATE.bin".into());
 }
 let signer=SigningKey::from_bytes(&[83;32]);
 let target=format!("{}-{}",env::consts::ARCH,env::consts::OS);
 let cache=env::temp_dir().join(format!("ucell-cer-demo-{}",std::process::id()));
 let manager=ReleaseManager::open(&cache,HashMap::from([
  ("EXAMPLE-CER-ONLY".to_string(),signer.verifying_key())
 ]),target.clone(),1,4).map_err(|e|format!("{e:?}"))?;
 let entry=if cfg!(windows){"native/player.dll"}else{"native/player.so"};
 let data1=sign_guest(Path::new(&args[1]),1,&signer,&target)?;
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
 let worker=thread::spawn(move||server(listener,remote));
 let mut client=TcpStream::connect(addr).map_err(|e|e.to_string())?;
 client.set_read_timeout(Some(Duration::from_secs(5))).map_err(|e|e.to_string())?;
 let mut reader=BufReader::new(client.try_clone().map_err(|e|e.to_string())?);
 assert_eq!(roundtrip(&mut client,&mut reader,"ADD 50")?,"50");
 assert_eq!(roundtrip(&mut client,&mut reader,"GOLD")?,"50");
 assert_eq!(roundtrip(&mut client,&mut reader,"VERSION")?,"1");
 let data2=sign_guest(Path::new(&args[2]),2,&signer,&target)?;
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
