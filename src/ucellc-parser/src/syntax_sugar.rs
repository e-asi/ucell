use super::*;

impl Parser<'_> {
    /// Desugar `for i in start..end { body }` and `for i in start..=end { body }`
    /// into overflow-safe `while` loops that preserve `break` and `continue`.
    pub(super) fn desugar_range_for(
        &mut self,
        name: String,
        start: Expr,
        end: Expr,
        inclusive: bool,
        body: Vec<Statement>,
    ) -> Statement {
        let id = self.binding_id();
        let end_var = format!("__ucell_range_end_{id}");
        let cur_var = format!("__ucell_range_cur_{id}");
        if !inclusive {
            let mut loop_body = Vec::with_capacity(body.len() + 2);
            loop_body.push(Statement::Let {
                name,
                ty: None,
                value: Expr::Variable(cur_var.clone()),
            });
            loop_body.push(Statement::Expr(Expr::Binary {
                operator: "=".into(),
                left: Box::new(Expr::Variable(cur_var.clone())),
                right: Box::new(Expr::Binary {
                    operator: "+".into(),
                    left: Box::new(Expr::Variable(cur_var.clone())),
                    right: Box::new(Expr::Integer(1)),
                }),
            }));
            loop_body.extend(body);
            Statement::Block(vec![
                Statement::Let { name: end_var.clone(), ty: None, value: end },
                Statement::Let { name: cur_var.clone(), ty: None, value: start },
                Statement::While {
                    condition: Expr::Binary {
                        operator: "<".into(),
                        left: Box::new(Expr::Variable(cur_var)),
                        right: Box::new(Expr::Variable(end_var)),
                    },
                    body: loop_body,
                },
            ])
        } else {
            let done_var = format!("__ucell_range_done_{id}");
            let mut loop_body = Vec::with_capacity(body.len() + 2);
            loop_body.push(Statement::Let {
                name,
                ty: None,
                value: Expr::Variable(cur_var.clone()),
            });
            loop_body.push(Statement::If {
                condition: Expr::Binary {
                    operator: "==".into(),
                    left: Box::new(Expr::Variable(cur_var.clone())),
                    right: Box::new(Expr::Variable(end_var.clone())),
                },
                then_body: vec![Statement::Expr(Expr::Binary {
                    operator: "=".into(),
                    left: Box::new(Expr::Variable(done_var.clone())),
                    right: Box::new(Expr::Boolean(true)),
                })],
                else_body: vec![Statement::Expr(Expr::Binary {
                    operator: "=".into(),
                    left: Box::new(Expr::Variable(cur_var.clone())),
                    right: Box::new(Expr::Binary {
                        operator: "+".into(),
                        left: Box::new(Expr::Variable(cur_var.clone())),
                        right: Box::new(Expr::Integer(1)),
                    }),
                })],
            });
            loop_body.extend(body);
            Statement::Block(vec![
                Statement::Let { name: end_var.clone(), ty: None, value: end },
                Statement::Let { name: cur_var.clone(), ty: None, value: start },
                Statement::Let {
                    name: done_var.clone(),
                    ty: None,
                    value: Expr::Binary {
                        operator: ">".into(),
                        left: Box::new(Expr::Variable(cur_var)),
                        right: Box::new(Expr::Variable(end_var)),
                    },
                },
                Statement::While {
                    condition: Expr::Unary {
                        operator: "!".into(),
                        operand: Box::new(Expr::Variable(done_var)),
                    },
                    body: loop_body,
                },
            ])
        }
    }

    /// Lower `"hello ${expr}!"` string interpolation into `str_concat` chains.
    /// Raw strings (`r"..."`) and escaped `\${` are left untouched.
    pub(super) fn string_expression(&mut self, value: String, span: Range<usize>) -> Result<Expr, Diagnostic> {
        let Some(raw) = self.macros.source.get(span.clone()) else {
            return Ok(Expr::String(value));
        };
        if raw.starts_with("r\"") || !raw.contains("${") {
            return Ok(Expr::String(value));
        }
        let inner = if let Some(s) = raw.strip_prefix("\"\"\"").and_then(|s| s.strip_suffix("\"\"\"")) {
            s
        } else if let Some(s) = raw.strip_prefix('"').and_then(|s| s.strip_suffix('"')) {
            s
        } else {
            return Ok(Expr::String(value));
        };
        let bytes = inner.as_bytes();
        let mut parts: Vec<Expr> = Vec::new();
        let mut literal = String::new();
        let mut i = 0usize;
        let mut found_interpolation = false;
        while i < bytes.len() {
            if bytes[i] == b'\\' && i + 1 < bytes.len() {
                // Keep escapes intact by delegating literal segments to lexer unescaping
                // or decoding common escapes directly.
                let next = inner[i + 1..].chars().next().unwrap();
                match next {
                    'n' => { literal.push('\n'); i += 2; }
                    'r' => { literal.push('\r'); i += 2; }
                    't' => { literal.push('\t'); i += 2; }
                    '"' => { literal.push('"'); i += 2; }
                    '\\' => { literal.push('\\'); i += 2; }
                    '0' => { literal.push('\0'); i += 2; }
                    '$' => { literal.push('$'); i += 2; }
                    _ => {
                        literal.push('\\');
                        literal.push(next);
                        i += 1 + next.len_utf8();
                    }
                }
                continue;
            }
            if bytes[i] == b'$' && i + 1 < bytes.len() && bytes[i + 1] == b'{' {
                found_interpolation = true;
                if !literal.is_empty() {
                    parts.push(Expr::String(std::mem::take(&mut literal)));
                }
                i += 2;
                let expr_start = i;
                let mut depth = 1usize;
                let mut in_str = false;
                while i < bytes.len() && depth > 0 {
                    let b = bytes[i];
                    if b == b'\\' && in_str && i + 1 < bytes.len() {
                        i += 2;
                        continue;
                    }
                    if b == b'"' { in_str = !in_str; }
                    else if !in_str && b == b'{' { depth += 1; }
                    else if !in_str && b == b'}' { depth -= 1; if depth == 0 { break; } }
                    i += 1;
                }
                if depth != 0 {
                    return Err(Diagnostic { span, message: "unterminated ${...} string interpolation".into() });
                }
                let expr_src = inner[expr_start..i].trim();
                if expr_src.is_empty() {
                    return Err(Diagnostic { span, message: "empty ${} string interpolation".into() });
                }
                i += 1; // consume '}'
                let expr = self.parse_interpolated_expr(expr_src, &span)?;
                parts.push(expr);
                continue;
            }
            let ch = inner[i..].chars().next().unwrap();
            literal.push(ch);
            i += ch.len_utf8();
        }
        if !found_interpolation {
            return Ok(Expr::String(value));
        }
        if !literal.is_empty() {
            parts.push(Expr::String(literal));
        }
        let mut iter = parts.into_iter();
        let Some(first) = iter.next() else {
            return Ok(Expr::String(String::new()));
        };
        Ok(iter.fold(first, |acc, part| Expr::Call {
            callee: Box::new(Expr::Variable("str_concat".into())),
            arguments: vec![acc, part],
        }))
    }

    fn parse_interpolated_expr(&self, source: &str, span: &Range<usize>) -> Result<Expr, Diagnostic> {
        let tokens = tokenize(source).map_err(|errors| Diagnostic {
            span: span.clone(),
            message: format!("invalid interpolation expression: {}", errors[0].message),
        })?;
        let mut sub = Parser::new(tokens);
        sub.macros.source = source;
        sub.macros.file = self.macros.file;
        sub.macros.module = self.macros.module.clone();
        sub.macros.function = self.macros.function.clone();
        sub.macros.definitions = self.macros.definitions.clone();
        let expr = sub.expression(0).map_err(|e| Diagnostic { span: span.clone(), message: e.message })?;
        if !sub.eof() {
            return Err(Diagnostic { span: span.clone(), message: "unexpected trailing tokens in ${...} interpolation".into() });
        }
        Ok(expr)
    }
}
