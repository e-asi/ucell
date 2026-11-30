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
                Statement::Let { name: cur_var.clone(), ty: None, value: start },
                Statement::Let { name: end_var.clone(), ty: None, value: end },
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
                Statement::Let { name: cur_var.clone(), ty: None, value: start },
                Statement::Let { name: end_var.clone(), ty: None, value: end },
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
        let (inner, multiline) = if let Some(s) = raw.strip_prefix("\"\"\"").and_then(|s| s.strip_suffix("\"\"\"")) {
            (s, true)
        } else if let Some(s) = raw.strip_prefix('"').and_then(|s| s.strip_suffix('"')) {
            (s, false)
        } else {
            return Ok(Expr::String(value));
        };
        let bytes = inner.as_bytes();
        let mut parts: Vec<Expr> = Vec::new();
        let mut literal = String::new();
        let mut i = 0usize;
        let mut found_interpolation = false;
        while i < bytes.len() {
            if multiline && inner[i..].starts_with("\r\n") {
                literal.push('\n');
                i += 2;
                continue;
            }
            if bytes[i] == b'\\' && i + 1 < bytes.len() {
                let next = inner[i + 1..].chars().next().unwrap();
                i += 1 + next.len_utf8();
                match next {
                    'n' => literal.push('\n'),
                    'r' => literal.push('\r'),
                    't' => literal.push('\t'),
                    '"' => literal.push('"'),
                    '\\' => literal.push('\\'),
                    '0' => literal.push('\0'),
                    '$' => literal.push('$'),
                    'x' | 'u' => match ucellc_lexer::string_escape(inner, &mut i, next) {
                        Ok(ch) => literal.push(ch),
                        Err(message) => return Err(Diagnostic { span, message: message.into() }),
                    },
                    _ => return Err(Diagnostic { span, message: "unknown escape".into() }),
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
        let mut folded: Vec<Expr> = Vec::with_capacity(parts.len());
        for part in parts {
            match (folded.last_mut(), part) {
                (Some(Expr::String(prev)), Expr::String(next)) => prev.push_str(&next),
                (_, other) => folded.push(other),
            }
        }
        let mut iter = folded.into_iter();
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

#[cfg(test)]
mod sugar_tests {
    use super::*;

    #[test]
    fn range_for_evaluates_start_before_end() {
        for src in [
            "fn f() { for i in first()..second() { x = i; } }",
            "fn f() { for i in first()..=second() { x = i; } }",
        ] {
            let program = parse(src).expect("parse range for");
            let Item::Function(func) = &program.items[0] else { panic!("expected fn") };
            let Statement::Block(stmts) = &func.body[0] else { panic!("expected block") };
            let Statement::Let { value: Expr::Call { callee: first_callee, .. }, .. } = &stmts[0] else {
                panic!("expected first let to be start call: {:?}", stmts[0]);
            };
            let Statement::Let { value: Expr::Call { callee: second_callee, .. }, .. } = &stmts[1] else {
                panic!("expected second let to be end call: {:?}", stmts[1]);
            };
            assert!(matches!(first_callee.as_ref(), Expr::Variable(name) if name == "first"));
            assert!(matches!(second_callee.as_ref(), Expr::Variable(name) if name == "second"));
        }
    }

    #[test]
    fn interpolation_decodes_hex_unicode_and_multiline_crlf() {
        let src = r#"fn f(): String -> x = "ok", "\x41\u{03BB}-${x}-\${no}"."#;
        let program = parse(src).expect("parse interpolation");
        let Item::Function(func) = &program.items[0] else { panic!("expected fn") };
        let dbg = format!("{:?}", func.body);
        assert!(dbg.contains("Aλ-"), "expected decoded hex+unicode prefix in {dbg}");
        assert!(dbg.contains("-${no}"), "expected escaped dollar in {dbg}");

        let crlf = "fn f(): String -> x = \"1\", \"\"\"a\r\n${x}\r\nb\"\"\".";
        let program = parse(crlf).expect("parse multiline interpolation");
        let dbg = format!("{:?}", program.items[0]);
        assert!(!dbg.contains("\\r\\n"), "CRLF should normalize to LF: {dbg}");
    }

    #[test]
    fn multi_clause_rejects_conflicting_param_or_return_types() {
        let bad_param = "f(1: i64): i64 -> 1;\nf(x: u64): i64 -> 2.";
        let err = parse(bad_param).expect_err("conflicting param type must fail");
        assert!(err.iter().any(|d| d.message.contains("clause parameter type")), "{err:?}");

        let bad_ret = "f(1): i64 -> 1;\nf(_): bool -> true.";
        let err = parse(bad_ret).expect_err("conflicting return type must fail");
        assert!(err.iter().any(|d| d.message.contains("clause return type")), "{err:?}");
    }
}
