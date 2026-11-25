//! Bounded pure UTF-8, hex and JSON intrinsics. No I/O or host handles.
use crate::sum_layout::Value;
use serde_json::Value as Json;
use std::io::{self,Write};
use ucellc_parser::value_builtins::ValueBuiltin;
pub const MAX_BYTES:usize=512*1024;
const MAX_DEPTH:usize=32;
const MAX_NODES:usize=65536;
pub fn is_builtin(name:&str)->bool{
 ValueBuiltin::from_name(name).is_some()||crate::heap_codec::is_builtin(name)
}
type Result<T>=std::result::Result<T,String>;
struct Guard<'a>{bytes:&'a[u8],at:usize,nodes:usize}
impl Guard<'_>{
 fn space(&mut self){while self.bytes.get(self.at).is_some_and(|byte|matches!(byte,b' '|b'\n'|b'\r'|b'\t')){self.at+=1;}}
 fn string(&mut self)->Result<&str>{let start=self.at;if self.bytes.get(self.at)!=Some(&b'"'){return Err("JSON object key must be a string".into());}self.at+=1;
  loop{match self.bytes.get(self.at){Some(b'"')=>{self.at+=1;return std::str::from_utf8(&self.bytes[start..self.at]).map_err(|_|"invalid JSON UTF-8".into());},Some(b'\\')=>self.at+=2,Some(_)=>self.at+=1,None=>return Err("unterminated JSON string".into())}}
 }
 fn value(&mut self,depth:usize)->Result<Json>{
  self.space();self.nodes+=1;if depth>MAX_DEPTH||self.nodes>MAX_NODES{return Err("JSON exceeds depth 32 or 65536 nodes".into());}
  let value=match self.bytes.get(self.at){
   Some(b'{')=>{self.at+=1;self.space();let mut values=serde_json::Map::new();if self.bytes.get(self.at)==Some(&b'}'){self.at+=1;return Ok(Json::Object(values));}
    loop{self.space();let key:String=serde_json::from_str(self.string()?).map_err(|error|error.to_string())?;if values.contains_key(&key){return Err("duplicate JSON object key".into());}self.space();if self.bytes.get(self.at)!=Some(&b':'){return Err("JSON object needs ':'".into());}self.at+=1;let value=self.value(depth+1)?;values.insert(key,value);self.space();match self.bytes.get(self.at){Some(b'}')=>{self.at+=1;break;},Some(b',')=>self.at+=1,_=>return Err("JSON object needs ',' or '}'".into())}}Json::Object(values)
   },
   Some(b'[')=>{self.at+=1;self.space();let mut values=vec![];if self.bytes.get(self.at)==Some(&b']'){self.at+=1;return Ok(Json::Array(values));}loop{values.push(self.value(depth+1)?);self.space();match self.bytes.get(self.at){Some(b']')=>{self.at+=1;break;},Some(b',')=>self.at+=1,_=>return Err("JSON array needs ',' or ']'".into())}}Json::Array(values)},
   Some(b'"')=>Json::String(serde_json::from_str(self.string()?).map_err(|error|error.to_string())?),
   Some(_)=>{let start=self.at;while self.bytes.get(self.at).is_some_and(|byte|!matches!(byte,b' '|b'\n'|b'\r'|b'\t'|b','|b']'|b'}')){self.at+=1;}if self.at==start{return Err("invalid JSON value".into());}let token=std::str::from_utf8(&self.bytes[start..self.at]).map_err(|_|"invalid JSON UTF-8")?;match token{"null"=>Json::Null,"true"=>Json::Bool(true),"false"=>Json::Bool(false),_=>Json::Number(token.parse::<serde_json::Number>().map_err(|error|error.to_string())?)}},
   None=>return Err("missing JSON value".into()),
  };Ok(value)
 }
}
pub fn parse(text:&str)->Result<Json>{
 if text.len()>MAX_BYTES{return Err("JSON exceeds 512KiB".into());}let mut guard=Guard{bytes:text.as_bytes(),at:0,nodes:0};let value=guard.value(0)?;guard.space();if guard.at!=text.len(){return Err("trailing JSON data".into());}Ok(value)
}
struct Bounded(Vec<u8>);
impl Write for Bounded{fn write(&mut self,bytes:&[u8])->io::Result<usize>{if self.0.len().checked_add(bytes.len()).is_none_or(|size|size>MAX_BYTES){return Err(io::Error::other("encoded value exceeds 512KiB"));}self.0.extend_from_slice(bytes);Ok(bytes.len())}fn flush(&mut self)->io::Result<()>{Ok(())}}
fn encode(value:&Json)->Result<String>{let mut bytes=Bounded(vec![]);serde_json::to_writer(&mut bytes,value).map_err(|error|error.to_string())?;let text=String::from_utf8(bytes.0).map_err(|_|"invalid encoded UTF-8")?;parse(&text)?;Ok(text)}
fn json(value:Json)->Result<Value>{encode(&value).map(|text|Value::Record(vec![Value::Text(text)]))}
fn document(value:&Value)->Result<Json>{let Value::Record(fields)=value else{return Err("invalid Json representation".into())};let[Value::Text(text)]=fields.as_slice()else{return Err("invalid Json representation".into())};parse(text)}
pub fn json_text(value:&Value)->Result<String>{encode(&document(value)?) }
fn text(value:&Value)->Result<&str>{if let Value::Text(text)=value{if text.len()>MAX_BYTES{return Err("text exceeds 512KiB".into());}Ok(text)}else{Err("expected String".into())}}
fn bytes(value:&Value)->Result<&[u8]>{if let Value::Bytes(bytes)=value{if bytes.len()>MAX_BYTES{return Err("binary exceeds 512KiB".into());}Ok(bytes)}else{Err("expected Binary".into())}}
fn success(value:Result<Value>)->Value{match value{Ok(value)=>Value::Ok(Box::new(value)),Err(error)=>Value::Err(Box::new(Value::Text(error)))}}
fn some(value:Option<Value>)->Value{value.map(|value|Value::Some(Box::new(value))).unwrap_or(Value::None)}
const MAX_CONFIG_KEYS:usize=4096;
const MAX_CONFIG_NAME:usize=192;
fn config_name(name:&str)->bool{!name.is_empty()&&name.len()<=MAX_CONFIG_NAME&&name.bytes().all(|byte|byte.is_ascii_alphanumeric()||matches!(byte,b'_'|b'-'|b'.'))}
fn config_unescape(body:&str)->Result<String>{
 let mut out=String::with_capacity(body.len());let mut chars=body.chars();
 while let Some(character)=chars.next(){
  if character!='\\'{out.push(character);continue;}
  match chars.next(){Some('\\')=>out.push('\\'),Some('"')=>out.push('"'),Some('n')=>out.push('\n'),Some('t')=>out.push('\t'),Some('r')=>out.push('\r'),_=>return Err("unknown escape in quoted configuration value".into())}
 }
 Ok(out)
}
fn config_value(raw:&str)->Result<String>{
 let raw=raw.trim();
 if raw.len()>=2{
  let bytes=raw.as_bytes();let first=bytes[0];let last=bytes[bytes.len()-1];
  if first==last&&matches!(first,b'"'|b'\''){let body=&raw[1..raw.len()-1];return if first==b'\''{Ok(body.into())}else{config_unescape(body)};}
 }
 Ok(raw.into())
}
/// Flat `section.key` configuration text. Line comments start a line; a value
/// is everything after the first `=`/`:` up to the end of the line.
pub fn parse_config(input:&str)->Result<Json>{
 if input.len()>MAX_BYTES{return Err("configuration exceeds 512KiB".into());}
 let mut values=serde_json::Map::new();let mut prefix=String::new();
 for (offset,line) in input.lines().enumerate(){
  let number=offset+1;let line=line.trim();
  if line.is_empty()||line.starts_with('#')||line.starts_with(';'){continue;}
  if let Some(body)=line.strip_prefix('['){
   let name=body.strip_suffix(']').ok_or_else(||format!("configuration line {number}: section header needs ']'"))?.trim();
   if !config_name(name){return Err(format!("configuration line {number}: invalid section name"));}
   prefix=format!("{name}.");continue;
  }
  let split=line.find(['=',':']).ok_or_else(||format!("configuration line {number}: expected key=value"))?;
  let key=line[..split].trim();
  if !config_name(key){return Err(format!("configuration line {number}: invalid key"));}
  let full=format!("{prefix}{key}");
  if values.contains_key(&full){return Err(format!("duplicate configuration key '{full}'"));}
  if values.len()>=MAX_CONFIG_KEYS{return Err("configuration exceeds 4096 keys".into());}
  values.insert(full,Json::String(config_value(line[split+1..].trim())?));
 }
 Ok(Json::Object(values))
}
pub fn merge_config(base:&Json,overlay:&Json,depth:usize)->Result<Json>{
 if depth>MAX_DEPTH{return Err("configuration nesting exceeds depth 32".into());}
 match(base,overlay){
  (Json::Object(base),Json::Object(overlay))=>{
   let mut out=base.clone();
   for (key,value) in overlay{
    let merged=match out.get(key){Some(existing)=>merge_config(existing,value,depth+1)?,_=>value.clone()};
    out.insert(key.clone(),merged);
   }
   Ok(Json::Object(out))
  }
  _=>Ok(overlay.clone()),
 }
}
/// Whole-key match wins over dotted traversal, so `database.port` stays
/// addressable even though `parse` produces flat keys that contain dots.
fn config_get<'a>(root:&'a Json,path:&str)->Option<&'a Json>{
 if path.is_empty(){return None;}
 if let Some(value)=root.get(path){return Some(value);}
 let mut current=root;
 for part in path.split('.'){if part.is_empty(){return None;}current=current.get(part)?;}
 Some(current)
}
fn config_integer(value:&Json)->Option<i64>{match value{Json::Number(number)=>number.as_i64(),Json::String(text)=>text.trim().parse().ok(),_=>None}}
fn config_boolean(value:&Json)->Option<bool>{match value{
 Json::Bool(flag)=>Some(*flag),
 Json::Number(number)=>match number.as_u64(){Some(0)=>Some(false),Some(1)=>Some(true),_=>None},
 Json::String(text)=>match text.trim().to_ascii_lowercase().as_str(){"true"|"yes"|"on"=>Some(true),"false"|"no"|"off"=>Some(false),"1"=>Some(true),"0"=>Some(false),_=>None},
 _=>None,
}}
pub fn execute(name:&str,args:&[&Value])->Result<Value>{
 if crate::heap_codec::is_builtin(name){return crate::heap_codec::execute(name,args);}
 let builtin=ValueBuiltin::from_name(name).ok_or("unknown value intrinsic or incompatible arguments")?;
 execute_builtin(builtin,args)
}
// Keep the encode loop out of the shared intrinsic dispatcher.
#[inline(never)]
fn hex_encode(bytes:&[u8])->Result<Value>{
 const DIGITS:&[u8;16]=b"0123456789abcdef";
 if bytes.len()>MAX_BYTES/2{return Err("hex output exceeds 512KiB".into());}
 let mut out=String::with_capacity(bytes.len()*2);
 for &byte in bytes{
  out.push(char::from(DIGITS[usize::from(byte>>4)]));
  out.push(char::from(DIGITS[usize::from(byte&0x0f)]));
 }
 Ok(Value::Text(out))
}

