use super::*;
use list_patterns::{indexed_pattern_type, LINKED_HEAD, LINKED_IS_CONS, LINKED_SCAN, LINKED_SKIP,
    MATCH_INDEXED_ITEM, MATCH_INDEXED_TAIL, SCAN, SEQUENCE_COVERAGE, SEQUENCE_INPUT, SEQUENCE_ITEM, SEQUENCE_LEN, SEQUENCE_TAIL};
use celc_parser::{tuple_field, TUPLE_TYPE};

const DIRECT_LIST_LIMIT: u64 = 4;

fn call(name: &str, arguments: Vec<Expr>) -> Expr {
    Expr::Call { callee: Box::new(Expr::Variable(name.into())), arguments }
}

const LINKED_READ_TAIL: &str = "__cel_mod_3_std_4_list__read_pattern_tail";

fn unbox_tail_expr(link_var: &str, _list_ty: &Type, _uid: &str) -> Expr {
    call(LINKED_READ_TAIL, vec![call("clone", vec![Expr::Field {
        base: Box::new(Expr::Variable(link_var.to_owned())),
        name: "tail".into(),
    }])])
}

fn direct_list_tail_chain(source: Expr, list_ty: &Type, depth: u64) -> Expr {
    let mut cur = call("clone", vec![source]);
    for step in 0..depth {
        let link_var = format!("__cel_list_chain_l{step}");
        cur = Expr::Case {
            scrutinee: Box::new(cur),
            arms: vec![
                celc_parser::MatchArm {
                    pattern: celc_parser::Pattern::Variant {
                        name: format!("{LINKED_LIST}::Cons"),
                        binding: Some(link_var.clone()),
                    },
                    body: vec![Statement::Expr(unbox_tail_expr(&link_var, list_ty, &format!("chain_{step}")))],
                },
                celc_parser::MatchArm {
                    pattern: celc_parser::Pattern::Variant {
                        name: format!("{LINKED_LIST}::Empty"),
                        binding: None,
                    },
                    body: vec![Statement::Expr(Expr::Typed { expression: Box::new(Expr::Variable(format!("{LINKED_LIST}::Empty"))), ty: list_ty.clone() })],
                },
            ],
        };
    }
    cur
}

fn direct_list_head_expr(source: Expr, list_ty: &Type) -> Expr {
    let link_var = "__cel_list_head_l".to_string();
    Expr::Case {
        scrutinee: Box::new(source),
        arms: vec![
            celc_parser::MatchArm {
                pattern: celc_parser::Pattern::Variant {
                    name: format!("{LINKED_LIST}::Cons"),
                    binding: Some(link_var.clone()),
                },
                body: vec![Statement::Expr(call("clone", vec![Expr::Field {
                    base: Box::new(Expr::Variable(link_var)),
                    name: "head".into(),
                }]))],
            },
            celc_parser::MatchArm {
                pattern: celc_parser::Pattern::Variant {
                    name: format!("{LINKED_LIST}::Empty"),
                    binding: None,
                },
                body: vec![Statement::Expr(call(LINKED_HEAD, vec![Expr::Typed { expression: Box::new(Expr::Variable(format!("{LINKED_LIST}::Empty"))), ty: list_ty.clone() }]))],
            },
        ],
    }
}

fn direct_list_len_expr(source: Expr, list_ty: &Type, limit: u64) -> Expr {
    fn build(cur: Expr, list_ty: &Type, depth: u64, limit: u64) -> Expr {
        let link_var = format!("__cel_list_pat_l{depth}");
        let cons_body = if depth + 1 >= limit {
            vec![Statement::Expr(Expr::UnsignedInteger(depth + 1))]
        } else {
            let next_var = format!("__cel_list_pat_t{depth}");
            let next_expr = build(Expr::Variable(next_var.clone()), list_ty, depth + 1, limit);
            vec![
                Statement::Let {
                    name: next_var,
                    ty: None,
                    value: unbox_tail_expr(&link_var, list_ty, &format!("len_{depth}")),
                },
                Statement::Expr(next_expr),
            ]
        };
        Expr::Case {
            scrutinee: Box::new(cur),
            arms: vec![
                celc_parser::MatchArm {
                    pattern: celc_parser::Pattern::Variant {
                        name: format!("{LINKED_LIST}::Empty"),
                        binding: None,
                    },
                    body: vec![Statement::Expr(Expr::UnsignedInteger(depth))],
                },
                celc_parser::MatchArm {
                    pattern: celc_parser::Pattern::Variant {
                        name: format!("{LINKED_LIST}::Cons"),
                        binding: Some(link_var),
                    },
                    body: cons_body,
                },
            ],
        }
    }
    build(call("clone", vec![source]), list_ty, 0, limit.max(1))
}

