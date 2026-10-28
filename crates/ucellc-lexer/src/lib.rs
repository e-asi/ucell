//! UTF-8 tokenization with byte spans for the .cer language.
use std::ops::Range;

#[derive(Clone,Debug,PartialEq,Eq)]
pub enum Kind {
    Ident(String),
    Integer(i64),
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
   pos+=1;
   if input[start..].starts_with("0x"){
    pos=start+2;
    while input.as_bytes().get(pos).is_some_and(|c|c.is_ascii_hexdigit()||*c==b'_'){pos+=1;}
    let digits=input[start+2..pos].replace('_',"");
    match i64::from_str_radix(&digits,16){
     Ok(n)=>Kind::Integer(n),
     Err(_)=>{errors.push(LexError{span:start..pos,message:"invalid hexadecimal integer".into()});continue;}
    }
   }else{
    while input.as_bytes().get(pos).is_some_and(|c|c.is_ascii_digit()||*c==b'_'){pos+=1;}
    let digits=input[start..pos].replace('_',"");
    match digits.parse::<i64>(){
     Ok(n)=>Kind::Integer(n),
     Err(_)=>{errors.push(LexError{span:start..pos,message:"integer overflow".into()});continue;}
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
   for op in ["->","=>","==","!=","<=",">=","&&","||","+=","-=","*=","/=","::","..","??"]{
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
 fn errors_have_positions(){
  let err=tokenize("fn a(){ \"hello }").unwrap_err();
  assert!(err.iter().any(|e|e.message.contains("unterminated")));
 }
}
