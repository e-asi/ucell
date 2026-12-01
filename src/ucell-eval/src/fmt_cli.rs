//! Lossless source whitespace formatter: preserve literal spellings, comments,
//! token adjacency and line count (including ?LINE).
use std::io::{self,Read,Write};
use ucellc_lexer::{tokenize,Kind,MAX_SOURCE_BYTES};

const USAGE:&str="ucell fmt FILE.cer|- [--check]\n\
Print formatted source to stdout; --check returns 1 when formatting differs.\n\
Normalizes whitespace outside tokens and comments without moving source lines.";

fn horizontal_indent(out:&mut String,spaces:&str){
    let mut column=0usize;
    for b in spaces.bytes(){
        if b==b'\t'{let n=4-column%4;out.extend(std::iter::repeat_n(' ',n));column+=n;}
        else{out.push(' ');column+=1;}
    }
}

// Only modify gaps containing whitespace. A gap containing a comment
// is copied verbatim, so doc comments and nested comments remain intact.
fn gap(out:&mut String,text:&str,mut leading:bool,final_gap:bool){
    if !text.bytes().all(|b|matches!(b,b' '|b'\t'|b'\r'|b'\n')){
        out.push_str(text);return;
    }
    let bytes=text.as_bytes();
    let mut at=0usize;
    while at<bytes.len(){
        let start=at;
        while at<bytes.len()&&matches!(bytes[at],b' '|b'\t'){at+=1;}
        if at<bytes.len(){
            if bytes[at]==b'\r'{
                out.push('\r');at+=1;
                if bytes.get(at)==Some(&b'\n'){out.push('\n');at+=1;}
            }else{out.push('\n');at+=1;}
            leading=true;
        }else if !final_gap{
            if leading{horizontal_indent(out,&text[start..at]);}
            else if at>start{out.push(' ');}
        }
    }
}

fn format_source(source:&str)->Result<String,String>{
    let tokens=tokenize(source).map_err(|errors|errors.into_iter().map(|e|
        format!("{}..{}: {}",e.span.start,e.span.end,e.message)).collect::<Vec<_>>().join("\n"))?;
    let mut out=String::with_capacity(source.len());
    let mut previous=0usize;
    for token in tokens{
        let eof=matches!(token.kind,Kind::Eof);
        let leading=previous==0||source.as_bytes().get(previous-1)==Some(&b'\n');
        gap(&mut out,&source[previous..token.span.start],leading,eof);
        if !eof{out.push_str(&source[token.span.clone()]);}
        previous=token.span.end;
    }
    Ok(out)
}

fn read_source(input:impl Read)->Result<String,String>{
    let mut bytes=Vec::new();
    input.take((MAX_SOURCE_BYTES+1) as u64).read_to_end(&mut bytes).map_err(|e|e.to_string())?;
    if bytes.len()>MAX_SOURCE_BYTES{return Err("formatter source byte budget exceeded".into());}
    String::from_utf8(bytes).map_err(|_|"source must be UTF-8".into())
}

pub(super) fn run(args:&[String])->i32{
    if args==["--help"]{println!("{USAGE}");return 0;}
    let (file,check)=match args{
        [file] if !file.starts_with("--")=>(file,false),
        [file,flag] if !file.starts_with("--")&&flag=="--check"=>(file,true),
        _=>{eprintln!("{USAGE}");return 2;}
    };
    let source=if file=="-"{read_source(io::stdin().lock())}
    else{std::fs::File::open(file).map_err(|e|e.to_string()).and_then(read_source)};
    let result=source.and_then(|source|format_source(&source).map(|formatted|(source,formatted)));
    match result{
        Ok((source,formatted)) if check=>{
            if source==formatted{0}else{eprintln!("{file}: formatting differs");1}
        }
        Ok((_,formatted))=>if io::stdout().lock().write_all(formatted.as_bytes()).is_ok(){0}else{1},
        Err(error)=>{eprintln!("{file}: {error}");1}
    }
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]
    fn normalizes_only_existing_whitespace_and_is_idempotent(){
        let source="f(x: i64): i64 ->  \r\n\t  x  +  1.  \r\n";
        let formatted=format_source(source).unwrap();
        assert_eq!(formatted,"f(x: i64): i64 ->\r\n      x + 1.\r\n");
        assert_eq!(format_source(&formatted).unwrap(),formatted);
    }
    #[test]
    fn preserves_literal_spelling_comments_and_token_adjacency(){
        let source=r#"f(): String ->  // keep   me
    x = r"  raw  ",
    y = """ a
  b  """,
    "${format(/* } */ " x ")}",
    mod:call(x, y)."#;
        let formatted=format_source(source).unwrap();
        let a=tokenize(source).unwrap();let b=tokenize(&formatted).unwrap();
        assert_eq!(a.len(),b.len());
        for (x,y) in a.iter().zip(&b){
            assert_eq!(x.kind,y.kind);
            assert_eq!(&source[x.span.clone()],&formatted[y.span.clone()]);
        }
        for (x,y) in a.windows(2).zip(b.windows(2)){
            if !matches!(x[1].kind,Kind::Eof){
                assert_eq!(x[0].span.end==x[1].span.start,y[0].span.end==y[1].span.start);
            }
        }
        assert_eq!(source.lines().count(),formatted.lines().count());
        assert!(formatted.contains("// keep   me"));
    }
}