fn is_list(ty: &Type) -> bool {
    ty.name == LINKED_LIST && ty.arguments.len() == 1
}

fn scan_fields(ty: &Type) -> Option<(&Type, &Type)> {
    match (ty.name.as_str(), ty.arguments.as_slice()) {
        (TUPLE_TYPE, [original, heads]) if is_list(original) && heads.name == "Vec" => Some((original, heads)),
        _ => None,
    }
}

fn scan_type(source: Type) -> Type {
    if !is_list(&source) { return source; }
    let heads = Type { name: "Vec".into(), arguments: source.arguments.clone() };
    Type { name: TUPLE_TYPE.into(), arguments: vec![source, heads] }
}

impl State {
    fn sequence_input_hint(&self, value: &Expr, depth: &Expr, locals: &HashMap<String, String>) -> Option<String> {
        if !self.templates.contains_key(LINKED_SCAN) { return None; }
        let Expr::UnsignedInteger(depth @ 1..=32) = depth else { return None; };
        let formal = (0..*depth).fold(typ("_"), |element, _|
            Type { name: LINKED_LIST.into(), arguments: vec![element] });
        self.list_argument_hint(&formal, value, locals)
    }

    pub(super) fn infer_sequence_pattern(&self, name: &str, arguments: &[Expr], locals: &HashMap<String, String>) -> Option<String> {
        match (name, arguments) {
            (SEQUENCE_INPUT, [value, depth]) => self.sequence_input_hint(value, depth, locals)
                .or_else(|| self.infer(value, locals)),
            (SEQUENCE_COVERAGE, [choice, ..]) => self.infer(choice, locals),
            (SEQUENCE_LEN, [_] | [_, _]) => Some("u64".into()),
            (SCAN | SEQUENCE_ITEM | SEQUENCE_TAIL | MATCH_INDEXED_ITEM | MATCH_INDEXED_TAIL, [source, second]) => {
                let source = concrete(&self.infer(source, locals)?).ok()?;
                let result = match (name, scan_fields(&source)) {
                    (SCAN, _) if is_list(&source) && matches!(second, Expr::UnsignedInteger(1..=DIRECT_LIST_LIMIT)) && self.templates.contains_key(LINKED_IS_CONS) => source,
                    (SCAN, _) => scan_type(source),
                    (SEQUENCE_ITEM, Some((_, heads))) => indexed_pattern_type(heads, false)?,
                    (SEQUENCE_ITEM, None) if is_list(&source) => source.arguments.first()?.clone(),
                    (SEQUENCE_TAIL, Some((original, _))) => original.clone(),
                    (SEQUENCE_TAIL, None) if is_list(&source) => source,
                    _ => indexed_pattern_type(&source, matches!(name, SEQUENCE_TAIL | MATCH_INDEXED_TAIL))?,
                };
                type_name(&result).ok()
            }
            _ => None,
        }
    }

