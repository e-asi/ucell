//! Source-only signed-native async end-to-end reference scenario.
//! A known DEVELOPMENT signing key is insecure; DO NOT use for production.
use std::collections::{BTreeMap,HashMap};
use std::env;
use std::fs;
use std::path::Path;
use std::time::Duration;
use ed25519_dalek::SigningKey;
use ucell_abi::ActorHandle;
use ucell_arb::{sign,Bundle,Entry};
use ucell_release::ReleaseManager;
use ucell_runtime::Runtime;
use ucell_schema::{decode,encode,Schema,Value};
type DemoResult<T>=Result<T,String>;
fn run()->DemoResult<()>{
 let argv:Vec<String>=env::args().collect();
 if argv.len()!=2&&argv.len()!=3{
  return Err("Usage: native-async-demo GUEST_DLL_OR_SO [ACTOR_TYPE_ID]".into());
 }
 let type_id=if let Some(arg)=argv.get(2){
  arg.parse::<u128>().map_err(|e|format!("invalid Actor type_id: {e}"))?
 }else{4444};
 let initial_frame=if argv.len()==3{
  encode(&Value::Record(BTreeMap::from([
   (1,Value::U64(1)),(2,Value::Array(vec![]))
  ]))).map_err(|e|format!("{e:?}"))?
 }else{Vec::new()};
 let target=format!("{}-{}",env::consts::ARCH,env::consts::OS);
 let name=if cfg!(windows){"native/async.dll"}else{"native/async.so"};
 let bytes=fs::read(&argv[1]).map_err(|e|e.to_string())?;
 let signing=SigningKey::from_bytes(&[96u8;32]);
 let package=sign(&Bundle{
  manifest:b"app=native-async-demo\nversion=1\n".to_vec(),
  target:target.clone(),abi_major:1,
  entries:BTreeMap::from([(name.to_string(),Entry{kind:1,bytes})]),
 },&signing,"EXAMPLE-ASYNC-ONLY",1).map_err(|e|format!("{e:?}"))?;
 let private=env::temp_dir().join(format!("ucell-native-async-demo-{}",std::process::id()));
 let manager=ReleaseManager::open(Path::new(&private),
  HashMap::from([("EXAMPLE-ASYNC-ONLY".into(),signing.verifying_key())]),
  target,0,3).map_err(|e|format!("{e:?}"))?;
 let version=manager.prepare(&package,name,1,Schema{type_id,version:1,fields:vec![]})
  .map_err(|e|format!("prepare: {e:?}"))?;
 manager.activate(version).map_err(|e|format!("activate: {e:?}"))?;
 let runtime=Runtime::new(2,8).map_err(|e|format!("{e:?}"))?;
 let session=manager.spawn_native_async(&runtime,version,
  ActorHandle{slot:1,generation:1},initial_frame,32,8,
  move |request,port|{
   let result=match request.callee.as_str(){
    "double"=>{
     let Some(Value::I64(n))=request.arguments.first() else{ return; };
     n.checked_mul(2)
    }
    "plus"=>{
     let (Some(Value::I64(a)),Some(Value::I64(b)))=
      (request.arguments.first(),request.arguments.get(1)) else{return;};
     a.checked_add(*b)
    }
    _=>None,
   };
   if let Some(value)=result{
    let _=port.reply(request.request_id,encode(&Value::I64(value)).expect("reply"));
   }else{
    let _=port.timeout(request.request_id);
   }
  }).map_err(|e|format!("spawn native: {e:?}"))?;
 let result=session.recv_timeout(Duration::from_secs(5))
  .map_err(|e|format!("completion: {e:?}"))?;
 if decode(&result)!=Ok(Value::I64(43)){
  return Err(format!("unexpected native async result: {:?}",decode(&result)));
 }
 println!("signed native GuestAsyncV1: two awaits, mailbox resume, result 43, Actor type {type_id}");
 Ok(())
}
fn main(){if let Err(err)=run(){eprintln!("{err}");std::process::exit(1);}}