fn hex_decode(input: &str) -> Result<Value> {
    const INVALID: u8 = 0xff;
    const DIGITS: [u8; 256] = {
        let mut digits = [INVALID; 256];
        let mut digit = 0u8;
        while digit < 16 {
            if digit < 10 {
                digits[(b'0' + digit) as usize] = digit;
            } else {
                digits[(b'a' + digit - 10) as usize] = digit;
                digits[(b'A' + digit - 10) as usize] = digit;
            }
            digit += 1;
        }
        digits
    };
    if input.len() % 2 != 0 { return Err("hex needs an even byte count".into()); }
    let mut out = Vec::with_capacity(input.len() / 2);
    for pair in input.as_bytes().chunks_exact(2) {
        let high = DIGITS[usize::from(pair[0])];
        let low = DIGITS[usize::from(pair[1])];
        if high == INVALID || low == INVALID { return Err("invalid hex".into()); }
        out.push((high << 4) | low);
    }
    Ok(Value::Bytes(out))
}

/// Unary codecs accept borrowed buffers from either execution engine.
pub fn execute_text_codec(op: ValueBuiltin, input: &str) -> Result<Value> {
    if input.len() > MAX_BYTES { return Err("text exceeds 512KiB".into()); }
    match op {
        ValueBuiltin::TextEncodeUtf8 => Ok(Value::Bytes(input.as_bytes().to_vec())),
        ValueBuiltin::BinaryHexDecode => Ok(success(hex_decode(input))),
        ValueBuiltin::JsonParse => Ok(success(parse(input).and_then(json))),
        _ => Err("expected unary text codec".into()),
    }
}