    pub(super) fn sequence_pattern_expr(
        &mut self, name: &str, arguments: &[Expr], locals: &HashMap<String, String>, expected: Option<&str>,
    ) -> Result<Option<Expr>> {
        let value = match (name, arguments) {
            (SEQUENCE_INPUT, [value, depth]) => {
                let hint = expected.is_none().then(|| self.sequence_input_hint(value, depth, locals)).flatten();
                self.expr(value, locals, expected.or(hint.as_deref()))?
            }
            (SCAN, [source, limit]) => {
                let source = self.expr(source, locals, None)?;
                let ty = self.sequence_shape(&source, locals)?;
                if is_list(&ty) {
                    if matches!(limit, Expr::UnsignedInteger(1..=DIRECT_LIST_LIMIT)) && self.templates.contains_key(LINKED_IS_CONS) {
                        source
                    } else {
                        self.expr(&call(LINKED_SCAN, vec![source, limit.clone()]), locals, None)?
                    }
                } else if matches!(ty.name.as_str(), "Array" | "Vec" | "Slice") {
                    source
                } else {
                    return fail("bracket pattern requires Array, Vec, Slice or List");
                }
            }
            (SEQUENCE_LEN | SEQUENCE_ITEM | SEQUENCE_TAIL, [source, ..]) => {
                let source = self.expr(source, locals, None)?;
                let ty = self.sequence_shape(&source, locals)?;
                let direct_list = is_list(&ty);
                let list = scan_fields(&ty).is_some();
                let field = |index| Expr::Field { base: Box::new(source.clone()), name: tuple_field(2, index) };
                if name == SEQUENCE_LEN {
                    if direct_list {
                        let limit = match arguments.get(1) {
                            Some(Expr::UnsignedInteger(n)) => *n,
                            _ => 1,
                        };
                        self.expr(&direct_list_len_expr(source, &ty, limit), locals, None)?
                    } else {
                        call("len", vec![if list { field(1) } else { source }])
                    }
                } else {
                    let offset = arguments.get(1).ok_or_else(|| Error("pattern extraction requires an offset".into()))?.clone();
                    match (direct_list, list, name) {
                        (true, _, SEQUENCE_ITEM) => {
                            let target = match &offset {
                                Expr::UnsignedInteger(k @ 0..=DIRECT_LIST_LIMIT) => direct_list_tail_chain(source, &ty, *k),
                                _ => call(LINKED_SKIP, vec![call("clone", vec![source]), offset]),
                            };
                            self.expr(&direct_list_head_expr(target, &ty), locals, None)?
                        }
                        (true, _, SEQUENCE_TAIL) => {
                            match &offset {
                                Expr::UnsignedInteger(0) => source,
                                Expr::UnsignedInteger(k @ 1..=DIRECT_LIST_LIMIT) => {
                                    self.expr(&direct_list_tail_chain(source, &ty, *k), locals, None)?
                                }
                                _ => self.expr(&call(LINKED_SKIP, vec![call("clone", vec![source]), offset]), locals, None)?,
                            }
                        }
                        (_, true, SEQUENCE_TAIL) => self.expr(&call(LINKED_SKIP, vec![call("clone", vec![field(0)]), offset]), locals, None)?,
                        (_, true, SEQUENCE_ITEM) => call(MATCH_INDEXED_ITEM, vec![field(1), offset]),
                        (_, false, SEQUENCE_ITEM) => call(MATCH_INDEXED_ITEM, vec![source, offset]),
                        (_, false, _) => call(MATCH_INDEXED_TAIL, vec![source, offset]),
                        _ => unreachable!(),
                    }
                }
            }
            _ => return Ok(None),
        };
        Ok(Some(value))
    }

    fn sequence_shape(&self, value: &Expr, locals: &HashMap<String, String>) -> Result<Type> {
        self.infer(value, locals).and_then(|name| concrete(&name).ok())
            .ok_or_else(|| Error("cannot infer sequence pattern input type; provide a type annotation".into()))
    }

