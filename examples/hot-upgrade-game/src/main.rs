//! Demonstrates a live TCP session across a Rust-only canonical state swap.
//! No native module or .arb is loaded in this example.
use std::collections::BTreeMap;
use std::io::{BufRead,BufReader,Write};
use std::net::{TcpListener,TcpStream};
use std::sync::Arc;
use std::thread;
use std::time::Duration;
use ucell_code_lifetime::{CodeImage,CodeRegistry};
use ucell_schema::{Field,Kind,Schema,Value};
use ucell_upgrade::VersionedCell;

fn schema(version:u32)->Schema{
 let mut fields=vec![Field{id:1,name:"gold".into(),kind:Kind::I64,default:None}];
 if version==2{
  fields.push(Field{id:2,name:"energy".into(),kind:Kind::U64,default:Some(Value::U64(100))});
 }
 Schema{type_id:10001,version,fields}
}
fn response(cell:&VersionedCell,command:&str)->String{
 let tokens:Vec<&str>=command.split_whitespace().collect();
 let result=cell.dispatch(|value|{
  let Value::Record(fields)=value else{return Err(ucell_upgrade::UpgradeError::MigrationRejected);};
  match tokens.as_slice(){
   ["DEPOSIT",amount]=>{
    let amount=amount.parse::<i64>().map_err(|_|ucell_upgrade::UpgradeError::MigrationRejected)?;
    if amount<0{return Err(ucell_upgrade::UpgradeError::MigrationRejected);}
    let Some(Value::I64(gold))=fields.get_mut(&1) else{return Err(ucell_upgrade::UpgradeError::MigrationRejected);};
    *gold=gold.checked_add(amount).ok_or(ucell_upgrade::UpgradeError::MigrationRejected)?;
    Ok(gold.to_string())
   }
   ["GOLD"]=>Ok(format!("{:?}",fields.get(&1))),
   ["ENERGY"]=>Ok(format!("{:?}",fields.get(&2))),
   _=>Err(ucell_upgrade::UpgradeError::MigrationRejected),
  }
 });
 result.unwrap_or_else(|error|format!("ERROR {error:?}"))
}
fn command(stream:&mut TcpStream,reader:&mut BufReader<TcpStream>,text:&str)->String{
 stream.write_all(format!("{text}\n").as_bytes()).unwrap();
 let mut reply=String::new();reader.read_line(&mut reply).unwrap();
 reply.trim().to_owned()
}
fn main(){
 let registry=CodeRegistry::new(CodeImage::new(1,[1;32],1,()),3).unwrap();
 let first=registry.active();
 let cell=Arc::new(VersionedCell::new(first.clone(),schema(1),
  Value::Record(BTreeMap::from([(1,Value::I64(0))]))).unwrap());
 let listener=TcpListener::bind("127.0.0.1:0").unwrap();
 let addr=listener.local_addr().unwrap();
 let state=cell.clone();
 let server=thread::spawn(move||{
  let (mut stream,_)=listener.accept().unwrap();
  let mut input=BufReader::new(stream.try_clone().unwrap());
  loop{
   let mut line=String::new();
   if input.read_line(&mut line).unwrap()==0{break;}
   if line.trim()=="QUIT"{break;}
   stream.write_all(format!("{}\n",response(&state,&line)).as_bytes()).unwrap();
  }
 });
 let mut client=TcpStream::connect(addr).unwrap();
 client.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
 let mut reader=BufReader::new(client.try_clone().unwrap());
 assert_eq!(command(&mut client,&mut reader,"DEPOSIT 50"),"50");
 registry.stage(CodeImage::new(2,[2;32],2,())).unwrap();
 let next=registry.activate(2).unwrap();
 cell.migrate_additive(next,schema(2)).unwrap();
 assert_eq!(command(&mut client,&mut reader,"GOLD"),"Some(I64(50))");
 assert_eq!(command(&mut client,&mut reader,"ENERGY"),"Some(U64(100))");
 assert_eq!(registry.reclaim(),Vec::<u64>::new());
 drop(first);
 assert_eq!(registry.reclaim(),vec![1]);
 client.write_all(b"QUIT\n").unwrap();
 server.join().unwrap();
 println!("same TCP connection, V1->V2 migrated, gold preserved");
}