pub fn execute_binary_codec(op: ValueBuiltin, input: &[u8]) -> Result<Value> {
    if input.len() > MAX_BYTES { return Err("binary exceeds 512KiB".into()); }
    match op {
        ValueBuiltin::BinaryHexEncode => hex_encode(input),
        ValueBuiltin::TextDecodeUtf8 => Ok(success(std::str::from_utf8(input)
            .map(|s| Value::Text(s.into())).map_err(|_| "invalid UTF-8 byte sequence".into()))),
        _ => Err("expected unary binary codec".into()),
    }
}
pub fn execute_builtin(builtin:ValueBuiltin,args:&[&Value])->Result<Value>{
 match(builtin,args){
  (ValueBuiltin::TextEncodeUtf8 | ValueBuiltin::BinaryHexDecode | ValueBuiltin::JsonParse,[value]) =>
      execute_text_codec(builtin, text(value)?),
  (ValueBuiltin::TextDecodeUtf8 | ValueBuiltin::BinaryHexEncode,[value]) =>
      execute_binary_codec(builtin, bytes(value)?),
  (ValueBuiltin::BinaryConcat,[left,right])=>{
   let left=bytes(left)?;let right=bytes(right)?;
   let size=left.len().checked_add(right.len()).ok_or("concatenated binary overflows")?;
   if size>MAX_BYTES{return Err("concatenated binary exceeds 512KiB".into());}
   let mut out=Vec::with_capacity(size);out.extend_from_slice(left);out.extend_from_slice(right);
   Ok(success(Ok(Value::Bytes(out))))},
  (ValueBuiltin::BinaryConcatParts,[Value::Vector{elements,..}])=>{
   let mut size=0usize;
   for part in elements{
    size=size.checked_add(bytes(part)?.len()).ok_or("concatenated binary overflows")?;
    if size>MAX_BYTES{return Err("concatenated binary exceeds 512KiB".into());}
   }
   let mut out=Vec::with_capacity(size);
   for part in elements{out.extend_from_slice(bytes(part)?);}
   Ok(success(Ok(Value::Bytes(out))))},
  (ValueBuiltin::JsonStringify,[value])=>Ok(Value::Text(encode(&document(value)?)?)),
  (ValueBuiltin::JsonNull,[])=>json(Json::Null),
  (ValueBuiltin::JsonBoolean,[Value::Bool(value)])=>json(Json::Bool(*value)),
  (ValueBuiltin::JsonInteger,[Value::I64(value)])=>json(Json::Number((*value).into())),
  (ValueBuiltin::JsonUnsigned,[Value::U64(value)])=>json(Json::Number((*value).into())),
  (ValueBuiltin::JsonString,[value])=>json(Json::String(text(value)?.into())),
  (ValueBuiltin::JsonArray,[Value::Vector{elements,..}])=>{if elements.len()>MAX_NODES{return Err("JSON node limit".into());}json(Json::Array(elements.iter().map(document).collect::<Result<_>>()?))},
  (ValueBuiltin::JsonObject,[Value::Map(entries)])=>{let mut out=serde_json::Map::new();for(key,value)in entries{let key=text(key)?;if out.insert(key.into(),document(value)?).is_some(){return Err("duplicate JSON object key".into());}}json(Json::Object(out))},
  (ValueBuiltin::JsonGet,[value,key])=>{let value=document(value)?;Ok(some(value.get(text(key)?).cloned().map(json).transpose()?))},
  (ValueBuiltin::JsonAt,[value,Value::U64(index)])=>{let value=document(value)?;let found=usize::try_from(*index).ok().and_then(|index|value.get(index)).cloned();Ok(some(found.map(json).transpose()?))},
  (ValueBuiltin::JsonAsString,[value])=>Ok(some(document(value)?.as_str().map(|text|Value::Text(text.into())))),
  (ValueBuiltin::JsonAsI64,[value])=>Ok(some(document(value)?.as_i64().map(Value::I64))),
  (ValueBuiltin::JsonAsU64,[value])=>Ok(some(document(value)?.as_u64().map(Value::U64))),
  (ValueBuiltin::JsonAsBool,[value])=>Ok(some(document(value)?.as_bool().map(Value::Bool))),
  (ValueBuiltin::JsonIsNull,[value])=>Ok(Value::Bool(document(value)?.is_null())),
  (ValueBuiltin::JsonLen,[value])=>{let value=document(value)?;Ok(some(match value{Json::Array(values)=>Some(Value::U64(values.len() as u64)),Json::Object(values)=>Some(Value::U64(values.len() as u64)),_=>None}))},
  (ValueBuiltin::ConfigParse,[value])=>Ok(success(parse_config(text(value)?).and_then(json))),
  (ValueBuiltin::ConfigMerge,[base,overlay])=>{let base=document(base)?;let overlay=document(overlay)?;Ok(success(merge_config(&base,&overlay,0).and_then(json)))},
  (ValueBuiltin::ConfigGet,[value,path])=>{let value=document(value)?;let found=config_get(&value,text(path)?).cloned();Ok(some(found.map(json).transpose()?))},
  (ValueBuiltin::ConfigString,[value,path,default])=>{let value=document(value)?;let fallback=text(default)?.to_owned();let found=config_get(&value,text(path)?);Ok(Value::Text(match found{Some(Json::String(text))=>text.clone(),Some(Json::Number(number))=>number.to_string(),Some(Json::Bool(flag))=>flag.to_string(),_=>fallback}))},
  (ValueBuiltin::ConfigInteger,[value,path,Value::I64(fallback)])=>{let value=document(value)?;let path=text(path)?;
   let result=match config_get(&value,path){None=>Ok(*fallback),Some(found)=>config_integer(found).ok_or_else(||format!("configuration '{path}' is not a valid i64"))};
   Ok(success(result.map(Value::I64)))},
  (ValueBuiltin::ConfigBoolean,[value,path,Value::Bool(fallback)])=>{let value=document(value)?;let path=text(path)?;
   let result=match config_get(&value,path){None=>Ok(*fallback),Some(found)=>config_boolean(found).ok_or_else(||format!("configuration '{path}' is not a valid bool"))};
   Ok(success(result.map(Value::Bool)))},
  (ValueBuiltin::ConfigRequired,[value,path])=>{let value=document(value)?;let path=text(path)?;
   let result=match config_get(&value,path){
    Some(Json::String(text))=>Ok(Value::Text(text.clone())),
    Some(_)=>Err(format!("configuration '{path}' is not a string")),
    None=>Err(format!("missing required configuration '{path}'")),
   };
   Ok(success(result))},
  (ValueBuiltin::ConfigKeys,[value])=>{
   let Json::Object(entries)=document(value)? else{return Err("configuration keys need an object".into());};
   if entries.len()>MAX_CONFIG_KEYS{return Err("configuration exceeds 4096 keys".into());}
   Ok(success(Ok(Value::Vector{elements:entries.keys().map(|key|Value::Text(key.clone())).collect(),capacity:entries.len()})))},
  (ValueBuiltin::ConfigSet,[value,path,replacement])=>{
   let Json::Object(mut entries)=document(value)? else{return Err("configuration set needs an object".into());};
   let path=text(path)?;
   if !config_name(path){return Err(format!("invalid configuration key '{path}'"));}
   if entries.len()>=MAX_CONFIG_KEYS&&!entries.contains_key(path){return Err("configuration exceeds 4096 keys".into());}
   entries.insert(path.into(),Json::String(text(replacement)?.into()));
   Ok(success(json(Json::Object(entries))))},
  (ValueBuiltin::HttpParseHead,[value])=>Ok(success(crate::http::parse_head(bytes(value)?).and_then(json))),
  (ValueBuiltin::HttpParseRequest,[value])=>Ok(success(crate::http::parse_request(bytes(value)?).and_then(json))),
  (ValueBuiltin::HttpParseResponseHead,[value])=>Ok(success(crate::http::parse_response_head(bytes(value)?).and_then(json))),
  (ValueBuiltin::HttpParseResponse,[value])=>Ok(success(crate::http::parse_response(bytes(value)?).and_then(json))),
  (ValueBuiltin::HttpBuildResponse,[Value::U64(status),headers,body])=>{
   let raw=crate::http::build_response(*status,&document(headers)?,bytes(body)?);
   Ok(success(raw.map(Value::Bytes)))},
  (ValueBuiltin::HttpHeader,[value,name])=>{let value=document(value)?;Ok(some(crate::http::header(&value,text(name)?).map(Value::Text)))},
  (ValueBuiltin::HttpChunkSize,[value])=>Ok(success(crate::http::chunk_size(bytes(value)?).map(Value::U64))),
  (ValueBuiltin::HttpDecodeChunked,[value,Value::U64(max)])=>Ok(success(crate::http::decode_chunked(bytes(value)?,*max).map(Value::Bytes))),
  _=>Err("unknown value intrinsic or incompatible arguments".into()),
 }
}
#[cfg(test)]
mod tests{
 use super::*;
 #[test]
 fn dispatch_table_tracks_native_numbers(){
  for (index,name) in ucellc_parser::value_builtins::NAMES.iter().enumerate(){
   assert_eq!(ValueBuiltin::from_name(name).unwrap() as usize,index);
  }
  assert_eq!(ValueBuiltin::JsonIsNull as u32,20);
  assert_eq!(ValueBuiltin::HttpHeader as u32,38);
  assert_eq!(ValueBuiltin::BinaryConcatParts as u32,39);
 }
 #[test]
 fn service_codec_json_rejects_ambiguity_and_preserves_exact_numbers(){
  let number="123456789012345678901234567890.01234567890123456789";let parsed=parse(&format!("{{\"number\":{number},\"unicode\":\"\\uD83D\\uDE00\"}}")).unwrap();assert!(encode(&parsed).unwrap().contains(number));assert_eq!(parsed["unicode"].as_str(),Some("😀"));
  for text in ["{\"a\":1,\"\\u0061\":2}","[1,]","01","NaN","{}{}","\"\\uD800\"","[true false]"]{assert!(parse(text).is_err(),"{text}");}
  let marker="{\"$serde_json::private::Number\":\"1\"}";assert!(parse(marker).unwrap().is_object());assert_eq!(encode(&parse(marker).unwrap()).unwrap(),marker);
  assert!(parse(&format!("{}0{}","[".repeat(34),"]".repeat(34))).is_err());assert!(parse(&" ".repeat(MAX_BYTES+1)).is_err());
 }
 #[test]
 fn service_config_parses_flat_sections_and_reads_types(){
  let text="# service\n[server]\nhost = 0.0.0.0\nport: 8080\nname = \"api \\\"v1\\\"\"\nmotd='a=b'\nempty =\n[db]\nurl: postgres://x\n";
  let parsed=parse_config(text).unwrap();
  assert_eq!(parsed,serde_json::json!({
   "server.host":"0.0.0.0","server.port":"8080","server.name":"api \"v1\"","server.motd":"a=b","server.empty":"","db.url":"postgres://x"
  }));
  assert_eq!(config_get(&parsed,"server.port").and_then(config_integer),Some(8080));
  assert_eq!(config_get(&parsed,"server.name").and_then(Json::as_str),Some("api \"v1\""));
  assert_eq!(config_get(&parsed,"db.url").and_then(Json::as_str),Some("postgres://x"));
  // Nested traversal still works for hand-built objects, whole key wins first.
  let nested=serde_json::json!({"server":{"port":"9"},"server.port":"8"});
  assert_eq!(config_get(&nested,"server.port").and_then(Json::as_str),Some("8"));
  assert_eq!(config_get(&serde_json::json!({"a":{"b":"c"}}),"a.b").and_then(Json::as_str),Some("c"));
  assert_eq!(config_get(&parsed,"server.missing"),None);
  assert_eq!(parse_config("a=1\na=2").unwrap_err(),"duplicate configuration key 'a'");
  assert_eq!(parse_config("no separator").unwrap_err(),"configuration line 1: expected key=value");
  assert!(parse_config("[broken\na=1").is_err());
 }
 #[test]
 fn service_config_merges_and_reads_bounded_types(){
  let base=parse_config("a=1\nb=2\n").unwrap();let overlay=parse_config("b=3\nc=4\n").unwrap();
  let merged=merge_config(&base,&overlay,0).unwrap();
  assert_eq!(merged,serde_json::json!({"a":"1","b":"3","c":"4"}));
  assert_eq!(config_get(&merged,"b").and_then(config_integer),Some(3));
  for (text,want) in [("yes",true),("FALSE",false),("on",true),("0",false),("off",false)]{
   assert_eq!(config_boolean(&Json::String(text.into())),Some(want),"{text}");
  }
  assert_eq!(config_boolean(&Json::String("maybe".into())),None);
  assert_eq!(config_integer(&Json::String("99999999999999999999".into())),None);
  assert_eq!(execute("std::config::integer",&[&json(merged.clone()).unwrap(),&Value::Text("b".into()),&Value::I64(0)]).unwrap(),Value::Ok(Box::new(Value::I64(3))));
  assert!(matches!(execute("std::config::boolean",&[&json(merged.clone()).unwrap(),&Value::Text("c".into()),&Value::Bool(false)]).unwrap(),Value::Err(_)));
  assert_eq!(execute("std::config::boolean",&[&json(merged.clone()).unwrap(),&Value::Text("a".into()),&Value::Bool(false)]).unwrap(),Value::Ok(Box::new(Value::Bool(true))));
  assert_eq!(execute("std::config::string",&[&json(merged.clone()).unwrap(),&Value::Text("zz".into()),&Value::Text("fallback".into())]).unwrap(),Value::Text("fallback".into()));
  assert!(matches!(execute("std::config::required",&[&json(merged.clone()).unwrap(),&Value::Text("zz".into())]).unwrap(),Value::Err(_)));
  assert_eq!(execute("std::config::keys",&[&json(merged.clone()).unwrap()]).unwrap(),Value::Ok(Box::new(Value::Vector{elements:vec![Value::Text("a".into()),Value::Text("b".into()),Value::Text("c".into())],capacity:3})));
  let updated=execute("std::config::set",&[&json(merged.clone()).unwrap(),&Value::Text("d".into()),&Value::Text("5".into())]).unwrap();
  let Value::Ok(updated)=updated else{panic!("set must succeed")};assert_eq!(config_get(&document(&updated).unwrap(),"d").and_then(Json::as_str),Some("5"));
 }
 #[test]
 fn service_codec_utf8_hex_and_composed_values_are_owned_and_strict(){
  let original=Value::Text("你\0😀".into());let encoded=execute("std::text::encode_utf8",&[&original]).unwrap();assert_eq!(execute("std::text::decode_utf8",&[&encoded]).unwrap(),Value::Ok(Box::new(original.clone())));
  assert!(matches!(execute("std::text::decode_utf8",&[&Value::Bytes(vec![255])]).unwrap(),Value::Err(_)));
  let hex=execute("std::binary::hex_encode",&[&encoded]).unwrap();assert_eq!(execute("std::binary::hex_decode",&[&hex]).unwrap(),Value::Ok(Box::new(encoded)));
  for text in ["0","gg","你好"]{assert!(matches!(execute("std::binary::hex_decode",&[&Value::Text(text.into())]).unwrap(),Value::Err(_)));}
  let value=execute("std::json::string",&[&original]).unwrap();let array=execute("std::json::array",&[&Value::Vector{elements:vec![value],capacity:1}]).unwrap();assert_eq!(parse(&json_text(&array).unwrap()).unwrap(),serde_json::json!(["你\0😀"]));
 }
 #[test]
 fn hex_decode_accepts_only_digit_pairs_and_preserves_errors_and_limits(){
  let decode=|s:&str|execute_text_codec(ValueBuiltin::BinaryHexDecode,s);
  let invalid=|message:&str|Ok(Value::Err(Box::new(Value::Text(message.into()))));
  for s in ["+a","00+a","a+","-1"," 0","0 ","0x","é","fféa0"] {
   assert_eq!(decode(s),invalid("invalid hex"),"{s:?}");
  }
  assert_eq!(decode("a"),invalid("hex needs an even byte count"));
  assert_eq!(decode(""),Ok(Value::Ok(Box::new(Value::Bytes(vec![])))));
  let expected:Vec<u8>=(0..=255).collect();
  let mixed:String=expected.iter().map(|b|format!("{:x}{:X}",b>>4,b&15)).collect();
  assert_eq!(decode(&mixed),Ok(Value::Ok(Box::new(Value::Bytes(expected)))));
  let limit="aB".repeat(MAX_BYTES/2);
  assert_eq!(decode(&limit),Ok(Value::Ok(Box::new(Value::Bytes(vec![0xab;MAX_BYTES/2])))));
  assert_eq!(decode(&(limit+"0")),Err("text exceeds 512KiB".into()));
 }
 #[test]
 fn hex_encode_matches_lowercase_format_for_every_byte_and_keeps_size_limits(){
  let encode=|value:&Value|execute_builtin(ValueBuiltin::BinaryHexEncode,&[value]);
  assert_eq!(encode(&Value::Bytes(vec![])),Ok(Value::Text(String::new())));
  let pattern:Vec<u8>=(0..=255).collect();
  let expected:String=pattern.iter().map(|byte|format!("{byte:02x}")).collect();
  assert_eq!(encode(&Value::Bytes(pattern.clone())),Ok(Value::Text(expected.clone())));
  let repetitions=MAX_BYTES/2/pattern.len();
  let mut limit=pattern.repeat(repetitions);
  assert_eq!(encode(&Value::Bytes(limit.clone())),Ok(Value::Text(expected.repeat(repetitions))));
  limit.push(0);
  assert_eq!(encode(&Value::Bytes(limit)),Err("hex output exceeds 512KiB".into()));
  assert_eq!(encode(&Value::Bytes(vec![0;MAX_BYTES+1])),Err("binary exceeds 512KiB".into()));
 }
 #[test]
 fn binary_concat_is_bounded_and_returns_an_owned_value(){
  let left=Value::Bytes(b"ab".to_vec());let right=Value::Bytes(vec![0,255]);
  assert_eq!(execute("std::binary::concat",&[&left,&right]).unwrap(),Value::Ok(Box::new(Value::Bytes(vec![b'a',b'b',0,255]))));
  assert_eq!(execute("std::binary::concat",&[&Value::Bytes(vec![]),&left]).unwrap(),Value::Ok(Box::new(Value::Bytes(b"ab".to_vec()))));
  let big=Value::Bytes(vec![0;MAX_BYTES]);
  // Oversized results are resource failures, matching the other text/binary entry points.
  assert!(execute("std::binary::concat",&[&big,&Value::Bytes(vec![1])]).is_err());
 }
 #[test]
 fn binary_concat_parts_preserves_order_and_enforces_the_total_limit(){
  let concat=|elements:Vec<Value>| {
   let parts=Value::Vector{capacity:elements.len(),elements};
   execute_builtin(ValueBuiltin::BinaryConcatParts,&[&parts])
  };
  assert_eq!(concat(vec![]),Ok(Value::Ok(Box::new(Value::Bytes(vec![])))));
  let start=vec![0;MAX_BYTES-2];
  let end=vec![0xff,0x42];
  let mut expected=start.clone();
  expected.extend_from_slice(&end);
  assert_eq!(concat(vec![Value::Bytes(start.clone()),Value::Bytes(vec![]),Value::Bytes(end.clone())]),
   Ok(Value::Ok(Box::new(Value::Bytes(expected)))));
  assert_eq!(concat(vec![Value::Bytes(start),Value::Bytes(end),Value::Bytes(vec![1])]),
   Err("concatenated binary exceeds 512KiB".into()));
 }
}