    pub(super) fn try_direct_list_uncons_case(
        &mut self,
        scrutinee: &Expr,
        arms: &[celc_parser::MatchArm],
        locals: &HashMap<String, String>,
        expected: Option<&str>,
    ) -> Result<Option<Expr>> {
        let Expr::Call { callee, arguments } = scrutinee else { return Ok(None); };
        if !matches!(callee.as_ref(), Expr::Variable(name) if name == SEQUENCE_LEN) {
            return Ok(None);
        }
        let [Expr::Variable(scanned_name), Expr::UnsignedInteger(cutoff @ 1..=DIRECT_LIST_LIMIT)] = arguments.as_slice() else {
            return Ok(None);
        };
        if !self.templates.contains_key(LINKED_IS_CONS) {
            return Ok(None);
        }
        let Some(ty_name) = locals.get(scanned_name) else { return Ok(None); };
        let Ok(ty) = concrete(ty_name) else { return Ok(None); };
        if !is_list(&ty) {
            return Ok(None);
        }
        let cutoff_usize = *cutoff as usize;
        if arms.len() != cutoff_usize + 1 {
            return Ok(None);
        }
        for (i, arm) in arms.iter().enumerate().take(cutoff_usize) {
            if arm.pattern != celc_parser::Pattern::UnsignedInteger(i as u64) {
                return Ok(None);
            }
        }
        if arms[cutoff_usize].pattern != celc_parser::Pattern::Wildcard {
            return Ok(None);
        }

        fn rewrite_list_expr(expr: &mut Expr, scanned: &str, list_ty: &Type, nodes: &[String], links: &[String]) {
            celc_parser::ast_walk::children(expr, &mut |child| rewrite_list_expr(child, scanned, list_ty, nodes, links));
            let replacement = if let Expr::Call { callee, arguments } = expr {
                if let (Expr::Variable(fname), [Expr::Variable(src), Expr::UnsignedInteger(k)]) = (callee.as_ref(), arguments.as_slice()) {
                    if src == scanned {
                        let ku = *k as usize;
                        if fname == SEQUENCE_ITEM && ku < links.len() {
                            Some(call("clone", vec![Expr::Field {
                                base: Box::new(Expr::Variable(links[ku].clone())),
                                name: "head".into(),
                            }]))
                        } else if fname == SEQUENCE_TAIL && ku < nodes.len() {
                            Some(call("clone", vec![Expr::Variable(nodes[ku].clone())]))
                        } else if fname == SEQUENCE_TAIL && ku == links.len() && ku > 0 {
                            Some(unbox_tail_expr(&links[ku - 1], list_ty, &format!("{scanned}_t{ku}")))
                        } else {
                            None
                        }
                    } else { None }
                } else { None }
            } else { None };
            if let Some(new_expr) = replacement {
                *expr = new_expr;
            }
        }

        fn rewrite_body(body: &[Statement], scanned: &str, list_ty: &Type, nodes: &[String], links: &[String]) -> Vec<Statement> {
            let mut cloned = body.to_vec();
            celc_parser::ast_walk::block(&mut cloned, &mut |expr| rewrite_list_expr(expr, scanned, list_ty, nodes, links));
            cloned
        }

        fn build_uncons(
            depth: usize,
            cutoff: usize,
            scanned: &str,
            list_ty: &Type,
            arms: &[celc_parser::MatchArm],
            nodes: &[String],
            links: &[String],
        ) -> Expr {
            let cur_node = nodes[depth].clone();
            let empty_body = rewrite_body(&arms[depth].body, scanned, list_ty, nodes, links);
            let link_var = format!("{scanned}_l{depth}");
            let mut next_links = links.to_vec();
            next_links.push(link_var.clone());
            let cons_body = if depth + 1 < cutoff {
                let next_var = format!("{scanned}_u{}", depth + 1);
                let mut next_nodes = nodes.to_vec();
                next_nodes.push(next_var.clone());
                let nested = build_uncons(depth + 1, cutoff, scanned, list_ty, arms, &next_nodes, &next_links);
                vec![
                    Statement::Let {
                        name: next_var,
                        ty: None,
                        value: unbox_tail_expr(&link_var, list_ty, &format!("{scanned}_u{depth}")),
                    },
                    Statement::Expr(nested),
                ]
            } else {
                rewrite_body(&arms[cutoff].body, scanned, list_ty, nodes, &next_links)
            };
            Expr::Case {
                scrutinee: Box::new(call("clone", vec![Expr::Variable(cur_node)])),
                arms: vec![
                    celc_parser::MatchArm {
                        pattern: celc_parser::Pattern::Variant {
                            name: format!("{LINKED_LIST}::Empty"),
                            binding: None,
                        },
                        body: empty_body,
                    },
                    celc_parser::MatchArm {
                        pattern: celc_parser::Pattern::Variant {
                            name: format!("{LINKED_LIST}::Cons"),
                            binding: Some(link_var),
                        },
                        body: cons_body,
                    },
                ],
            }
        }

        let nodes = vec![scanned_name.clone()];
        let rewritten = build_uncons(0, cutoff_usize, scanned_name, &ty, arms, &nodes, &[]);
        self.expr(&rewritten, locals, expected).map(Some)
    }

