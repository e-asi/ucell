//! Conservative lexer-preserving formatter. Never rewrites literals,
//! comment text, token adjacency, or source line numbers (?LINE).
//! This is a whitespace normalizer, not a grammar-rewriting pretty printer.
use ucellc_lexer::{Kind,LexError,tokenize};

fn gap(text:&str,at_line_start:bool,out:&mut String)->bool{
    // Non-ASCII whitespace and comments are preserved byte for byte.
    if !text.bytes().all(|b|matches!(b,b' '|b'\t'|b'\r'|b'\n')){
        out.push_str(text);return true;
    }
    if !text.contains('\n')&&!text.contains('\r')&&!at_line_start{
        if !text.is_empty(){out.push(' ');}
        return true;
    }
    // Preserve newline count and CRLF spelling. Strip trailing horizontal
    // spaces, retain indentation depth, and expand tabs to four-column stops.
    let bytes=text.as_bytes();
    let mut index=0;
    let mut columns=0usize;
    while index<bytes.len(){
        match bytes[index]{
            b' '=>{columns+=1;index+=1;}
            b'\t'=>{columns+=4-columns%4;index+=1;}
            b'\r'=>{
                out.push('\r');index+=1;
                if bytes.get(index)==Some(&b'\n'){out.push('\n');index+=1;}
                columns=0;
            }
            b'\n'=>{out.push('\n');columns=0;index+=1;}
            _=>unreachable!("validated whitespace"),
        }
    }
    // Do not increase hostile input size without a bound.
    if columns<=ucellc_lexer::MAX_SOURCE_BYTES.saturating_sub(out.len()){
        out.extend(std::iter::repeat_n(' ',columns));
        true
    }else{
        false
    }
}

pub fn format_source(source:&str)->Result<String,Vec<LexError>>{
    let tokens=tokenize(source)?;
    let mut out=String::with_capacity(source.len());
    let mut previous=0;
    for token in &tokens{
        if token.kind==Kind::Eof{break;}
        if !gap(&source[previous..token.span.start],previous==0,&mut out)
            || token.span.len()>ucellc_lexer::MAX_SOURCE_BYTES.saturating_sub(out.len()){
            return Err(vec![LexError{span:0..source.len(),message:"formatted source byte budget exceeded".into()}]);
        }
        out.push_str(&source[token.span.clone()]);
        previous=token.span.end;
    }
    // Preserve trailing comments. Whitespace-only suffix can lose trailing
    // spaces, but not its line endings (stable source positions).
    let suffix=&source[previous..];
    if suffix.bytes().all(|b|matches!(b,b' '|b'\t'|b'\r'|b'\n')){
        for c in suffix.chars().filter(|c|matches!(c,'\r'|'\n')){out.push(c);}
    }else{out.push_str(suffix);}
    let formatted=tokenize(&out)?;
    if source.matches('\n').count()!=out.matches('\n').count(){
        return Err(vec![LexError{span:0..source.len(),message:"formatter would change source line numbers".into()}]);
    }
    let same=tokens.len()==formatted.len()&&tokens.iter().zip(&formatted).all(|(a,b)|
        a.kind==b.kind&&source[a.span.clone()]==out[b.span.clone()])
        &&tokens.windows(2).zip(formatted.windows(2)).all(|(a,b)|
            a[1].kind==Kind::Eof||((a[0].span.end==a[1].span.start)==(b[0].span.end==b[1].span.start)));
    if !same{
        return Err(vec![LexError{span:0..source.len(),message:"formatter would change token identity or adjacency".into()}]);
    }
    Ok(out)
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]
    fn preserves_literals_comments_adjacency_and_line_count(){
        let source="f():  String ->  \r\n\t// untouched   \r\n\t x = \"a  b\",  \r\n\t x.\r\n";
        let output=format_source(source).unwrap();
        assert!(output.contains("f(): String ->"));
        assert!(output.contains("// untouched   "));
        assert!(output.contains("\"a  b\""));
        assert_eq!(source.matches('\n').count(),output.matches('\n').count());
        assert_eq!(format_source(&output).unwrap(),output);
        let source="f(): i64 -> mod : value(), mod:value(), record.field.";
        let output=format_source(source).unwrap();
        assert!(output.contains("mod : value()"));
        assert!(output.contains("mod:value()"));
        assert!(output.contains("record.field"));
    }
    #[test]
    fn packed_words_reparse_after_formatting(){
        let source="fn pack(n:i64)->Binary { return  <<(n+1):64/little-signed>>; }";
        let formatted=format_source(source).unwrap();
        assert_eq!(crate::parse(source).unwrap().items,crate::parse(&formatted).unwrap().items);
        assert!(formatted.contains("<<") && formatted.contains(":64/little-signed>>"));
    }
    #[test]
    fn invalid_source_is_not_rewritten(){
        assert!(format_source("f() -> \"unterminated.").is_err());
    }
}
