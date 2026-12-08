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
 HttpBuildRequest => "std::http::build_request",
 BinaryBase64Encode => "std::binary::base64_encode",
 BinaryBase64Decode => "std::binary::base64_decode",
 BinaryBase64UrlEncode => "std::binary::base64url_encode",
 BinaryBase64UrlDecode => "std::binary::base64url_decode",
 BinaryFind => "std::binary::find",
 BinaryStartsWith => "std::binary::starts_with",
 BinaryEndsWith => "std::binary::ends_with",
 TextTrim => "std::text::trim",
 TextLowerAscii => "std::text::lower_ascii",
 TextUpperAscii => "std::text::upper_ascii",
 JsonFloat => "std::json::float64",
 JsonAsF64 => "std::json::as_f64",
 JsonKeys => "std::json::keys",
 HttpEncodeChunked => "std::http::encode_chunked",
 TermEncodeTokens => "std::term::encode_tokens",
 TermDecodeTokens => "std::term::decode_tokens",
 ZlibCompress => "std::zlib::compress",
 ZlibUncompress => "std::zlib::uncompress",
 ZlibGzip => "std::zlib::gzip",
 ZlibGunzip => "std::zlib::gunzip",
 ZlibZip => "std::zlib::zip",
 ZlibUnzip => "std::zlib::unzip",
 ZlibCrc32 => "std::zlib::crc32",
 ZlibAdler32 => "std::zlib::adler32",
 ZipCreate => "std::zip::create",
 ZipExtract => "std::zip::extract",
 ZipListDir => "std::zip::list_dir",
 CryptoHash => "std::crypto::hash",
 CryptoMac => "std::crypto::mac",
 CryptoHashEquals => "std::crypto::hash_equals",
 ReRun => "std::re::run",
 ReFindAll => "std::re::find_all",
 ReReplace => "std::re::replace",
 ReSplit => "std::re::split",
 CryptoAeadEncrypt => "std::crypto::aead_encrypt",
 CryptoAeadDecrypt => "std::crypto::aead_decrypt",
 CryptoPbkdf2 => "std::crypto::pbkdf2",
 BinaryMatches => "std::binary::matches",
 BinarySplit => "std::binary::split",
 BinaryReplace => "std::binary::replace",
 BinaryCopy => "std::binary::copy",
 BinaryReadI64 => "std::binary::read_i64",
 BinaryEncodeFloat => "std::binary::encode_float",
 BinaryReadF64 => "std::binary::read_f64",
 BinaryEncodeUtf8Char => "std::binary::encode_utf8_char",
 BinaryReadUtf8Char => "std::binary::read_utf8_char",
 BinaryUnpackU64 => "std::binary::unpack_u64",
 BinaryPackI64 => "std::binary::pack_i64",
 BinaryPackU64 => "std::binary::pack_u64",
 HttpMaxHeaderBytes => "std::http::max_header_bytes",
 HttpParseHeadLimited => "std::http::parse_head_limited",
 HttpParseResponseHeadLimited => "std::http::parse_response_head_limited",
}
pub fn ty(name:&str)->Type{Type{name:name.into(),arguments:vec![]}}
fn container(name:&str,arguments:Vec<Type>)->Type{Type{name:name.into(),arguments}}
fn result(value:Type)->Type{container("Result",vec![value,ty("String")])}
fn option(value:&str)->Type{container("Option",vec![ty(value)])}
fn term_tokens()->Type{
 let tuple = |fields: &[&str]| container(super::TUPLE_TYPE, fields.iter().map(|name| ty(name)).collect());
 let base = tuple(&["u64","u64","i64","f64","atom","String","Binary"]);
 let narrow = tuple(&["u64","i8","u8","i16","u16","i32","u32"]);
 let wide = tuple(&["u64","i128","u128","f32","char"]);
 container("Vec",vec![container("Result",vec![base,container("Result",vec![narrow,wide])])])
}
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
  Self::BinaryBase64Encode | Self::BinaryBase64UrlEncode => (vec![ty("Binary")], ty("String")),
  Self::BinaryBase64Decode | Self::BinaryBase64UrlDecode => (vec![ty("String")], result(ty("Binary"))),
  Self::BinaryFind => (vec![ty("Binary"),ty("Binary")], option("u64")),
  Self::BinaryStartsWith | Self::BinaryEndsWith => (vec![ty("Binary"),ty("Binary")], ty("bool")),
  Self::TextTrim | Self::TextLowerAscii | Self::TextUpperAscii => (vec![ty("String")], ty("String")),
  Self::JsonFloat => (vec![ty("f64")], result(ty("Json"))),
  Self::JsonAsF64 => (vec![ty("Json")], option("f64")),
  Self::JsonKeys => (vec![ty("Json")], container("Option",vec![container("Vec",vec![ty("String")])])),
  Self::HttpEncodeChunked => (vec![ty("Binary")], result(ty("Binary"))),
  Self::TermEncodeTokens => (vec![term_tokens()], result(ty("Binary"))),
  Self::TermDecodeTokens => (vec![ty("Binary"),container("Vec",vec![ty("atom")])], result(term_tokens())),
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
  Self::HttpMaxHeaderBytes=>(vec![],ty("u64")),
  Self::HttpParseHead=>(vec![ty("Binary")],result(ty("Json"))),
  Self::HttpParseHeadLimited=>(vec![ty("Binary"),ty("u64")],result(ty("Json"))),
  Self::HttpParseRequest=>(vec![ty("Binary")],result(ty("Json"))),
  Self::HttpParseResponseHead=>(vec![ty("Binary")],result(ty("Json"))),
  Self::HttpParseResponseHeadLimited=>(vec![ty("Binary"),ty("u64")],result(ty("Json"))),
  Self::HttpParseResponse=>(vec![ty("Binary")],result(ty("Json"))),
  Self::HttpBuildResponse=>(vec![ty("u64"),ty("Json"),ty("Binary")],result(ty("Binary"))),
  Self::HttpBuildRequest=>(vec![ty("String"),ty("String"),ty("String"),ty("Json"),ty("Binary")],result(ty("Binary"))),
  Self::HttpChunkSize=>(vec![ty("Binary")],result(ty("u64"))),
  Self::HttpDecodeChunked=>(vec![ty("Binary"),ty("u64")],result(ty("Binary"))),
  Self::HttpHeader=>(vec![ty("Json"),ty("String")],option("String")),
  Self::ZlibCompress | Self::ZlibUncompress | Self::ZlibGzip | Self::ZlibGunzip | Self::ZlibZip | Self::ZlibUnzip =>
   (vec![ty("Binary")], result(ty("Binary"))),
  Self::ZlibCrc32 | Self::ZlibAdler32 => (vec![ty("Binary")], ty("u64")),
  Self::ZipCreate => (
   vec![container("Vec", vec![container(super::TUPLE_TYPE, vec![ty("String"), ty("Binary")])])],
   result(ty("Binary")),
  ),
  Self::ZipExtract => (
   vec![ty("Binary")],
   result(container("Vec", vec![container(super::TUPLE_TYPE, vec![ty("String"), ty("Binary")])])),
  ),
  Self::ZipListDir => (
   vec![ty("Binary")],
   result(container("Vec", vec![container(super::TUPLE_TYPE, vec![ty("String"), ty("u64"), ty("u64"), ty("u64")])])),
  ),
  Self::CryptoHash => (vec![ty("String"), ty("Binary")], result(ty("Binary"))),
  Self::CryptoMac => (vec![ty("String"), ty("Binary"), ty("Binary")], result(ty("Binary"))),
  Self::CryptoHashEquals => (vec![ty("Binary"), ty("Binary")], ty("bool")),
  Self::ReRun => (
   vec![ty("String"), ty("String")],
   result(container("Option", vec![container(super::TUPLE_TYPE, vec![ty("u64"), ty("u64")])])),
  ),
  Self::ReFindAll | Self::ReSplit => (vec![ty("String"), ty("String")], result(container("Vec", vec![ty("String")]))),
  Self::ReReplace => (vec![ty("String"), ty("String"), ty("String"), ty("bool")], result(ty("String"))),
  Self::CryptoAeadEncrypt => (
   vec![ty("String"), ty("Binary"), ty("Binary"), ty("Binary"), ty("Binary")],
   result(container(super::TUPLE_TYPE, vec![ty("Binary"), ty("Binary")])),
  ),
  Self::CryptoAeadDecrypt => (
   vec![ty("String"), ty("Binary"), ty("Binary"), ty("Binary"), ty("Binary"), ty("Binary")],
   result(ty("Binary")),
  ),
  Self::CryptoPbkdf2 => (
   vec![ty("String"), ty("Binary"), ty("Binary"), ty("u64"), ty("u64")],
   result(ty("Binary")),
  ),
  Self::BinaryMatches => (
   vec![ty("Binary"), ty("Binary")],
   container("Vec", vec![container(super::TUPLE_TYPE, vec![ty("u64"), ty("u64")])]),
  ),
  Self::BinarySplit => (
   vec![ty("Binary"), ty("Binary"), ty("bool")],
   container("Vec", vec![ty("Binary")]),
  ),
  Self::BinaryReplace => (
   vec![ty("Binary"), ty("Binary"), ty("Binary"), ty("bool")],
   result(ty("Binary")),
  ),
  Self::BinaryCopy => (vec![ty("Binary"), ty("u64")], result(ty("Binary"))),
  Self::BinaryPackI64 => (vec![ty("i64"), ty("bool")], ty("Binary")),
  Self::BinaryPackU64 => (vec![ty("u64"), ty("bool")], ty("Binary")),
  Self::BinaryUnpackU64 => (vec![ty("Binary"), ty("bool")], ty("u64")),
  Self::BinaryReadI64 => (vec![ty("Binary"), ty("u64"), ty("u64"), ty("bool")], ty("i64")),
  Self::BinaryEncodeFloat => (vec![ty("f64"), ty("u64"), ty("bool")], ty("Binary")),
  Self::BinaryReadF64 => (vec![ty("Binary"), ty("u64"), ty("u64"), ty("bool")], ty("f64")),
  Self::BinaryEncodeUtf8Char => (vec![ty("u64")], ty("Binary")),
  Self::BinaryReadUtf8Char => (
   vec![ty("Binary"), ty("u64")],
   container("Option", vec![container(super::TUPLE_TYPE, vec![ty("u64"), ty("u64")])]),
  ),
 };
 (input,output)
 }
}
pub fn json_type()->TypeDecl{TypeDecl::Struct(StructDecl{type_params:Vec::new(),type_bounds:Vec::new(),where_clause:vec![],name:"Json".into(),public:false,fields:vec![Parameter{name:"__encoded_json".into(),ty:ty("String")} ]})}