    pub(super) fn try_direct_list_uncons_stmt(
        &mut self,
        scrutinee: &Expr,
        arms: &[celc_parser::MatchArm],
        locals: &mut HashMap<String, String>,
        return_type: Option<&str>,
    ) -> Result<Option<Statement>> {
        let Expr::Call { callee, arguments } = scrutinee else { return Ok(None); };
        if !matches!(callee.as_ref(), Expr::Variable(name) if name == SEQUENCE_LEN) {
            return Ok(None);
        }
        let [Expr::Variable(scanned_name), Expr::UnsignedInteger(cutoff @ 1..=DIRECT_LIST_LIMIT)] = arguments.as_slice() else {
            return Ok(None);
        };
        if !self.templates.contains_key(LINKED_IS_CONS) {
            return Ok(None);
        }
        let Some(ty_name) = locals.get(scanned_name) else { return Ok(None); };
        let Ok(ty) = concrete(ty_name) else { return Ok(None); };
        if !is_list(&ty) {
            return Ok(None);
        }
        let cutoff_usize = *cutoff as usize;
        if arms.len() != cutoff_usize + 1 {
            return Ok(None);
        }
        for (i, arm) in arms.iter().enumerate().take(cutoff_usize) {
            if arm.pattern != celc_parser::Pattern::UnsignedInteger(i as u64) {
                return Ok(None);
            }
        }
        if arms[cutoff_usize].pattern != celc_parser::Pattern::Wildcard {
            return Ok(None);
        }

        fn rewrite_list_expr(expr: &mut Expr, scanned: &str, list_ty: &Type, nodes: &[String], links: &[String]) {
            celc_parser::ast_walk::children(expr, &mut |child| rewrite_list_expr(child, scanned, list_ty, nodes, links));
            let replacement = if let Expr::Call { callee, arguments } = expr {
                if let (Expr::Variable(fname), [Expr::Variable(src), Expr::UnsignedInteger(k)]) = (callee.as_ref(), arguments.as_slice()) {
                    if src == scanned {
                        let ku = *k as usize;
                        if fname == SEQUENCE_ITEM && ku < links.len() {
                            Some(call("clone", vec![Expr::Field {
                                base: Box::new(Expr::Variable(links[ku].clone())),
                                name: "head".into(),
                            }]))
                        } else if fname == SEQUENCE_TAIL && ku < nodes.len() {
                            Some(call("clone", vec![Expr::Variable(nodes[ku].clone())]))
                        } else if fname == SEQUENCE_TAIL && ku == links.len() && ku > 0 {
                            Some(unbox_tail_expr(&links[ku - 1], list_ty, &format!("{scanned}_t{ku}")))
                        } else {
                            None
                        }
                    } else { None }
                } else { None }
            } else { None };
            if let Some(new_expr) = replacement {
                *expr = new_expr;
            }
        }

        fn rewrite_body(body: &[Statement], scanned: &str, list_ty: &Type, nodes: &[String], links: &[String]) -> Vec<Statement> {
            let mut cloned = body.to_vec();
            celc_parser::ast_walk::block(&mut cloned, &mut |expr| rewrite_list_expr(expr, scanned, list_ty, nodes, links));
            cloned
        }

        fn build_uncons_stmt(
            depth: usize,
            cutoff: usize,
            scanned: &str,
            list_ty: &Type,
            arms: &[celc_parser::MatchArm],
            nodes: &[String],
            links: &[String],
        ) -> Statement {
            let cur_node = nodes[depth].clone();
            let empty_body = rewrite_body(&arms[depth].body, scanned, list_ty, nodes, links);
            let link_var = format!("{scanned}_l{depth}");
            let mut next_links = links.to_vec();
            next_links.push(link_var.clone());
            let cons_body = if depth + 1 < cutoff {
                let next_var = format!("{scanned}_u{}", depth + 1);
                let mut next_nodes = nodes.to_vec();
                next_nodes.push(next_var.clone());
                let nested = build_uncons_stmt(depth + 1, cutoff, scanned, list_ty, arms, &next_nodes, &next_links);
                vec![
                    Statement::Let {
                        name: next_var,
                        ty: None,
                        value: unbox_tail_expr(&link_var, list_ty, &format!("{scanned}_u{depth}")),
                    },
                    nested,
                ]
            } else {
                rewrite_body(&arms[cutoff].body, scanned, list_ty, nodes, &next_links)
            };
            Statement::Match {
                scrutinee: call("clone", vec![Expr::Variable(cur_node)]),
                arms: vec![
                    celc_parser::MatchArm {
                        pattern: celc_parser::Pattern::Variant {
                            name: format!("{LINKED_LIST}::Empty"),
                            binding: None,
                        },
                        body: empty_body,
                    },
                    celc_parser::MatchArm {
                        pattern: celc_parser::Pattern::Variant {
                            name: format!("{LINKED_LIST}::Cons"),
                            binding: Some(link_var),
                        },
                        body: cons_body,
                    },
                ],
            }
        }

        let nodes = vec![scanned_name.clone()];
        let rewritten = build_uncons_stmt(0, cutoff_usize, scanned_name, &ty, arms, &nodes, &[]);
        let mut stmts = self.body(&[rewritten], locals, return_type)?;
        Ok(stmts.pop())
    }

    pub(super) fn sequence_coverage<'a>(&self, choice: &'a Expr, locals: &HashMap<String, String>) -> (&'a Expr, bool) {
        if let Expr::Call { callee, arguments } = choice {
            if let [selector, subject, Expr::UnsignedInteger(tail_min), exact @ ..] = arguments.as_slice() {
                if matches!(callee.as_ref(), Expr::Variable(name) if name == SEQUENCE_COVERAGE) {
                    let length = self.sequence_shape(subject, locals).ok().filter(|ty| ty.name == "Array")
                        .and_then(|ty| ty.arguments.get(1)?.name.parse::<u64>().ok());
                    let complete = length.is_some_and(|length| {
                        (*tail_min != u64::MAX && length >= *tail_min)
                            || exact.iter().any(|item| matches!(item, Expr::UnsignedInteger(n) if *n == length))
                    });
                    return (selector, complete);
                }
            }
        }
        (choice, false)
    }
}
