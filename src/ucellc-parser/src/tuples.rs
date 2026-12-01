use super::*;

impl Parser<'_> {
    pub(super) fn tuple_type(&mut self, depth: usize) -> Result<Type, Diagnostic> {
        let mut arguments = Vec::new();
        while !self.eat("}") {
            if arguments.len() == MAX_TUPLE_FIELDS {
                return self.fail("tuple exceeds 32 fields");
            }
            arguments.push(self.ty_bounded(depth + 1)?);
            if !self.eat(",") {
                self.expect("}")?;
                break;
            }
        }
        if arguments.is_empty() {
            return self.fail("tuple requires at least one field");
        }
        Ok(Type { name: TUPLE_TYPE.into(), arguments })
    }

    pub(super) fn tuple_literal(&mut self) -> Result<Expr, Diagnostic> {
        let mut values = Vec::new();
        while !self.eat("}") {
            if values.len() == MAX_TUPLE_FIELDS {
                return self.fail("tuple exceeds 32 fields");
            }
            values.push(self.expression(0)?);
            if !self.eat(",") {
                self.expect("}")?;
                break;
            }
        }
        let arity = values.len();
        if arity == 0 {
            return self.fail("tuple requires at least one field");
        }
        Ok(Expr::Record {
            name: TUPLE_TYPE.into(),
            fields: values.into_iter().enumerate().map(|(index, value)| (tuple_field(arity, index), value)).collect(),
        })
    }

    pub(super) fn starts_tuple_statement(&self) -> bool {
        self.first_brace_separator() == Some(",")
    }

    pub(super) fn first_brace_separator(&self) -> Option<&'static str> {
        let mut closers=Vec::new();
        for index in self.pos+1..self.tokens.len(){
            let token=&self.tokens[index];
            if syntax_boundaries::advance_word(&self.tokens,index,&mut closers){continue;}
            match token.kind{
                Kind::Symbol("{")=>closers.push("}"),
                Kind::Symbol("(")=>closers.push(")"),
                Kind::Symbol("[")=>closers.push("]"),
                Kind::Symbol("<<")=>closers.push(">>"),
                Kind::Symbol(close @ ("}"|")"|"]"|">>"))|Kind::Keyword(close @ "end")
                    if closers.last().is_some_and(|expected|syntax_boundaries::matches_close(expected,close))=>{closers.pop();}
                Kind::Symbol(separator @ (","|";"|"}")) if closers.is_empty()=>return Some(separator),
                Kind::Eof=>break,
                _=>{}
            }
        }
        None
    }
}
