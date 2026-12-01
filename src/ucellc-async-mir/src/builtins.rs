//! Compiler-owned async standard-library signatures. Implementations belong
//! to a selected VM effect driver, never to these placeholder bodies.
use ucellc_parser::{Program,Item,Function,Parameter,Type,Statement,Expr};
use crate::{Error,Result};
pub const SLEEP_MS:&str="std::time::sleep_ms";
pub const FS_APPEND:&str="std::fs::append";
pub const FS_APPEND_TEXT:&str="std::fs::append_text";
pub const FS_SIZE:&str="std::fs::size";
pub const FS_READ_RANGE:&str="std::fs::read_range";
pub const TCP_ACTIVE:&str="std::net::tcp_set_active";
pub const TCP_NODELAY:&str="std::net::tcp_nodelay";
pub const TCP_SET_NODELAY:&str="std::net::tcp_set_nodelay";
pub const TCP_RAW_SHUTDOWN:&str="std::net::tcp_read_or_shutdown";
pub const FS_READ:&str="std::fs::read";
pub const FS_READ_TEXT:&str="std::fs::read_text";
pub const FS_WRITE:&str="std::fs::write";
pub const FS_WRITE_TEXT:&str="std::fs::write_text";
pub const TCP_EXCHANGE:&str="std::net::tcp_exchange";
pub const TCP_LISTEN:&str="std::net::tcp_listen";
pub const TLS_LISTEN:&str="std::net::tls_listen";
pub const TLS_CONNECT:&str="std::net::tls_connect";
pub const TLS_CONNECT_CA:&str="std::net::tls_connect_with_ca";
pub const TCP_CONNECT:&str="std::net::tcp_connect";
pub const TCP_ACCEPT:&str="std::net::tcp_accept";
pub const TCP_READ:&str="std::net::tcp_read";
pub const TCP_READ_EXACT:&str="std::net::tcp_read_exact";
pub const TCP_EXACT_SHUTDOWN:&str="std::net::tcp_read_exact_or_shutdown";
pub const TCP_WRITE:&str="std::net::tcp_write";
pub const TCP_WRITE_VECTORED:&str="std::net::tcp_write_vectored";
pub const TCP_CLOSE:&str="std::net::tcp_close";
pub const TCP_LOCAL_ADDR:&str="std::net::tcp_local_addr";
pub const TCP_PEER_ADDR:&str="std::net::tcp_peer_addr";
pub const TCP_READ_FRAME:&str="std::net::tcp_read_frame";
pub const TCP_WRITE_FRAME:&str="std::net::tcp_write_frame";
pub const TCP_READ_FRAME2:&str="std::net::tcp_read_frame2";
pub const TCP_WRITE_FRAME2:&str="std::net::tcp_write_frame2";
pub const TCP_READ_LINE:&str="std::net::tcp_read_line";
pub const TCP_WRITE_LINE:&str="std::net::tcp_write_line";
pub const TCP_READ_UNTIL:&str="std::net::tcp_read_until";
pub const TCP_UNTIL_SHUTDOWN:&str="std::net::tcp_read_until_or_shutdown";
pub const DNS_RESOLVE:&str="std::net::resolve";
pub const TCP_ACCEPT_SHUTDOWN:&str="std::net::tcp_accept_or_shutdown";
pub const TCP_FRAME_SHUTDOWN:&str="std::net::tcp_read_frame_or_shutdown";
pub const TCP_FRAME2_SHUTDOWN:&str="std::net::tcp_read_frame2_or_shutdown";
pub const TCP_LINE_SHUTDOWN:&str="std::net::tcp_read_line_or_shutdown";
pub fn observes_shutdown(name:&str)->bool{matches!(timeout_base(name).unwrap_or(name),TCP_RAW_SHUTDOWN|TCP_ACCEPT_SHUTDOWN|TCP_EXACT_SHUTDOWN|TCP_FRAME_SHUTDOWN|TCP_FRAME2_SHUTDOWN|TCP_LINE_SHUTDOWN|TCP_UNTIL_SHUTDOWN)}
pub const PROCESS_ARGS:&str="std::env::args";
pub const MONOTONIC_US:&str="std::time::monotonic_us";
pub const UNIX_MS:&str="std::time::unix_ms";
pub const MONOTONIC_MS:&str="std::time::monotonic_ms";
pub const WAIT_SHUTDOWN:&str="std::process::wait_shutdown";
pub const SHUTDOWN_REQUESTED:&str="std::process::shutdown_requested";
pub const REQUEST_SHUTDOWN:&str="std::process::request_shutdown";
pub fn is_process(name:&str)->bool{matches!(name,MONOTONIC_MS|MONOTONIC_US|UNIX_MS|PROCESS_ARGS|WAIT_SHUTDOWN|SHUTDOWN_REQUESTED|REQUEST_SHUTDOWN)}
pub fn is_socket_control(name:&str)->bool{is_local_actor(name)&&name.ends_with("_controlling_process_0")}
pub fn is_local_actor(name:&str)->bool{name.starts_with("__ucell_local_op_")}
pub fn timeout_base(name:&str)->Option<&str>{let base=name.strip_suffix("_timeout")?;if plain_io(base){Some(base)}else{None}}
/// Look up the untimed HTTP/2, HTTP/3 or WebSocket host operation and its result payload type.
pub fn protocol_signature(name:&str)->Option<(&'static [(&'static str,&'static str)], &'static str)>{
 let (module,op)=name.strip_prefix("std::")?.split_once("::")?;
 match module {
  "http2"|"http3"=>HTTP_OPS,
  "ws"=>WS_OPS,
  _=>return None,
 }.iter().find(|(key,_,_)|*key==op).map(|(_,args,result)|(*args,*result))
}
type ProtocolOp=(&'static str,&'static [(&'static str,&'static str)],&'static str);
const HTTP_OPS:&[ProtocolOp]=&[
 ("listen",&[("address","String"),("certificate","String"),("key","String")],"u64"),
 ("local_addr",&[("listener","u64")],"String"),
 ("connect",&[("address","String"),("server_name","String"),("ca","String")],"u64"),
 ("accept",&[("listener","u64")],"u64"),
 ("request",&[("session","u64"),("method","String"),("uri","String"),("headers","Vec<Binary>"),("body","Binary")],"Vec<Binary>"),
 ("accept_request",&[("session","u64")],"u64"),
 ("read_request",&[("request","u64")],"Vec<Binary>"),
 ("respond",&[("request","u64"),("status","u64"),("headers","Vec<Binary>"),("body","Binary")],"bool"),
 ("close",&[("handle","u64")],"bool"),
];
const WS_OPS:&[ProtocolOp]=&[
 ("connect_protocols",&[("address","String"),("uri","String"),("ca","String"),("protocols","Vec<String>")],"u64"),
 ("accept_protocols",&[("listener","u64"),("protocols","Vec<String>")],"u64"),
 ("handshake_info",&[("session","u64")],"Vec<Binary>"),
 ("listen",&[("address","String"),("certificate","String"),("key","String")],"u64"),
 ("local_addr",&[("listener","u64")],"String"),
 ("connect",&[("address","String"),("uri","String"),("ca","String")],"u64"),
 ("accept",&[("listener","u64")],"u64"),
 ("recv",&[("session","u64")],"Vec<Binary>"),
 ("send",&[("session","u64"),("opcode","u64"),("body","Binary")],"bool"),
 ("close",&[("handle","u64")],"bool"),
];
fn plain_io(name:&str)->bool{protocol_signature(name).is_some()||is_socket_base(name)||matches!(name,FS_READ|FS_READ_TEXT|FS_WRITE|FS_WRITE_TEXT|FS_APPEND|FS_APPEND_TEXT|FS_SIZE|FS_READ_RANGE|TCP_EXCHANGE|DNS_RESOLVE)}
fn is_socket_base(name:&str)->bool{matches!(name,TCP_ACTIVE|TCP_NODELAY|TCP_SET_NODELAY|TCP_RAW_SHUTDOWN|TCP_ACCEPT_SHUTDOWN|TCP_FRAME_SHUTDOWN|TCP_FRAME2_SHUTDOWN|TCP_LINE_SHUTDOWN|TCP_UNTIL_SHUTDOWN|TCP_LISTEN|TLS_LISTEN|TLS_CONNECT|TLS_CONNECT_CA|TCP_CONNECT|TCP_ACCEPT|TCP_READ|TCP_READ_EXACT|TCP_EXACT_SHUTDOWN|TCP_WRITE|TCP_WRITE_VECTORED|TCP_CLOSE|TCP_LOCAL_ADDR|TCP_PEER_ADDR|TCP_READ_FRAME|TCP_WRITE_FRAME|TCP_READ_FRAME2|TCP_WRITE_FRAME2|TCP_READ_LINE|TCP_WRITE_LINE|TCP_READ_UNTIL)}
pub fn is_socket(name:&str)->bool{is_socket_base(timeout_base(name).unwrap_or(name))}
pub fn is_io(name:&str)->bool{plain_io(name)||timeout_base(name).is_some()}
mod atomic;
mod mutex;
mod bag_table;
mod cache_table;
mod ordered_set_table;
mod zset_table;
mod table;
const CONCURRENT: &[(&str, &[ProtocolOp])] = &[("atomic",atomic::OPS),("mutex",mutex::OPS),("table",table::OPS),("ordered_set_table",ordered_set_table::OPS),("bag_table",bag_table::OPS),("duplicate_bag_table",bag_table::OPS),("zset_table",zset_table::OPS),("cache_table",cache_table::OPS)];
/// In-memory effects scoped to one scheduled Actor group.
pub fn concurrent_operation(name:&str)->Option<(&str,&str,&'static str)>{
 let (module,op)=name.strip_prefix("std::")?.split_once("::")?;
 let (_,ops)=CONCURRENT.iter().find(|(candidate,_)|*candidate==module)?;
 ops.iter().find(|(candidate,_,_)|*candidate==op).map(|(_,_,result)|(module,op,*result))
}
pub fn is_builtin(name:&str)->bool{name==SLEEP_MS||is_io(name)||is_process(name)||concurrent_operation(name).is_some()}
fn ty(name:&str)->Type{
 if let Some(inner)=name.strip_prefix("Vec<").and_then(|s|s.strip_suffix('>')){return Type{name:"Vec".into(),arguments:vec![ty(inner)]};}
 if let Some(inner)=name.strip_prefix("Option<").and_then(|s|s.strip_suffix('>')){return Type{name:"Option".into(),arguments:vec![ty(inner)]};}
 if name=="{u64, Binary}"{return Type{name:ucellc_parser::TUPLE_TYPE.into(),arguments:vec![ty("u64"),ty("Binary")]};}
 if name=="{Binary, Binary}"{return Type{name:ucellc_parser::TUPLE_TYPE.into(),arguments:vec![ty("Binary"),ty("Binary")]};}
 if name=="{u64, Vec<{Binary, Binary}>}"{return Type{name:ucellc_parser::TUPLE_TYPE.into(),arguments:vec![ty("u64"),ty("Vec<{Binary, Binary}>")]};}
 if name=="{Binary,f64}"{return Type{name:ucellc_parser::TUPLE_TYPE.into(),arguments:vec![ty("Binary"),ty("f64")]};}
 if name=="{u64,u64,u64,u64}"{return Type{name:ucellc_parser::TUPLE_TYPE.into(),arguments:vec![ty("u64"),ty("u64"),ty("u64"),ty("u64")]};}
 Type{name:name.into(),arguments:Vec::new()}
}
fn signature(name:&str,parameters:&[(&str,&str)],result:Option<&str>)->Function{
 Function{name:name.into(),type_params:Vec::new(),type_bounds:Vec::new(),where_clause:vec![],is_async:true,public:false,message_id:None,
  params:parameters.iter().map(|(name,kind)|Parameter{name:(*name).into(),ty:ty(kind)}).collect(),
  output:result.map(|kind|Type{name:"Result".into(),arguments:vec![ty(kind),ty("String")]}),
  // These bodies only satisfy shared semantic validation. The selected
  // builtin may never be lowered as an entry or a synchronous helper.
  body:result.map(|_|vec![Statement::Return(Some(Expr::Call{callee:Box::new(Expr::Variable("Err".into())),
   arguments:vec![Expr::String("compiler-owned I/O requires an effect driver".into())]}))]).unwrap_or_default(),
 }
}
/// Semantic-only signatures. Keep the original program for executable
/// lowering so no placeholder body becomes an executable builtin entry.
pub fn inject(program:&Program)->Result<Program>{
 if program.items.iter().any(|item|matches!(item,Item::Function(function) if is_builtin(&function.name))){
  return Err(Error("compiler-owned async standard-library function cannot be redefined".into()));
 }
 let mut program=program.clone();
 for function in [
  signature(SLEEP_MS,&[("milliseconds","u64")],None),
  signature(FS_APPEND,&[("path","String"),("bytes","Binary")],Some("u64")),
  signature(FS_APPEND_TEXT,&[("path","String"),("text","String")],Some("u64")),
  signature(FS_SIZE,&[("path","String")],Some("u64")),
  signature(FS_READ_RANGE,&[("path","String"),("offset","u64"),("max_bytes","u64")],Some("Binary")),
  signature(TCP_ACTIVE,&[("socket","u64"),("mode","u64"),("count","u64"),("packet","u64"),("max_bytes","u64")],Some("bool")),
  signature(TCP_NODELAY,&[("socket","u64")],Some("bool")),
  signature(TCP_SET_NODELAY,&[("socket","u64"),("enabled","bool")],Some("bool")),
  signature(TCP_RAW_SHUTDOWN,&[("socket","u64"),("max_bytes","u64")],Some("Binary")),
  signature(FS_READ,&[("path","String"),("max_bytes","u64")],Some("Binary")),
  signature(FS_READ_TEXT,&[("path","String"),("max_bytes","u64")],Some("String")),
  signature(FS_WRITE,&[("path","String"),("bytes","Binary")],Some("u64")),
  signature(FS_WRITE_TEXT,&[("path","String"),("text","String")],Some("u64")),
  signature(TCP_EXCHANGE,&[("address","String"),("request","Binary"),("max_bytes","u64")],Some("Binary")),
  signature(TCP_LISTEN,&[("address","String")],Some("u64")),
  signature(TLS_LISTEN,&[("address","String"),("certificate","String"),("key","String")],Some("u64")),
  signature(TLS_CONNECT,&[("address","String"),("server_name","String")],Some("u64")),
  signature(TLS_CONNECT_CA,&[("address","String"),("server_name","String"),("ca","String")],Some("u64")),
  signature(TCP_CONNECT,&[("address","String")],Some("u64")),
  signature(TCP_ACCEPT,&[("listener","u64")],Some("u64")),
  signature(TCP_ACCEPT_SHUTDOWN,&[("listener","u64")],Some("u64")),
  signature(TCP_FRAME_SHUTDOWN,&[("socket","u64"),("max_bytes","u64")],Some("Option<Binary>")),
  signature(TCP_FRAME2_SHUTDOWN,&[("socket","u64"),("max_bytes","u64")],Some("Option<Binary>")),
  signature(TCP_LINE_SHUTDOWN,&[("socket","u64"),("max_bytes","u64")],Some("Option<Binary>")),
  signature(TCP_READ,&[("socket","u64"),("max_bytes","u64")],Some("Binary")),
  signature(TCP_READ_EXACT,&[("socket","u64"),("bytes","u64")],Some("Binary")),
  signature(TCP_EXACT_SHUTDOWN,&[("socket","u64"),("bytes","u64")],Some("Binary")),
  signature(TCP_WRITE,&[("socket","u64"),("bytes","Binary")],Some("u64")),
  signature(TCP_WRITE_VECTORED,&[("socket","u64"),("chunks","Vec<Binary>")],Some("u64")),
  signature(TCP_CLOSE,&[("socket","u64")],Some("bool")),
  signature(TCP_LOCAL_ADDR,&[("socket","u64")],Some("String")),
  signature(TCP_PEER_ADDR,&[("socket","u64")],Some("String")),
  signature(TCP_READ_FRAME,&[("socket","u64"),("max_bytes","u64")],Some("Option<Binary>")),
  signature(TCP_WRITE_FRAME,&[("socket","u64"),("bytes","Binary")],Some("u64")),
  signature(TCP_READ_FRAME2,&[("socket","u64"),("max_bytes","u64")],Some("Option<Binary>")),
  signature(TCP_WRITE_FRAME2,&[("socket","u64"),("bytes","Binary")],Some("u64")),
  signature(TCP_READ_LINE,&[("socket","u64"),("max_bytes","u64")],Some("Option<Binary>")),
  signature(TCP_WRITE_LINE,&[("socket","u64"),("bytes","Binary")],Some("u64")),
  signature(TCP_READ_UNTIL,&[("socket","u64"),("delimiter","Binary"),("max_bytes","u64")],Some("Option<Binary>")),
  signature(TCP_UNTIL_SHUTDOWN,&[("socket","u64"),("delimiter","Binary"),("max_bytes","u64")],Some("Option<Binary>")),
  signature(DNS_RESOLVE,&[("host","String"),("port","u64")],Some("Vec<String>")),
 ]{program.items.push(Item::Function(function));}
 for (name,result) in [(UNIX_MS,Some(ty("i64"))),(MONOTONIC_US,Some(ty("u64"))),(MONOTONIC_MS,Some(ty("u64"))),(PROCESS_ARGS,Some(ty("Vec<String>"))),(WAIT_SHUTDOWN,None),
  (SHUTDOWN_REQUESTED,Some(ty("bool"))),(REQUEST_SHUTDOWN,Some(ty("bool")))]{
  let mut function=signature(name,&[],None);function.output=result;
  function.body=match name{
   UNIX_MS=>vec![Statement::Return(Some(Expr::Integer(0)))],
   MONOTONIC_MS|MONOTONIC_US=>vec![Statement::Return(Some(Expr::UnsignedInteger(0)))],
   PROCESS_ARGS=>vec![Statement::Return(Some(Expr::Call{callee:Box::new(Expr::Variable("vec_new".into())),arguments:Vec::new()}))],
   SHUTDOWN_REQUESTED|REQUEST_SHUTDOWN=>vec![Statement::Return(Some(Expr::Boolean(false)))],_=>Vec::new(),
  };
  program.items.push(Item::Function(function));
 }
 for (module,ops) in [("http2",HTTP_OPS),("http3",HTTP_OPS),("ws",WS_OPS)].into_iter().chain(CONCURRENT.iter().copied()) {
  for (op,args,result) in ops {
   let name=format!("std::{module}::{op}");
   program.items.push(Item::Function(signature(&name,args,Some(result))));
  }
 }
 let timed=program.items.iter().filter_map(|item|match item{
  Item::Function(function)if plain_io(&function.name)=>{
   let mut function=function.clone();function.name.push_str("_timeout");
   function.params.push(Parameter{name:"timeout_ms".into(),ty:ty("u64")});Some(Item::Function(function))
  },_=>None,
 }).collect::<Vec<_>>();program.items.extend(timed);
 Ok(program)
}

#[cfg(test)]
mod tests{
 use super::*;
 #[test]
 fn shutdown_aware_delimiter_reads_are_registered(){
  assert!(observes_shutdown(TCP_EXACT_SHUTDOWN));
  assert!(observes_shutdown("std::net::tcp_read_exact_or_shutdown_timeout"));
  assert!(is_socket(TCP_EXACT_SHUTDOWN));
  assert!(timeout_base("std::net::tcp_read_exact_or_shutdown_timeout").is_some());
  assert!(observes_shutdown(TCP_UNTIL_SHUTDOWN));
  assert!(observes_shutdown("std::net::tcp_read_until_or_shutdown_timeout"));
  assert!(!observes_shutdown(TCP_READ_UNTIL));
  assert!(is_io(TCP_UNTIL_SHUTDOWN));
  assert!(is_socket(TCP_UNTIL_SHUTDOWN));
  assert!(is_socket("std::net::tcp_read_until_or_shutdown_timeout"));
  assert!(timeout_base("std::net::tcp_read_until_timeout").is_some());
  assert!(!is_io("std::config::parse"));
 }
}
