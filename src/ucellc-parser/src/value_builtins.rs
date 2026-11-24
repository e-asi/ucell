//! Pure standard values shared by the checker and managed MIR profiles.
use super::{Type,TypeDecl,StructDecl,Parameter};
// The order is the operation numbering used by the native value ABI.
macro_rules! value_builtins {
 ($($variant:ident => $name:literal),+ $(,)?) => {
  #[derive(Clone,Copy,Debug,PartialEq,Eq)]
  #[repr(u32)]
  pub enum ValueBuiltin { $($variant),+ }

  pub const NAMES:&[&str]=&[$($name),+];

  impl ValueBuiltin{
   pub fn from_name(name:&str)->Option<Self>{
    match name{
     $($name=>Some(Self::$variant),)+
     _=>None,
    }
   }
  }
 };
}
value_builtins! {
 TextEncodeUtf8 => "std::text::encode_utf8",
 TextDecodeUtf8 => "std::text::decode_utf8",
 BinaryHexEncode => "std::binary::hex_encode",
 BinaryHexDecode => "std::binary::hex_decode",
 BinaryConcat => "std::binary::concat",
 JsonParse => "std::json::parse",
 JsonStringify => "std::json::stringify",
 JsonNull => "std::json::null",
 JsonBoolean => "std::json::boolean",
 JsonInteger => "std::json::integer",
 JsonUnsigned => "std::json::unsigned",
 JsonString => "std::json::string",
 JsonArray => "std::json::array",
 JsonObject => "std::json::object",
 JsonGet => "std::json::get",
 JsonAt => "std::json::at",
 JsonAsString => "std::json::as_string",
 JsonAsI64 => "std::json::as_i64",
 JsonAsU64 => "std::json::as_u64",
 JsonAsBool => "std::json::as_bool",
 JsonIsNull => "std::json::is_null",
 JsonLen => "std::json::len",
 ConfigParse => "std::config::parse",
 ConfigMerge => "std::config::merge",
 ConfigGet => "std::config::get",
 ConfigString => "std::config::string",
 ConfigInteger => "std::config::integer",
 ConfigBoolean => "std::config::boolean",
 ConfigRequired => "std::config::required",
 ConfigKeys => "std::config::keys",
 ConfigSet => "std::config::set",
 HttpParseHead => "std::http::parse_head",
 HttpParseRequest => "std::http::parse_request",
 HttpParseResponseHead => "std::http::parse_response_head",
 HttpParseResponse => "std::http::parse_response",
 HttpBuildResponse => "std::http::build_response",
 HttpChunkSize => "std::http::chunk_size",
 HttpDecodeChunked => "std::http::decode_chunked",
 HttpHeader => "std::http::header",
 BinaryConcatParts => "std::binary::concat_parts",
}
pub fn ty(name:&str)->Type{Type{name:name.into(),arguments:vec![]}}
fn container(name:&str,arguments:Vec<Type>)->Type{Type{name:name.into(),arguments}}
fn result(value:Type)->Type{container("Result",vec![value,ty("String")])}
fn option(value:&str)->Type{container("Option",vec![ty(value)])}
pub fn signature(name:&str)->Option<(Vec<Type>,Type)>{
 Some(ValueBuiltin::from_name(name)?.signature())
}
impl ValueBuiltin{
 pub fn signature(self)->(Vec<Type>,Type){
 let (input,output)=match self{
  Self::TextEncodeUtf8=>(vec![ty("String")],ty("Binary")),
  Self::TextDecodeUtf8=>(vec![ty("Binary")],result(ty("String"))),
  Self::BinaryHexEncode=>(vec![ty("Binary")],ty("String")),
  Self::BinaryHexDecode=>(vec![ty("String")],result(ty("Binary"))),
  Self::BinaryConcat=>(vec![ty("Binary"),ty("Binary")],result(ty("Binary"))),
  Self::BinaryConcatParts=>(vec![container("Vec",vec![ty("Binary")])],result(ty("Binary"))),
  Self::JsonParse=>(vec![ty("String")],result(ty("Json"))),
  Self::JsonStringify=>(vec![ty("Json")],ty("String")),
  Self::JsonNull=>(vec![],ty("Json")),
  Self::JsonBoolean=>(vec![ty("bool")],ty("Json")),
  Self::JsonInteger=>(vec![ty("i64")],ty("Json")),
  Self::JsonUnsigned=>(vec![ty("u64")],ty("Json")),
  Self::JsonString=>(vec![ty("String")],ty("Json")),
  Self::JsonArray=>(vec![container("Vec",vec![ty("Json")])],ty("Json")),
  Self::JsonObject=>(vec![container("Map",vec![ty("String"),ty("Json")])],ty("Json")),
  Self::JsonGet=>(vec![ty("Json"),ty("String")],option("Json")),
  Self::JsonAt=>(vec![ty("Json"),ty("u64")],option("Json")),
  Self::JsonAsString=>(vec![ty("Json")],option("String")),
  Self::JsonAsI64=>(vec![ty("Json")],option("i64")),
  Self::JsonAsU64=>(vec![ty("Json")],option("u64")),
  Self::JsonAsBool=>(vec![ty("Json")],option("bool")),
  Self::JsonIsNull=>(vec![ty("Json")],ty("bool")),
  Self::JsonLen=>(vec![ty("Json")],option("u64")),
  Self::ConfigParse=>(vec![ty("String")],result(ty("Json"))),
  Self::ConfigMerge=>(vec![ty("Json"),ty("Json")],result(ty("Json"))),
  Self::ConfigGet=>(vec![ty("Json"),ty("String")],option("Json")),
  Self::ConfigString=>(vec![ty("Json"),ty("String"),ty("String")],ty("String")),
  Self::ConfigInteger=>(vec![ty("Json"),ty("String"),ty("i64")],result(ty("i64"))),
  Self::ConfigBoolean=>(vec![ty("Json"),ty("String"),ty("bool")],result(ty("bool"))),
  Self::ConfigRequired=>(vec![ty("Json"),ty("String")],result(ty("String"))),
  Self::ConfigKeys=>(vec![ty("Json")],result(container("Vec",vec![ty("String")]))),
  Self::ConfigSet=>(vec![ty("Json"),ty("String"),ty("String")],result(ty("Json"))),
  Self::HttpParseHead=>(vec![ty("Binary")],result(ty("Json"))),
  Self::HttpParseRequest=>(vec![ty("Binary")],result(ty("Json"))),
  Self::HttpParseResponseHead=>(vec![ty("Binary")],result(ty("Json"))),
  Self::HttpParseResponse=>(vec![ty("Binary")],result(ty("Json"))),
  Self::HttpBuildResponse=>(vec![ty("u64"),ty("Json"),ty("Binary")],result(ty("Binary"))),
  Self::HttpChunkSize=>(vec![ty("Binary")],result(ty("u64"))),
  Self::HttpDecodeChunked=>(vec![ty("Binary"),ty("u64")],result(ty("Binary"))),
  Self::HttpHeader=>(vec![ty("Json"),ty("String")],option("String")),
 };
 (input,output)
 }
}
pub fn json_type()->TypeDecl{TypeDecl::Struct(StructDecl{type_params:Vec::new(),type_bounds:Vec::new(),where_clause:vec![],name:"Json".into(),public:false,fields:vec![Parameter{name:"__encoded_json".into(),ty:ty("String")} ]})}
