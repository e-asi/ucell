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
        let end_var = format!("{TUPLE_BINDING_PREFIX}range_end_{id}");
        let cur_var = format!("{TUPLE_BINDING_PREFIX}range_cur_{id}");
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
            let done_var = format!("{TUPLE_BINDING_PREFIX}range_done_{id}");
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

    /// A stepped range evaluates start, end and step once, in that order.
    /// Positive steps must fit the counter type. Check the distance
    /// without overflowing at either signed or unsigned integer boundaries.
    /// Advance before the user body so continue never skips the advance.
    pub(super) fn desugar_stepped_range_for(
        &mut self,name:String,start:Expr,end:Expr,step:Expr,inclusive:bool,body:Vec<Statement>,
    )->Statement{
        fn var(name:&str)->Expr{Expr::Variable(name.to_owned())}
        fn bin(op:&str,left:Expr,right:Expr)->Expr{
            Expr::Binary{operator:op.into(),left:Box::new(left),right:Box::new(right)}
        }
        fn bind(name:String,value:Expr)->Statement{Statement::Let{name,ty:None,value}}
        fn assign(name:&str,value:Expr)->Statement{Statement::Expr(bin("=",var(name),value))}
        let id=self.binding_id();
        let cur=format!("{TUPLE_BINDING_PREFIX}range_cur_{id}");
        let limit=format!("{TUPLE_BINDING_PREFIX}range_end_{id}");
        let stride=format!("{TUPLE_BINDING_PREFIX}range_step_{id}");
        let done=format!("{TUPLE_BINDING_PREFIX}range_done_{id}");
        let zero=||Expr::Integer(0);
        let advance_op=if inclusive{"<="}else{"<"};
        // end - cur is safe when both have the same sign (also for
        // unsigned integers). If signed cur < 0 <= end, use end - step:
        // subtracting a positive representable step from a nonnegative
        // signed integer cannot overflow.
        let crosses_zero=bin("&&",bin("<",var(&cur),zero()),bin(">=",var(&limit),zero()));
        let advance=Expr::Case{scrutinee:Box::new(crosses_zero),arms:vec![
            MatchArm{pattern:Pattern::Bool(true),body:vec![Statement::Expr(
                bin(advance_op,var(&cur),bin("-",var(&limit),var(&stride))))]},
            MatchArm{pattern:Pattern::Bool(false),body:vec![Statement::Expr(
                bin(advance_op,var(&stride),bin("-",var(&limit),var(&cur))))]},
        ]};
        let mut loop_body=Vec::with_capacity(body.len()+2);
        loop_body.push(bind(name,var(&cur)));
        loop_body.push(Statement::If{
            condition:advance,
            then_body:vec![assign(&cur,bin("+",var(&cur),var(&stride)))],
            else_body:vec![assign(&done,Expr::Boolean(true))],
        });
        loop_body.extend(body);
        Statement::Block(vec![
            bind(cur.clone(),start),
            bind(limit.clone(),end),
            // Integer zero with the counter's exact type also supplies
            // contextual typing to integer-literal steps.
            bind(stride.clone(),bin("+",bin("band",var(&cur),zero()),step)),
            Statement::Expr(Expr::Call{
                callee:Box::new(Expr::Variable("assert".into())),
                arguments:vec![bin(">",var(&stride),zero())],
            }),
            bind(done.clone(),bin(if inclusive{">"}else{">="},var(&cur),var(&limit))),
            Statement::While{
                condition:Expr::Unary{operator:"!".into(),operand:Box::new(var(&done))},
                body:loop_body,
            },
        ])
    }

    /// A literal step is contextually typed by the counter. Test the
    /// remaining distance without overflowing signed or unsigned arithmetic.
    /// Advance before executing the body so continue cannot skip advancement.
    pub(super) fn desugar_stepped_range_for(
        &mut self,name:String,start:Expr,end:Expr,inclusive:bool,
        descending:bool,step:Expr,body:Vec<Statement>,
    )->Statement{
        if !descending&&step==Expr::Integer(1){
            return self.desugar_range_for(name,start,end,inclusive,body);
        }
        let id=self.binding_id();
        let current=format!("{TUPLE_BINDING_PREFIX}step_cur_{id}");
        let limit=format!("{TUPLE_BINDING_PREFIX}step_end_{id}");
        let done=format!("{TUPLE_BINDING_PREFIX}step_done_{id}");
        let var=|name:&str|Expr::Variable(name.into());
        let binary=|op:&str,left:Expr,right:Expr|Expr::Binary{
            operator:op.into(),left:Box::new(left),right:Box::new(right),
        };
        let assign=|name:&str,value:Expr|Statement::Expr(binary("=",var(name),value));
        let zero=||Expr::Integer(0);
        let outside=||binary(match (descending,inclusive){
            (false,false)=>">=",(false,true)=>">",(true,false)=>"<=",(true,true)=>"<",
        },var(&current),var(&limit));
        // If the endpoints straddle zero, adding/subtracting a representable
        // positive magnitude is safe. Otherwise their ordered difference
        // fits the counter type. Short circuit before forming that difference.
        let cross_zero=if descending{
            binary("&&",binary(">=",var(&current),zero()),binary("<",var(&limit),zero()))
        }else{
            binary("&&",binary("<",var(&current),zero()),binary(">=",var(&limit),zero()))
        };
        let distance=if descending{
            binary("-",var(&current),var(&limit))
        }else{
            binary("-",var(&limit),var(&current))
        };
        let can_advance=binary("||",cross_zero,binary("<=",step.clone(),distance));
        let next=binary(if descending{"-"}else{"+"},var(&current),step);
        let mut loop_body=vec![
            Statement::Let{name,ty:None,value:var(&current)},
            Statement::If{
                condition:can_advance,
                then_body:vec![assign(&current,next),assign(&done,outside())],
                else_body:vec![assign(&done,Expr::Boolean(true))],
            },
        ];
        loop_body.extend(body);
        Statement::Block(vec![
            Statement::Let{name:current.clone(),ty:None,value:start},
            Statement::Let{name:limit.clone(),ty:None,value:end},
            Statement::Let{name:done.clone(),ty:None,value:outside()},
            Statement::While{
                condition:Expr::Unary{operator:"!".into(),operand:Box::new(var(&done))},
                body:loop_body,
            },
        ])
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
                let end = ucellc_lexer::interpolation_end(inner, expr_start)
                    .map_err(|message| Diagnostic { span: span.clone(), message: message.into() })?;
                let expr_src = &inner[expr_start..end];
                let offset = span.start + if multiline { 3 } else { 1 } + expr_start;
                if expr_src.trim().is_empty() {
                    return Err(Diagnostic { span: offset..offset+expr_src.len(), message: "empty string interpolation".into() });
                }
                i = end + 1;
                let expr = self.parse_interpolated_expr(expr_src, offset)?;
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

    fn parse_interpolated_expr(&mut self, source: &str, offset: usize) -> Result<Expr, Diagnostic> {
        let mut tokens = tokenize(source).map_err(|errors| {
            let error = &errors[0];
            Diagnostic {
                span: offset+error.span.start..offset+error.span.end,
                message: format!("invalid interpolation expression: {}", error.message),
            }
        })?;
        for token in &mut tokens {
            token.span.start += offset;
            token.span.end += offset;
        }
        self.parse_interpolation_tokens(tokens)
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
    fn interpolation_shares_lexical_regions_and_lifted_functions() {
        for source in [
            r#"f(): String -> "${format(/* } */ 42)}"."#,
            r#"f(): String -> "${format(c'}', '}', "}")}"."#,
            r#"f(): String -> "${format("${format("}")}")}"."#,
            r#"f(): String -> "${format(fn (x: i64): i64 -> x end)}"."#,
        ] {
            let program=parse(source).expect("parse embedded expression");
            if source.contains("fn ("){
                assert!(program.items.iter().any(|item|matches!(item,Item::Function(f) if is_anonymous_name(&f.name))));
            }
        }
    }

    #[test]
    fn interpolation_rejects_reserved_symbols_and_reports_inner_span() {
        let source=r#"f(): String -> "prefix ${__ucell_lambda_fake} suffix"."#;
        let errors=parse(source).expect_err("reserved identifier");
        assert!(errors.iter().any(|e|source.get(e.span.clone())==Some("__ucell_lambda_fake")));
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
