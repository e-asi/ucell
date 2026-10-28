//! Local development S0 spike: signed .arb -> verified stage -> OS loader ->
//! native CodeImage -> Actor dispatch -> live TCP -> native V2 state migration.
//! A fixed DEV KEY is embedded to make the scenario reproducible. NEVER use
//! this signing identity in production or treat it as a trusted publisher.
use std::collections::{BTreeMap,HashMap};
use std::env;
use std::fs;
use std::io::{BufRead,BufReader,Write};
use std::net::{TcpListener,TcpStream};
use std::path::{Path,PathBuf};
use std::sync::Arc;
use std::thread;
use std::time::Duration;
use ed25519_dalek::SigningKey;
use ucell_app::{self,GuestProgram,VersionedActorRef};
use ucell_arb::{sign,verify,Bundle,Entry};
use ucell_cache::ImageCache;
use ucell_code_lifetime::CodeImage;
use ucell_schema::{Field,Kind,Schema,Value};

type DemoResult<T> = Result<T,String>;

fn schema(version:u32)->Schema {
 let mut fields=vec![Field{id:1,name:"gold".into(),kind:Kind::I64,default:None}];
 if version==2 {
  fields.push(Field{id:2,name:"energy".into(),kind:Kind::U64,default:Some(Value::U64(100))});
 }
 Schema{type_id:10001,version,fields}
}
fn stage_native(
 cache:&ImageCache,library_file:&Path,version:u32,signing:&SigningKey,target:&str
)->DemoResult<Arc<CodeImage>> {
 let kind=if cfg!(windows){"guest.dll"}else{"guest.so"};
 let resource_name=format!("native/{kind}");
 let native=fs::read(library_file).map_err(|e|e.to_string())?;
 let bundle=Bundle{
  manifest:format!("app=ucell-demo\nversion={version}\n").into_bytes(),
  target:target.to_string(),abi_major:1,
  entries:BTreeMap::from([(resource_name.clone(),Entry{kind:1,bytes:native})]),
 };
 // Production MUST use a separately provisioned signing identity and trust
 // policy; this intentionally uses a development-only deterministic key.
 let bytes=sign(&bundle,signing,"EXAMPLE-ONLY-UNTRUSTED",version as u64)
  .map_err(|e|format!("sign: {e:?}"))?;
 let trusted=HashMap::from([("EXAMPLE-ONLY-UNTRUSTED".into(),signing.verifying_key())]);
 let verified=verify(&bytes,&trusted,version as u64)
  .map_err(|e|format!("verify: {e:?}"))?;
 let staged=cache.stage(&verified,&resource_name,target)
  .map_err(|e|format!("stage: {e:?}"))?;
 // SAFETY: this is a local development demo. Host controls file paths and
 // generated code, pre-verifies bytes, and uses a private, versioned cache.
 // In untrusted deployments, dependency closure and path races must be
 // hardened before invoking native code.
 unsafe {
  ucell_loader::image_from_trusted_native(
   version as u64,staged.release_id,version,&staged.path,staged.sha256
  ).map_err(|e|format!("load: {e:?}"))
 }
}
fn serve(actor:VersionedActorRef,listener:TcpListener)->DemoResult<()> {
 let (mut stream,_)=listener.accept().map_err(|e|e.to_string())?;
 let mut reader=BufReader::new(stream.try_clone().map_err(|e|e.to_string())?);
 loop {
  let mut line=String::new();
  let n=reader.read_line(&mut line).map_err(|e|e.to_string())?;
  if n==0||line.trim()=="QUIT"{break;}
  let trimmed=line.trim();
  let answer=if trimmed=="VERSION"{actor.version().to_string()}
  else {
   let message=if trimmed=="GOLD"{Ok(Value::Text("gold".into()))}
    else if let Some(delta)=trimmed.strip_prefix("ADD "){
     delta.parse::<i64>().map(Value::I64).map_err(|e|e.to_string())
    }else{Err("unknown command".into())};
   match message{
    Ok(message)=>match actor.call(message,Duration::from_secs(2)){
     Ok(Value::I64(n))=>n.to_string(),
     Ok(other)=>format!("{other:?}"),
     Err(err)=>format!("ERROR {err:?}"),
    },
    Err(err)=>format!("ERROR {err}"),
   }
  };
  stream.write_all(format!("{answer}\n").as_bytes()).map_err(|e|e.to_string())?;
 }
 Ok(())
}
fn send(client:&mut TcpStream,reader:&mut BufReader<TcpStream>,command:&str)->DemoResult<String>{
 client.write_all(format!("{command}\n").as_bytes()).map_err(|e|e.to_string())?;
 let mut response=String::new();
 if reader.read_line(&mut response).map_err(|e|e.to_string())?==0 {
  return Err("unexpected connection close".into());
 }
 Ok(response.trim().to_string())
}
fn go()->DemoResult<()> {
 let args:Vec<String>=env::args().collect();
 if args.len()!=3 {
  return Err("Usage: native-hot-upgrade PATH_TO_V1_DYLIB PATH_TO_V2_DYLIB".into());
 }
 let key=SigningKey::from_bytes(&[41;32]);
 let target=format!("{}-{}",env::consts::ARCH,env::consts::OS);
 let private_cache:PathBuf=env::temp_dir().join(format!("ucell-spike-{}",std::process::id()));
 let cache=ImageCache::open(&private_cache).map_err(|e|format!("{e:?}"))?;
 let v1=stage_native(&cache,Path::new(&args[1]),1,&key,&target)?;
 let program1=ucell_native_adapter::make_native_program(Arc::clone(&v1),schema(1))
  .map_err(|e|format!("{e:?}"))?;
 let runtime=ucell_runtime::Runtime::new(2,32).map_err(|e|format!("{e:?}"))?;
 let actor=ucell_app::spawn(&runtime,1024,program1,
  Value::Record(BTreeMap::from([(1,Value::I64(0))])))
  .map_err(|e|format!("{e:?}"))?;
 let listener=TcpListener::bind("127.0.0.1:0").map_err(|e|e.to_string())?;
 let address=listener.local_addr().map_err(|e|e.to_string())?;
 let remote=actor.clone();
 let server=thread::spawn(move||serve(remote,listener));
 let mut client=TcpStream::connect(address).map_err(|e|e.to_string())?;
 client.set_read_timeout(Some(Duration::from_secs(3))).map_err(|e|e.to_string())?;
 let mut responses=BufReader::new(client.try_clone().map_err(|e|e.to_string())?);
 assert_eq!(send(&mut client,&mut responses,"ADD 50")?,"50");
 assert_eq!(send(&mut client,&mut responses,"VERSION")?,"1");
 let v2=stage_native(&cache,Path::new(&args[2]),2,&key,&target)?;
 let program2:Arc<GuestProgram>=ucell_native_adapter::make_native_program(
  Arc::clone(&v2),schema(2)
 ).map_err(|e|format!("{e:?}"))?;
 actor.migrate(program2,|state|ucell_native_adapter::migrate_native(&v2,state))
  .map_err(|e|format!("migrate: {e:?}"))?;
 assert_eq!(send(&mut client,&mut responses,"VERSION")?,"2");
 assert_eq!(send(&mut client,&mut responses,"GOLD")?,"50");
 assert_eq!(send(&mut client,&mut responses,"ADD 5")?,"55");
 client.write_all(b"QUIT\n").map_err(|e|e.to_string())?;
 server.join().map_err(|_|"server panicked")??;
 println!("native .arb V1->V2 upgrade; same TCP connection, gold=55");
 Ok(())
}
fn main(){if let Err(e)=go(){eprintln!("error: {e}");std::process::exit(1);}}
