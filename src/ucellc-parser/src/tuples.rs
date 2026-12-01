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
        let mut depth = 0;
        for token in &self.tokens[self.pos + 1..] {
            match token.kind {
                Kind::Symbol("{" | "(" | "[" | "<<") | Kind::Keyword("begin" | "if" | "case" | "else") => depth += 1,
                Kind::Symbol("}" | ")" | "]" | ">>") | Kind::Keyword("end") if depth != 0 => depth -= 1,
                Kind::Symbol(separator @ ("," | ";" | "}")) if depth == 0 => return Some(separator),
                _ => {}
            }
        }
        None
    }
}
