//! UTF-8 tokenization with byte spans for the .cer language.
use std::ops::Range;

#[derive(Clone,Debug,PartialEq,Eq)]
pub enum Kind {
    Ident(String),
    Integer(i64),
    /// Positive literal larger than i64::MAX, still representable by u64.
    UnsignedInteger(u64),
    String(String),
    Symbol(&'static str),
    Eof,
}
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct Token { pub kind:Kind, pub span:Range<usize> }
#[derive(Debug,Clone,PartialEq,Eq)]
pub struct LexError { pub span:Range<usize>, pub message:String }

fn ident_start(c:char)->bool{c=='_'||c.is_alphabetic()}
fn ident_next(c:char)->bool{ident_start(c)||c.is_numeric()}
fn next_char(s:&str,position:usize)->Option<char>{s.get(position..)?.chars().next()}

pub fn tokenize(input:&str)->Result<Vec<Token>,Vec<LexError>>{
 let mut pos=0;
 let mut tokens=Vec::new();
 let mut errors=Vec::new();
 while pos<input.len(){
  let start=pos;
  let c=next_char(input,pos).expect("UTF-8 position invariant");
  if c.is_whitespace(){pos+=c.len_utf8();continue;}
  if input[start..].starts_with("//"){
   pos=input[start..].find('\n').map_or(input.len(),|offset|start+offset);continue;
  }
  if input[start..].starts_with("/*"){
   pos+=2;let mut depth=1usize;
   while pos<input.len()&&depth>0{
    if input[pos..].starts_with("/*"){depth+=1;pos+=2;}
    else if input[pos..].starts_with("*/"){depth-=1;pos+=2;}
    else{pos+=next_char(input,pos).unwrap().len_utf8();}
   }
   if depth!=0{errors.push(LexError{span:start..pos,message:"unterminated block comment".into()});}
   continue;
  }
  let kind=if ident_start(c){
   pos+=c.len_utf8();
   while let Some(ch)=next_char(input,pos){
    if !ident_next(ch){break;}pos+=ch.len_utf8();
   }
   Kind::Ident(input[start..pos].into())
  }else if c.is_ascii_digit(){
   // Explicit binary/octal/hex and decimal literals share checked
   // parsing and underscore validation. A malformed token must not
   // silently split into two identifiers or wrap an i64.
   let (radix,offset)=if input[start..].starts_with("0x")||input[start..].starts_with("0X"){
    (16u32,2usize)
   }else if input[start..].starts_with("0b")||input[start..].starts_with("0B"){
    (2u32,2usize)
   }else if input[start..].starts_with("0o")||input[start..].starts_with("0O"){
    (8u32,2usize)
   }else{(10u32,0usize)};
   pos=start+offset;
   while input.as_bytes().get(pos).is_some_and(|byte|
    byte.is_ascii_alphanumeric()||*byte==b'_'){
    pos+=1;
   }
   let literal=&input[start+offset..pos];
   let valid=!literal.is_empty()&&
    !literal.starts_with('_')&&!literal.ends_with('_')&&
    !literal.contains("__")&&literal.bytes().all(|byte|
     byte==b'_'||char::from(byte).is_digit(radix)
    );
   if !valid{
    errors.push(LexError{
     span:start..pos,message:"invalid integer literal or digit separator".into()
    });
    continue;
   }
   let digits=literal.replace('_',"");
   match u64::from_str_radix(&digits,radix){
    Ok(value) if value<=i64::MAX as u64=>Kind::Integer(value as i64),
    Ok(value)=>Kind::UnsignedInteger(value),
    Err(_)=>{
     errors.push(LexError{
      span:start..pos,message:"integer overflow (exceeds u64)".into()
     });continue;
    }
   }
  }else if c=='"'{ 
   pos+=1;let mut value=String::new();let mut terminated=false;
   while pos<input.len(){
    let ch=next_char(input,pos).unwrap();pos+=ch.len_utf8();
    if ch=='"'{terminated=true;break;}
    if ch=='\\'{
     let Some(escaped)=next_char(input,pos) else{break;};
     pos+=escaped.len_utf8();
     match escaped{
      'n'=>value.push('\n'),'r'=>value.push('\r'),'t'=>value.push('\t'),
      '"'=>value.push('"'),'\\'=>value.push('\\'),'0'=>value.push('\0'),
      _=>errors.push(LexError{span:start..pos,message:"unknown escape".into()}),
     }
    }else{value.push(ch);}
   }
   if !terminated{errors.push(LexError{span:start..pos,message:"unterminated string literal".into()});}
   Kind::String(value)
  }else{
   let mut symbol=None;
   for op in ["->","<-",":=","<<",">>","=>","==","!=","<=",">=","&&","||","+=","-=","*=","/=","::","..","??"]{
    if input[start..].starts_with(op){symbol=Some(op);pos+=op.len();break;}
   }
   if symbol.is_none(){
    let s=match c{
     '{'=>"{",'}'=>"}",'('=>"(",')'=>")",'['=>"[",']'=>"]",
     ':'=>":",';'=>";",','=>",",'.'=>".",'='=>"=",'+'=>"+",'-'=>"-",
     '*'=>"*",'/'=>"/",'%'=>"%",'<'=>"<",'>'=>">",'!'=>"!",'&'=>"&",
     '|'=>"|",'?'=>"?",'@'=>"@",'#'=>"#",
     _=>{pos+=c.len_utf8();errors.push(LexError{span:start..pos,message:format!("unexpected character: {c}")});continue;}
    };
    pos+=c.len_utf8();symbol=Some(s);
   }
   Kind::Symbol(symbol.expect("symbol assigned"))
  };
  tokens.push(Token{kind,span:start..pos});
 }
 tokens.push(Token{kind:Kind::Eof,span:pos..pos});
 if errors.is_empty(){Ok(tokens)}else{Err(errors)}
}
#[cfg(test)]
mod tests{
 use super::*;
 #[test]
 fn unicode_and_comments(){
  let ts=tokenize("module 游戏; /* nested /* ok */ */ fn main() { 0x2a }").unwrap();
  assert_eq!(ts[1].kind,Kind::Ident("游戏".into()));
  assert!(ts.iter().any(|t|t.kind==Kind::Integer(42)));
 }
 #[test]
 fn accepts_full_u64_literal_range_without_sign_wrap(){
  let tokens=tokenize("9223372036854775807 9223372036854775808 18446744073709551615 0xffff_ffff_ffff_ffff").unwrap();
  assert_eq!(tokens[0].kind,Kind::Integer(i64::MAX));
  assert_eq!(tokens[1].kind,Kind::UnsignedInteger((i64::MAX as u64)+1));
  assert_eq!(tokens[2].kind,Kind::UnsignedInteger(u64::MAX));
  assert_eq!(tokens[3].kind,Kind::UnsignedInteger(u64::MAX));
  assert!(tokenize("18446744073709551616").is_err());
  assert!(tokenize("0x1_0000_0000_0000_0000").is_err());
 }
 #[test]
 fn checked_binary_octal_hex_decimal_with_separators(){
  let tokens=tokenize("0b1010_0011 0o755 0Xff 1_000_002 0B11 0O10").unwrap();
  let integers=tokens.iter().filter_map(|t|match t.kind{
   Kind::Integer(value)=>Some(value),_=>None
  }).collect::<Vec<_>>();
  assert_eq!(integers,vec![163,493,255,1_000_002,3,8]);
 }
 #[test]
 fn rejects_malformed_numeric_literals_without_silent_token_splits(){
  for source in [
   "0x","0b","0o","0b102","0o98","0xGG",
   "0x_FF","123_","1__0","18446744073709551616",
   "0x10000000000000000","123foo"
  ]{
   let diagnostics=tokenize(source).unwrap_err();
   assert!(!diagnostics.is_empty(),"bad literal accepted: {source}");
   assert_eq!(diagnostics[0].span.start,0);
  }
 }
 #[test]
 fn errors_have_positions(){
  let err=tokenize("fn a(){ \"hello }").unwrap_err();
  assert!(err.iter().any(|e|e.message.contains("unterminated")));
 }
}
