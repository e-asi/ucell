use super::*;
use list_patterns::{indexed_pattern_type, LINKED_HEAD, LINKED_IS_CONS, LINKED_SCAN, LINKED_SKIP, LINKED_TAIL,
    MATCH_INDEXED_ITEM, MATCH_INDEXED_TAIL, SCAN, SEQUENCE_COVERAGE, SEQUENCE_INPUT, SEQUENCE_ITEM, SEQUENCE_LEN, SEQUENCE_TAIL};
use celc_parser::{tuple_field, TUPLE_TYPE};

const DIRECT_LIST_LIMIT: u64 = 4;

fn call(name: &str, arguments: Vec<Expr>) -> Expr {
    Expr::Call { callee: Box::new(Expr::Variable(name.into())), arguments }
}

fn direct_list_tail_chain(source: Expr, depth: u64) -> Expr {
    let mut cur = call("clone", vec![source]);
    for _ in 0..depth {
        cur = call(LINKED_TAIL, vec![cur]);
    }
    cur
}

fn direct_list_len_expr(source: Expr, limit: u64) -> Expr {
    fn build(cur: Expr, depth: u64, limit: u64) -> Expr {
        let probe = call(LINKED_IS_CONS, vec![call("clone", vec![cur.clone()])]);
        if depth + 1 >= limit {
            if depth == 0 {
                probe
            } else {
                Expr::Binary {
                    operator: "+".into(),
                    left: Box::new(Expr::UnsignedInteger(depth)),
                    right: Box::new(probe),
                }
            }
        } else {
            let next_var = format!("__cel_list_pat_t{depth}");
            let next_expr = build(Expr::Variable(next_var.clone()), depth + 1, limit);
            Expr::Case {
                scrutinee: Box::new(probe),
                arms: vec![
                    celc_parser::MatchArm {
                        pattern: celc_parser::Pattern::UnsignedInteger(0),
                        body: vec![Statement::Expr(Expr::UnsignedInteger(depth))],
                    },
                    celc_parser::MatchArm {
                        pattern: celc_parser::Pattern::Wildcard,
                        body: vec![
                            Statement::Let {
                                name: next_var,
                                ty: None,
                                value: call(LINKED_TAIL, vec![cur]),
                            },
                            Statement::Expr(next_expr),
                        ],
                    },
                ],
            }
        }
    }
    if limit <= 1 {
        call(LINKED_IS_CONS, vec![call("clone", vec![source])])
    } else {
        build(call("clone", vec![source]), 0, limit)
    }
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
                        self.expr(&direct_list_len_expr(source, limit), locals, None)?
                    } else {
                        call("len", vec![if list { field(1) } else { source }])
                    }
                } else {
                    let offset = arguments.get(1).ok_or_else(|| Error("pattern extraction requires an offset".into()))?.clone();
                    match (direct_list, list, name) {
                        (true, _, SEQUENCE_ITEM) => {
                            let target = match &offset {
                                Expr::UnsignedInteger(k @ 0..=DIRECT_LIST_LIMIT) => direct_list_tail_chain(source, *k),
                                _ => call(LINKED_SKIP, vec![call("clone", vec![source]), offset]),
                            };
                            self.expr(&call(LINKED_HEAD, vec![target]), locals, None)?
                        }
                        (true, _, SEQUENCE_TAIL) => {
                            match &offset {
                                Expr::UnsignedInteger(0) => source,
                                Expr::UnsignedInteger(k @ 1..=DIRECT_LIST_LIMIT) => {
                                    self.expr(&direct_list_tail_chain(source, *k), locals, None)?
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

    pub(super) fn sequence_coverage<'a>(&self, choice: &'a Expr, locals: &HashMap<String, String>) -> (&'a Expr, bool) {
        if let Expr::Call { callee, arguments } = choice {
            if let [selector, subject, Expr::UnsignedInteger(covered)] = arguments.as_slice() {
                if matches!(callee.as_ref(), Expr::Variable(name) if name == SEQUENCE_COVERAGE) {
                    let length = self.sequence_shape(subject, locals).ok().filter(|ty| ty.name == "Array")
                        .and_then(|ty| ty.arguments.get(1)?.name.parse::<u32>().ok());
                    let complete = length.and_then(|length| covered.checked_shr(length)).is_some_and(|mask| mask & 1 != 0);
                    return (selector, complete);
                }
            }
        }
        (choice, false)
    }
}
