//! Pure standard values shared by the checker and managed MIR profiles.
use super::{Type,TypeDecl,StructDecl,Parameter};
pub const NAMES:&[&str]=&[
 "std::text::encode_utf8","std::text::decode_utf8","std::binary::hex_encode","std::binary::hex_decode","std::binary::concat",
 "std::json::parse","std::json::stringify","std::json::null","std::json::boolean","std::json::integer","std::json::unsigned","std::json::string","std::json::array","std::json::object","std::json::get","std::json::at","std::json::as_string","std::json::as_i64","std::json::as_u64","std::json::as_bool","std::json::is_null","std::json::len",
 "std::config::parse","std::config::merge","std::config::get","std::config::string","std::config::integer","std::config::boolean","std::config::required","std::config::keys","std::config::set",
 "std::http::parse_head","std::http::parse_request","std::http::parse_response_head","std::http::parse_response","std::http::build_response","std::http::chunk_size","std::http::decode_chunked","std::http::header",
];
pub fn ty(name:&str)->Type{Type{name:name.into(),arguments:vec![]}}
fn container(name:&str,arguments:Vec<Type>)->Type{Type{name:name.into(),arguments}}
fn result(value:Type)->Type{container("Result",vec![value,ty("String")])}
fn option(value:&str)->Type{container("Option",vec![ty(value)])}
pub fn signature(name:&str)->Option<(Vec<Type>,Type)>{
 let (input,output)=match name{
  "std::text::encode_utf8"=>(vec![ty("String")],ty("Binary")),
  "std::text::decode_utf8"=>(vec![ty("Binary")],result(ty("String"))),
  "std::binary::hex_encode"=>(vec![ty("Binary")],ty("String")),
  "std::binary::hex_decode"=>(vec![ty("String")],result(ty("Binary"))),
  "std::binary::concat"=>(vec![ty("Binary"),ty("Binary")],result(ty("Binary"))),
  "std::json::parse"=>(vec![ty("String")],result(ty("Json"))),
  "std::json::stringify"=>(vec![ty("Json")],ty("String")),
  "std::json::null"=>(vec![],ty("Json")),
  "std::json::boolean"=>(vec![ty("bool")],ty("Json")),
  "std::json::integer"=>(vec![ty("i64")],ty("Json")),
  "std::json::unsigned"=>(vec![ty("u64")],ty("Json")),
  "std::json::string"=>(vec![ty("String")],ty("Json")),
  "std::json::array"=>(vec![container("Vec",vec![ty("Json")])],ty("Json")),
  "std::json::object"=>(vec![container("Map",vec![ty("String"),ty("Json")])],ty("Json")),
  "std::json::get"=>(vec![ty("Json"),ty("String")],option("Json")),
  "std::json::at"=>(vec![ty("Json"),ty("u64")],option("Json")),
  "std::json::as_string"=>(vec![ty("Json")],option("String")),
  "std::json::as_i64"=>(vec![ty("Json")],option("i64")),
  "std::json::as_u64"=>(vec![ty("Json")],option("u64")),
  "std::json::as_bool"=>(vec![ty("Json")],option("bool")),
  "std::json::is_null"=>(vec![ty("Json")],ty("bool")),
  "std::json::len"=>(vec![ty("Json")],option("u64")),
  "std::config::parse"=>(vec![ty("String")],result(ty("Json"))),
  "std::config::merge"=>(vec![ty("Json"),ty("Json")],result(ty("Json"))),
  "std::config::get"=>(vec![ty("Json"),ty("String")],option("Json")),
  "std::config::string"=>(vec![ty("Json"),ty("String"),ty("String")],ty("String")),
  "std::config::integer"=>(vec![ty("Json"),ty("String"),ty("i64")],result(ty("i64"))),
  "std::config::boolean"=>(vec![ty("Json"),ty("String"),ty("bool")],result(ty("bool"))),
  "std::config::required"=>(vec![ty("Json"),ty("String")],result(ty("String"))),
  "std::config::keys"=>(vec![ty("Json")],result(container("Vec",vec![ty("String")]))),
  "std::config::set"=>(vec![ty("Json"),ty("String"),ty("String")],result(ty("Json"))),
  "std::http::parse_head"=>(vec![ty("Binary")],result(ty("Json"))),
  "std::http::parse_request"=>(vec![ty("Binary")],result(ty("Json"))),
  "std::http::parse_response_head"=>(vec![ty("Binary")],result(ty("Json"))),
  "std::http::parse_response"=>(vec![ty("Binary")],result(ty("Json"))),
  "std::http::build_response"=>(vec![ty("u64"),ty("Json"),ty("Binary")],result(ty("Binary"))),
  "std::http::chunk_size"=>(vec![ty("Binary")],result(ty("u64"))),
  "std::http::decode_chunked"=>(vec![ty("Binary"),ty("u64")],result(ty("Binary"))),
  "std::http::header"=>(vec![ty("Json"),ty("String")],option("String")),
  _=>return None,
 };Some((input,output))
}
pub fn json_type()->TypeDecl{TypeDecl::Struct(StructDecl{type_params:Vec::new(),type_bounds:Vec::new(),where_clause:vec![],name:"Json".into(),public:false,fields:vec![Parameter{name:"__encoded_json".into(),ty:ty("String")} ]})}
