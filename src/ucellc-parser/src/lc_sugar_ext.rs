//! LC-07 (optional chaining `?.`, checked numeric `as?`),
//! LC-08 (function named & default arguments),
//! and LC-14 (`defer` LIFO scoped cleanup across all exit paths).

use super::*;
use std::collections::HashMap;

pub(super) const NAMED_ARG_MARKER: &str = "__ucell_named_arg__";
pub(super) const DEFER_MARKER: &str = "__ucell_defer__";
pub(super) const DEFAULT_HELPER_PREFIX:&str="__ucell_param_default_";
type NamedParam=(String,Option<Expr>,Option<Type>);
type NamedSignatures=HashMap<String,Vec<Vec<NamedParam>>>;

impl Parser<'_> {
    pub(super) fn next_sugar_id(&mut self) -> usize {
        self.sugar_seq += 1;
        self.sugar_seq
    }

    /// Extract a chain of optional-chaining field accesses (`base?.f1?.f2` parsed as
    /// `Field { base: Unary("try", Field { base: Unary("try", base), name: f1 }), name: f2 }`)
    /// into `(root_option_expr, fields_in_order)`.
    fn extract_try_field_chain(expr: &Expr) -> Option<(Expr, Vec<String>)> {
        let mut fields = Vec::new();
        let mut cur = expr;
        let mut saw_try = false;
        loop {
            match cur {
                Expr::Group(inner) => cur = inner,
                Expr::Field { base, name } => {
                    fields.push(name.clone());
                    cur = base;
                }
                Expr::Unary { operator, operand } if operator == "try" => {
                    saw_try = true;
                    cur = operand;
                }
                _ => break,
            }
        }
        if saw_try && !fields.is_empty() {
            fields.reverse();
            Some((cur.clone(), fields))
        } else {
            None
        }
    }

    /// Fuse `(a?.b?.c) ?? fallback` or `(v as? u8) ?? fallback` directly into
    /// a zero-allocation `case` without intermediate `Some`/`None` construction,
    /// while leaving standalone `fallible()?.field` intact for `Result` propagation.
    pub(super) fn fuse_coalesce_or_default(&mut self, lhs: Expr, fallback: Expr, binding: String) -> Expr {
        let mut unwrapped = lhs;
        while let Expr::Group(inner) = unwrapped {
            unwrapped = *inner;
        }
        if let Some((root, fields)) = Self::extract_try_field_chain(&unwrapped) {
            let id = self.next_sugar_id();
            let tmp = format!("{TUPLE_BINDING_PREFIX}opt_{id}");
            let mut val = Expr::Variable(tmp.clone());
            for f in fields {
                val = Expr::Field {
                    base: Box::new(val),
                    name: f,
                };
            }
            return Expr::Case {
                scrutinee: Box::new(root),
                arms: vec![
                    MatchArm {
                        pattern: Pattern::Variant {
                            name: "Some".into(),
                            binding: Some(tmp),
                        },
                        body: vec![Statement::Expr(val)],
                    },
                    MatchArm {
                        pattern: Pattern::Variant {
                            name: "None".into(),
                            binding: None,
                        },
                        body: vec![Statement::Expr(fallback)],
                    },
                ],
            };
        }
        if let Expr::Case { scrutinee, mut arms } = unwrapped {
            if arms.len() == 1 && matches!(arms[0].pattern, Pattern::Wildcard) && arms[0].body.len() == 2 {
                if let Statement::Expr(Expr::Case { arms: inner_arms, .. }) = &mut arms[0].body[1] {
                    let is_cast_case = inner_arms.len() == 2
                        && matches!(inner_arms[0].pattern, Pattern::Bool(true))
                        && matches!(inner_arms[1].pattern, Pattern::Wildcard)
                        && matches!(
                            inner_arms[0].body.as_slice(),
                            [Statement::Expr(Expr::Call { callee, arguments })]
                            if matches!(callee.as_ref(), Expr::Variable(n) if n == "Some") && arguments.len() == 1
                        )
                        && matches!(
                            inner_arms[1].body.as_slice(),
                            [Statement::Expr(Expr::Variable(n))] if n == "None"
                        );
                    if is_cast_case {
                        let Statement::Expr(Expr::Call { mut arguments, .. }) = inner_arms[0].body.remove(0) else {
                            unreachable!()
                        };
                        inner_arms[0].body.push(Statement::Expr(arguments.remove(0)));
                        inner_arms[1].body.clear();
                        inner_arms[1].body.push(Statement::Expr(fallback));
                        return Expr::Case { scrutinee, arms };
                    }
                }
            }
            return coalesce::expression(Expr::Case { scrutinee, arms }, fallback, binding);
        }
        coalesce::expression(unwrapped, fallback, binding)
    }

    /// LC-07 / P1-11: `lhs as? <int_type>` -> typed checked cast unary node producing `Option<target>`.
    pub(super) fn desugar_checked_cast(&mut self, lhs: Expr, target: &str) -> Result<Expr, Diagnostic> {
        if !matches!(target, "u8" | "u16" | "u32" | "u64" | "u128" | "i8" | "i16" | "i32" | "i64" | "i128") {
            return self.fail(format!(
                "unsupported checked cast target '{target}'; expected u8/u16/u32/u64/u128/i8/i16/i32/i64/i128"
            ));
        }
        Ok(Expr::Unary {
            operator: format!("as?{target}"),
            operand: Box::new(lhs),
        })
    }

    /// LC-14: Check whether current token starts a contextual `defer` statement.
    pub(super) fn starts_defer_statement(&self) -> bool {
        if !matches!(&self.current().kind, Kind::Ident(s) if s == "defer") {
            return false;
        }
        match self.tokens.get(self.pos + 1).map(|t| &t.kind) {
            None | Some(Kind::Eof) => false,
            Some(Kind::Symbol(s))
                if matches!(
                    *s,
                    "=" | "+=" | "-=" | "*=" | "/=" | "%=" | "(" | ":" | "." | "," | ";" | ")" | "]" | "}"
                ) =>
            {
                false
            }
            _ => true,
        }
    }

    /// LC-14: Parse `defer { ... }` / `defer begin ... end` / `defer <expr>;`
    /// into an internal marker statement lowered by `desugar_defers`.
    pub(super) fn parse_defer_statement(&mut self) -> Result<Statement, Diagnostic> {
        self.parse_defer_impl(true)
    }
    pub(super) fn parse_defer_arrow(&mut self)->Result<Statement,Diagnostic>{
        self.parse_defer_impl(false)
    }
    fn parse_defer_impl(&mut self,semicolon:bool)->Result<Statement,Diagnostic>{
        self.advance(); // consume defer
        let body = if self.at("{") || self.at("begin") {
            self.block()?
        } else {
            let expr = self.expression(0)?;
            if semicolon&&!self.eat(";") && !self.at("}") && !self.at("end") {
                return self.fail("expected semicolon after defer statement");
            }
            vec![Statement::Expr(expr)]
        };
        Ok(Statement::Expr(Expr::Call {
            callee: Box::new(Expr::Variable(DEFER_MARKER.into())),
            arguments: vec![Expr::Case {
                scrutinee: Box::new(Expr::Boolean(true)),
                arms: vec![MatchArm {
                    pattern: Pattern::Wildcard,
                    body,
                }],
            }],
        }))
    }

    fn return_sum_family(output: Option<&Type>) -> Option<&'static str> {
        match output.map(|t| t.name.as_str()) {
            Some("Result") => Some("Result"),
            Some("Option") => Some("Option"),
            _ => None,
        }
    }

    // Retain defer until linked aliases determine the concrete return family.
    fn contains_defer(expr:&mut Expr)->bool{
        if Self::is_defer_expr(expr){return true;}
        let mut found=false;
        ast_walk::children(expr,&mut |child|{if !found{found=Self::contains_defer(child);}});
        found
    }
    fn body_contains_defer(body:&mut [Statement])->bool{
        let mut found=false;
        ast_walk::block(body,&mut |expr|{if !found{found=Self::contains_defer(expr);}});
        found
    }
    fn defer_body(&mut self,body:&mut Vec<Statement>,ret_type:Option<&Type>){
        if !Self::body_contains_defer(body){return;}
        let mut input=std::mem::take(body);
        Self::normalize_defer_tail(&mut input,ret_type);
        *body=self.lower_defer_block(input,&mut Vec::new(),false,false,ret_type);
    }
    fn desugar_program_defers(&mut self,program:&mut Program){
        for item in &mut program.items{
            match item{
                Item::Function(f)=>self.defer_body(&mut f.body,f.output.as_ref()),
                Item::Actor(actor)=>{
                    for field in &mut actor.state{
                        if Self::contains_defer(&mut field.initial){
                            let value=std::mem::replace(&mut field.initial,Expr::Boolean(false));
                            field.initial=self.lower_defer_expr(value,&mut Vec::new(),None);
                        }
                    }
                    for h in &mut actor.handlers{self.defer_body(&mut h.body,h.output.as_ref());}
                    let result=Type{name:"Result".into(),arguments:vec![
                        Type{name:CODE_CHANGE_STATE.into(),arguments:Vec::new()},
                        Type{name:"String".into(),arguments:Vec::new()},
                    ]};
                    for u in &mut actor.upgrades{self.defer_body(&mut u.body,Some(&result));}
                }
            }
        }
        for t in &mut program.traits{for m in &mut t.methods{
            self.defer_body(&mut m.function.body,m.function.output.as_ref());
        }}
        for i in &mut program.impls{for m in &mut i.methods{
            self.defer_body(&mut m.body,m.output.as_ref());
        }}
    }

    fn normalize_defer_tail(body:&mut Vec<Statement>,ret_type:Option<&Type>){
        if ret_type.is_some()
            && body.iter().any(Self::is_defer_marker)
            && matches!(body.last(),Some(Statement::Expr(_)))
            && body.last().is_some_and(|s|!Self::is_defer_marker(s))
        {
            if let Some(Statement::Expr(value))=body.pop(){body.push(Statement::Return(Some(value)));}
        }
    }

    pub(super) fn is_defer_marker(stmt:&Statement)->bool{
        matches!(stmt,Statement::Expr(e) if Self::is_defer_expr(e))
    }
    pub(super) fn is_defer_expr(expr:&Expr)->bool{
        matches!(expr,Expr::Call{callee,..} if matches!(callee.as_ref(),Expr::Variable(name) if name==DEFER_MARKER))
    }

    // Nonexhaustive matches are rejected by HIR. All terminal arms
    // therefore imply that a checked match cannot fall through.
    fn terminates(body:&[Statement])->bool{
        body.iter().any(|s|match s{
            Statement::Return(_)|Statement::Break|Statement::Continue=>true,
            Statement::Block(b)=>Self::terminates(b),
            Statement::If{then_body,else_body,..}=>Self::terminates(then_body)&&Self::terminates(else_body),
            Statement::Match{arms,..}|Statement::Expr(Expr::Case{arms,..})=>!arms.is_empty()&&arms.iter().all(|a|Self::terminates(&a.body)),
            _=>false,
        })
    }

    fn extract_defer_body(stmt: &Statement) -> Option<Vec<Statement>> {
        if let Statement::Expr(Expr::Call { callee, arguments }) = stmt {
            if matches!(callee.as_ref(), Expr::Variable(name) if name == DEFER_MARKER) {
                if let [Expr::Case { arms, .. }] = arguments.as_slice() {
                    if let [arm] = arms.as_slice() {
                        return Some(arm.body.clone());
                    }
                }
            }
        }
        None
    }

    fn clone_cleanup(&mut self,body:&[Statement])->Option<Vec<Statement>>{
        let cost=match ast_budget::block_cost(body){
            Ok(n)=>n,
            Err(e)=>{self.diagnostics.push(e);return None;}
        };
        if self.defer_cloned_nodes.saturating_add(cost)>ast_budget::MAX_DEFER_CLONED_NODES{
            if !self.diagnostics.iter().any(|d|d.message=="defer cleanup expansion budget exceeded"){
                self.diagnostics.push(Diagnostic{span:0..0,message:"defer cleanup expansion budget exceeded".into()});
            }
            return None;
        }
        self.defer_cloned_nodes+=cost;
        Some(body.to_vec())
    }

    fn lower_defer_block(
        &mut self,
        stmts: Vec<Statement>,
        scopes: &mut Vec<(bool, Vec<Vec<Statement>>)>,
        is_loop_body: bool,
        preserve_tail_value: bool,
        ret_type: Option<&Type>,
    ) -> Vec<Statement> {
        scopes.push((is_loop_body, Vec::new()));
        let mut out = Vec::with_capacity(stmts.len());
        let len = stmts.len();
        let mut terminated = false;

        for (idx, stmt) in stmts.into_iter().enumerate() {
            let is_last = idx + 1 == len;
            if let Some(defer_body) = Self::extract_defer_body(&stmt) {
                let lowered_defer = self.lower_defer_block(defer_body, &mut Vec::new(), false, false, ret_type);
                scopes.last_mut().expect("scope pushed").1.push(lowered_defer);
                continue;
            }
            match stmt {
                Statement::Return(val_opt) => {
                    let all_defers: Vec<Vec<Statement>> = scopes
                        .iter()
                        .rev()
                        .flat_map(|(_, list)| list.iter().rev())
                        .filter_map(|body|self.clone_cleanup(body))
                        .collect();
                    if all_defers.is_empty() {
                        out.push(Statement::Return(val_opt.map(|v| self.lower_defer_expr(v, scopes, ret_type))));
                    } else if let Some(val) = val_opt {
                        let val = self.lower_defer_expr(val, scopes, ret_type);
                        let id = self.next_sugar_id();
                        let tmp = format!("{TUPLE_BINDING_PREFIX}dret_{id}");
                        out.push(Statement::Let {
                            name: tmp.clone(),
                            ty: ret_type.cloned(),
                            value: val,
                        });
                        for cleanup in all_defers {
                            out.push(Statement::Block(cleanup));
                        }
                        out.push(Statement::Return(Some(Expr::Variable(tmp))));
                    } else {
                        for cleanup in all_defers {
                            out.push(Statement::Block(cleanup));
                        }
                        out.push(Statement::Return(None));
                    }
                    terminated = true;
                }
                Statement::Break | Statement::Continue => {
                    let mut loop_defers = Vec::new();
                    for (is_loop, list) in scopes.iter().rev() {
                        for cleanup in list.iter().rev() {
                            if let Some(body)=self.clone_cleanup(cleanup){loop_defers.push(body);}
                        }
                        if *is_loop {
                            break;
                        }
                    }
                    for cleanup in loop_defers {
                        out.push(Statement::Block(cleanup));
                    }
                    out.push(stmt);
                    terminated = true;
                }
                Statement::Block(inner) => {
                    let lowered = self.lower_defer_block(inner, scopes, false, is_last && preserve_tail_value, ret_type);
                    terminated|=Self::terminates(&lowered);
                    out.push(Statement::Block(lowered));
                }
                Statement::If {
                    condition,
                    then_body,
                    else_body,
                } => {
                    let condition = self.lower_defer_expr(condition, scopes, ret_type);
                    let then_body = self.lower_defer_block(then_body, scopes, false, is_last && preserve_tail_value, ret_type);
                    let else_body = self.lower_defer_block(else_body, scopes, false, is_last && preserve_tail_value, ret_type);
                    terminated|=Self::terminates(&then_body)&&Self::terminates(&else_body);
                    out.push(Statement::If {
                        condition,
                        then_body,
                        else_body,
                    });
                }
                Statement::While { condition, body } => {
                    let condition = self.lower_defer_expr(condition, scopes, ret_type);
                    let body = self.lower_defer_block(body, scopes, true, false, ret_type);
                    out.push(Statement::While { condition, body });
                }
                Statement::For {
                    name,
                    iterable,
                    body,
                } => {
                    let iterable = self.lower_defer_expr(iterable, scopes, ret_type);
                    let body = self.lower_defer_block(body, scopes, true, false, ret_type);
                    out.push(Statement::For {
                        name,
                        iterable,
                        body,
                    });
                }
                Statement::Match { scrutinee, arms } => {
                    let scrutinee = self.lower_defer_expr(scrutinee, scopes, ret_type);
                    let arms:Vec<MatchArm> = arms
                        .into_iter()
                        .map(|arm| MatchArm {
                            pattern: arm.pattern,
                            body: self.lower_defer_block(arm.body, scopes, false, is_last && preserve_tail_value, ret_type),
                        })
                        .collect();
                    terminated|=!arms.is_empty()&&arms.iter().all(|a:&MatchArm|Self::terminates(&a.body));
                    out.push(Statement::Match { scrutinee, arms });
                }
                Statement::Let { name, ty, value } => {
                    out.push(Statement::Let {
                        name,
                        ty,
                        value: self.lower_defer_expr(value, scopes, ret_type),
                    });
                }
                Statement::Expr(expr) => {
                    let expr = self.lower_defer_expr(expr, scopes, ret_type);
                    if matches!(&expr,Expr::Case{arms,..} if !arms.is_empty()&&arms.iter().all(|a|Self::terminates(&a.body))){
                        terminated=true;
                        out.push(Statement::Expr(expr));
                        continue;
                    }
                    let (_, current_defers) = scopes.last().expect("scope");
                    if is_last && preserve_tail_value && !current_defers.is_empty() {
                        let id = self.next_sugar_id();
                        let tmp = format!("{TUPLE_BINDING_PREFIX}dval_{id}");
                        let cleanups: Vec<Vec<Statement>> =
                            current_defers.iter().rev().filter_map(|body|self.clone_cleanup(body)).collect();
                        out.push(Statement::Let {
                            name: tmp.clone(),
                            ty: None,
                            value: expr,
                        });
                        for cleanup in cleanups {
                            out.push(Statement::Block(cleanup));
                        }
                        out.push(Statement::Expr(Expr::Variable(tmp)));
                        terminated = true;
                    } else {
                        out.push(Statement::Expr(expr));
                    }
                }
            }
        }

        let (_, current_defers) = scopes.pop().expect("scope balanced");
        if !terminated && !current_defers.is_empty() {
            for cleanup in current_defers.into_iter().rev() {
                out.push(Statement::Block(cleanup));
            }
        }
        out
    }

    fn lower_defer_expr(
        &mut self,
        expr: Expr,
        scopes: &mut Vec<(bool, Vec<Vec<Statement>>)>,
        ret_type: Option<&Type>,
    ) -> Expr {
        match expr {
            Expr::Case { scrutinee, arms } => Expr::Case {
                scrutinee: Box::new(self.lower_defer_expr(*scrutinee, scopes, ret_type)),
                arms: arms
                    .into_iter()
                    .map(|arm| MatchArm {
                        pattern: arm.pattern,
                        body: self.lower_defer_block(arm.body, scopes, false, true, ret_type),
                    })
                    .collect(),
            },
            Expr::Call { callee, arguments } => Expr::Call {
                callee: Box::new(self.lower_defer_expr(*callee, scopes, ret_type)),
                arguments: arguments
                    .into_iter()
                    .map(|a| self.lower_defer_expr(a, scopes, ret_type))
                    .collect(),
            },
            Expr::Unary { operator, operand } => {
                let lowered_operand = self.lower_defer_expr(*operand, scopes, ret_type);
                // P1-10: When any `defer` is active in enclosing scopes, expand `?`
                // so early `Err`/`None` propagation executes all active defers LIFO!
                if operator == "try" {
                    let has_active_defers = scopes.iter().any(|(_, list)| !list.is_empty());
                    if has_active_defers {
                        if let Some(family) = Self::return_sum_family(ret_type) {
                            let all_defers: Vec<Vec<Statement>> = scopes
                                .iter()
                                .rev()
                                .flat_map(|(_, list)| list.iter().rev())
                        .filter_map(|body|self.clone_cleanup(body))
                                .collect();
                            let id = self.next_sugar_id();
                            let ok_var = format!("{TUPLE_BINDING_PREFIX}tok_{id}");
                            if family == "Result" {
                                let err_var = format!("{TUPLE_BINDING_PREFIX}terr_{id}");
                                let mut err_body = Vec::new();
                                for cleanup in all_defers {
                                    err_body.push(Statement::Block(cleanup));
                                }
                                err_body.push(Statement::Return(Some(Expr::Call {
                                    callee: Box::new(Expr::Variable("Err".into())),
                                    arguments: vec![Expr::Variable(err_var.clone())],
                                })));
                                return Expr::Case {
                                    scrutinee: Box::new(lowered_operand),
                                    arms: vec![
                                        MatchArm {
                                            pattern: Pattern::Variant {
                                                name: "Ok".into(),
                                                binding: Some(ok_var.clone()),
                                            },
                                            body: vec![Statement::Expr(Expr::Variable(ok_var))],
                                        },
                                        MatchArm {
                                            pattern: Pattern::Variant {
                                                name: "Err".into(),
                                                binding: Some(err_var),
                                            },
                                            body: err_body,
                                        },
                                    ],
                                };
                            } else if family == "Option" {
                                let mut none_body = Vec::new();
                                for cleanup in all_defers {
                                    none_body.push(Statement::Block(cleanup));
                                }
                                none_body.push(Statement::Return(Some(Expr::Call {
                                    callee: Box::new(Expr::Variable("None".into())),
                                    arguments: Vec::new(),
                                })));
                                return Expr::Case {
                                    scrutinee: Box::new(lowered_operand),
                                    arms: vec![
                                        MatchArm {
                                            pattern: Pattern::Variant {
                                                name: "Some".into(),
                                                binding: Some(ok_var.clone()),
                                            },
                                            body: vec![Statement::Expr(Expr::Variable(ok_var))],
                                        },
                                        MatchArm {
                                            pattern: Pattern::Variant {
                                                name: "None".into(),
                                                binding: None,
                                            },
                                            body: none_body,
                                        },
                                    ],
                                };
                            }
                        }
                    }
                }
                Expr::Unary {
                    operator,
                    operand: Box::new(lowered_operand),
                }
            }
            Expr::Binary {
                operator,
                left,
                right,
            } => Expr::Binary {
                operator,
                left: Box::new(self.lower_defer_expr(*left, scopes, ret_type)),
                right: Box::new(self.lower_defer_expr(*right, scopes, ret_type)),
            },
            Expr::Field { base, name } => Expr::Field {
                base: Box::new(self.lower_defer_expr(*base, scopes, ret_type)),
                name,
            },
            Expr::Record { name, fields } => Expr::Record {
                name,
                fields: fields
                    .into_iter()
                    .map(|(k, v)| (k, self.lower_defer_expr(v, scopes, ret_type)))
                    .collect(),
            },
            Expr::Array(vals) => Expr::Array(
                vals.into_iter()
                    .map(|v| self.lower_defer_expr(v, scopes, ret_type))
                    .collect(),
            ),
            Expr::BinaryLiteral(vals) => Expr::BinaryLiteral(
                vals.into_iter().map(|v|self.lower_defer_expr(v,scopes,ret_type)).collect(),
            ),
            Expr::Group(inner) => {
                Expr::Group(Box::new(self.lower_defer_expr(*inner, scopes, ret_type)))
            }
            Expr::Index { base, index } => Expr::Index {
                base: Box::new(self.lower_defer_expr(*base, scopes, ret_type)),
                index: Box::new(self.lower_defer_expr(*index, scopes, ret_type)),
            },
            Expr::Slice { base, start, end } => Expr::Slice {
                base: Box::new(self.lower_defer_expr(*base, scopes, ret_type)),
                start: start.map(|s| Box::new(self.lower_defer_expr(*s, scopes, ret_type))),
                end: end.map(|e| Box::new(self.lower_defer_expr(*e, scopes, ret_type))),
            },
            Expr::Typed { expression, ty } => Expr::Typed {
                expression: Box::new(self.lower_defer_expr(*expression, scopes, ret_type)),
                ty,
            },
            Expr::MapLiteral(entries) => Expr::MapLiteral(
                entries
                    .into_iter()
                    .map(|(k, v)| (self.lower_defer_expr(k, scopes, ret_type), self.lower_defer_expr(v, scopes, ret_type)))
                    .collect(),
            ),
            Expr::Comprehension { output, qualifiers } => {
                let output = match output {
                    ComprehensionOutput::List(e) => {
                        ComprehensionOutput::List(Box::new(self.lower_defer_expr(*e, scopes, ret_type)))
                    }
                    ComprehensionOutput::Map { key, value } => ComprehensionOutput::Map {
                        key: Box::new(self.lower_defer_expr(*key, scopes, ret_type)),
                        value: Box::new(self.lower_defer_expr(*value, scopes, ret_type)),
                    },
                    ComprehensionOutput::Binary(segs) => ComprehensionOutput::Binary(
                        segs.into_iter().map(|v|self.lower_defer_expr(v,scopes,ret_type)).collect(),
                    ),
                };
                let qualifiers = qualifiers
                    .into_iter()
                    .map(|q| match q {
                        Qualifier::Generate { name, iterable } => Qualifier::Generate {
                            name,
                            iterable: self.lower_defer_expr(iterable, scopes, ret_type),
                        },
                        Qualifier::MapGenerate { key, value, iterable } => Qualifier::MapGenerate {
                            key,
                            value,
                            iterable: self.lower_defer_expr(iterable, scopes, ret_type),
                        },
                        Qualifier::BinaryGenerate { name, iterable } => Qualifier::BinaryGenerate {
                            name,
                            iterable: self.lower_defer_expr(iterable, scopes, ret_type),
                        },
                        Qualifier::Filter(cond) => {
                            Qualifier::Filter(self.lower_defer_expr(cond, scopes, ret_type))
                        }
                    })
                    .collect();
                Expr::Comprehension { output, qualifiers }
            }
            other => other,
        }
    }

    /// Materialize defaults in the declaring module. A nonliteral default cannot
    /// capture a caller's locals; it executes in a zero-argument typed helper.
    /// Generic defaults retain the current specialization path.
    pub(super) fn materialize_function_defaults(&mut self,items:&mut Vec<Item>)->Result<(),Vec<Diagnostic>>{
        if self.fn_defaults.is_empty(){return Ok(());}
        let mut helpers=Vec::new();
        let mut names:HashSet<String>=items.iter().filter_map(|i|match i{
            Item::Function(f)=>Some(f.name.clone()),_=>None,
        }).collect();
        for item in items.iter(){
            let Item::Function(f)=item else{continue;};
            if !f.type_params.is_empty(){continue;}
            let Some(defaults)=self.fn_defaults.get_mut(&(f.name.clone(),f.params.len()))else{continue;};
            for (index,slot) in defaults.iter_mut().enumerate(){
                let Some(value)=slot.as_ref()else{continue;};
                let name=format!("{DEFAULT_HELPER_PREFIX}{}_{}_{}",f.name,f.params.len(),index);
                if !names.insert(name.clone()){
                    return Err(vec![Diagnostic{span:0..0,message:"compiler default helper name collision".into()}]);
                }
                let inline=matches!(value,Expr::Integer(_)|Expr::UnsignedInteger(_)|Expr::WideInteger(_)|Expr::Float(_)|Expr::Boolean(_)|Expr::Char(_)|Expr::Atom(_)|Expr::String(_));
                helpers.push(Item::Function(Function{
                    name:name.clone(),type_params:Vec::new(),type_bounds:Vec::new(),where_clause:Vec::new(),
                    is_async:false,public:false,message_id:None,params:Vec::new(),output:Some(f.params[index].ty.clone()),
                    body:vec![Statement::Return(Some(value.clone()))],
                }));
                if !inline{
                    *slot=Some(Expr::Call{callee:Box::new(Expr::Variable(name)),arguments:Vec::new()});
                }
            }
        }
        items.extend(helpers);
        self.materialize_default_adapters(items);
        Ok(())
    }

    fn materialize_default_adapters(&self,items:&mut Vec<Item>){
        fn contains_type(ty:&Type,name:&str)->bool{
            ty.name==name||ty.name.starts_with(&format!("{name}::"))
                ||ty.arguments.iter().any(|t|contains_type(t,name))
        }
        let exact:HashSet<(&str,usize)>=items.iter().filter_map(|item|match item{
            Item::Function(f)=>Some((f.name.as_str(),f.params.len())),_=>None,
        }).collect();
        let mut candidates:HashMap<(String,usize),Vec<&Function>>=HashMap::new();
        for item in items.iter(){
            let Item::Function(f)=item else{continue;};
            if f.name=="main"{continue;}
            let Some(defaults)=self.fn_defaults.get(&(f.name.clone(),f.params.len()))else{continue;};
            let Some(first)=defaults.iter().position(Option::is_some)else{continue;};
            for arity in first..f.params.len(){
                if exact.contains(&(f.name.as_str(),arity)){continue;}
                if !f.type_params.iter().all(|name|f.params[..arity].iter().any(|p|contains_type(&p.ty,name))
                    ||f.output.as_ref().is_some_and(|ty|contains_type(ty,name))){continue;}
                candidates.entry((f.name.clone(),arity)).or_default().push(f);
            }
        }
        let mut keys:Vec<_>=candidates.keys().cloned().collect();
        keys.sort();
        let mut adapters=Vec::new();
        for (name,arity) in keys{
            let owners=&candidates[&(name.clone(),arity)];
            if owners.len()!=1{continue;}
            let f=owners[0];
            let defaults=&self.fn_defaults[&(name.clone(),f.params.len())];
            let params=f.params[..arity].to_vec();
            let mut args:Vec<_>=params.iter().map(|p|Expr::Variable(p.name.clone())).collect();
            let mut body=Vec::new();
            for (index,slot) in defaults.iter().enumerate().skip(arity){
                let value=slot.as_ref().expect("trailing default").clone();
                let p=&f.params[index];
                body.push(Statement::Let{name:p.name.clone(),ty:Some(p.ty.clone()),value});
                args.push(Expr::Variable(p.name.clone()));
            }
            let call=Expr::Call{callee:Box::new(Expr::Variable(name.clone())),arguments:args};
            if f.output.is_some(){body.push(Statement::Return(Some(call)));}
            else{body.push(Statement::Expr(call));}
            adapters.push(Item::Function(Function{
                name:default_arity_name(&name,arity),
                type_params:f.type_params.clone(),type_bounds:f.type_bounds.clone(),where_clause:f.where_clause.clone(),
                is_async:f.is_async,public:f.public,message_id:None,params,output:f.output.clone(),body,
            }));
        }
        items.extend(adapters);
    }

    /// LC-08: Resolve named arguments and default parameter values across all
    /// calls in `items`. Runs before `resolve_arity_overloads`.
    pub(super) fn resolve_named_and_default_calls(
        &mut self,
        items: &mut [Item],
        traits:&mut [TraitDecl],
        impls:&mut [ImplDecl],
    ) -> Result<(), Vec<Diagnostic>> {
        let mut sigs=NamedSignatures::new();
        for item in items.iter(){
            if let Item::Function(f)=item{
                let defaults=self.fn_defaults.get(&(f.name.clone(),f.params.len()));
                let params=f.params.iter().enumerate().map(|(i,p)|{
                    let def=defaults.and_then(|d|d.get(i).cloned().flatten());
                    (p.name.clone(),def,f.type_params.is_empty().then(||p.ty.clone()))
                }).collect();
                sigs.entry(f.name.clone()).or_default().push(params);
            }
        }

        let mut errors = Vec::new();
        for item in items.iter_mut() {
            match item {
                Item::Function(f) => {
                    self.rewrite_named_block(&mut f.body, &sigs, &mut errors);
                }
                Item::Actor(actor)=>{
                    for field in &mut actor.state{self.rewrite_named_expr(&mut field.initial,&sigs,&mut errors);}
                    for h in &mut actor.handlers{self.rewrite_named_block(&mut h.body,&sigs,&mut errors);}
                    for u in &mut actor.upgrades{self.rewrite_named_block(&mut u.body,&sigs,&mut errors);}
                }
            }
        }
        for t in traits{for m in &mut t.methods{self.rewrite_named_block(&mut m.function.body,&sigs,&mut errors);}}
        for i in impls{for m in &mut i.methods{self.rewrite_named_block(&mut m.body,&sigs,&mut errors);}}
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors)
        }
    }

    fn unpack_named_arg(expr:&Expr)->Option<(&str,&Expr,Range<usize>,bool)>{
        if let Expr::Call{callee,arguments}=expr{
            if matches!(callee.as_ref(),Expr::Variable(n) if n==NAMED_ARG_MARKER){
                if let [Expr::String(name),val,Expr::UnsignedInteger(start),Expr::UnsignedInteger(end),Expr::Boolean(explicit)]=arguments.as_slice(){
                    return Some((name.as_str(),val,*start as usize..*end as usize,*explicit));
                }
            }
        }
        None
    }

    fn named_call_fits(params:&[NamedParam],arguments:&[Expr])->bool{
        let mut used=vec![false;params.len()];
        let mut position=0usize;
        let mut named=false;
        for arg in arguments{
            let index=if let Some((key,_,_,_))=Self::unpack_named_arg(arg){
                named=true;
                let Some(index)=params.iter().position(|(name,_,_)|name==key)else{return false;};
                index
            }else{
                if named{return false;}
                let index=position;position+=1;index
            };
            if index>=used.len()||used[index]{return false;}
            used[index]=true;
        }
        used.iter().zip(params).all(|(provided,(_,default,_))|*provided||default.is_some())
    }

    fn rewrite_named_block(
        &mut self,
        stmts: &mut [Statement],
        sigs: &NamedSignatures,
        errors: &mut Vec<Diagnostic>,
    ) {
        ast_walk::block(stmts, &mut |expr| self.rewrite_named_expr(expr, sigs, errors));
    }

    fn rewrite_named_expr(
        &mut self,
        expr: &mut Expr,
        sigs: &NamedSignatures,
        errors: &mut Vec<Diagnostic>,
    ) {
        match expr {
            Expr::Call { callee, arguments } => {
                self.rewrite_named_expr(callee, sigs, errors);
                for arg in arguments.iter_mut() {
                    if let Expr::Call {
                        callee: inner_c,
                        arguments: inner_a,
                    } = arg
                    {
                        if matches!(inner_c.as_ref(), Expr::Variable(n) if n == NAMED_ARG_MARKER) {
                            if let Some(val) = inner_a.get_mut(1) {
                                self.rewrite_named_expr(val, sigs, errors);
                            }
                            continue;
                        }
                    }
                    self.rewrite_named_expr(arg, sigs, errors);
                }

                let named_span=arguments.iter().find_map(|a|Self::unpack_named_arg(a).map(|(_,_,span,_)|span));
                let has_named=named_span.is_some();
                let call_span=named_span.unwrap_or(0..0);
                let Some(fname)=(match callee.as_ref(){Expr::Variable(n)=>Some(n.clone()),_=>None})else{
                    if has_named{errors.push(Diagnostic{span:call_span,message:"named arguments require a direct function call".into()});}
                    return;
                };
                let Some(overloads)=sigs.get(&fname)else{
                    // Preserve the existing module:CONST interpretation only for legacy colon syntax.
                    for arg in arguments.iter_mut(){
                        if let Some((k,value,span,explicit))=Self::unpack_named_arg(arg){
                            if !explicit{
                                if let Expr::Variable(m)=value{*arg=Expr::Variable(format!("{k}:{m}"));continue;}
                            }
                            errors.push(Diagnostic{span,message:format!("named arguments require a known local function: {fname}")});
                            return;
                        }
                    }
                    return;
                };
                if !has_named&&overloads.iter().any(|p|p.len()==arguments.len()){return;}
                if !has_named&&overloads.iter().any(|p|p.iter().any(|(_,_,ty)|ty.is_none())){
                    let adapter=default_arity_name(&fname,arguments.len());
                    if sigs.contains_key(&adapter){**callee=Expr::Variable(adapter);return;}
                }
                // Existing colon spelling can be a qualified constant; explicit => never falls back.
                if has_named
                    && overloads.iter().any(|p|p.len()==arguments.len())
                    && arguments.iter().all(|a|match Self::unpack_named_arg(a){
                        Some((k,Expr::Variable(_),_,false))=>!overloads.iter().any(|p|p.iter().any(|(pn,_,_)|pn==k)),
                        Some(_)=>false,None=>true,
                    })
                {
                    for arg in arguments.iter_mut(){
                        if let Some((k,Expr::Variable(m),_,false))=Self::unpack_named_arg(arg){
                            *arg=Expr::Variable(format!("{k}:{m}"));
                        }
                    }
                    return;
                }
                let params=if overloads.len()==1{
                    &overloads[0]
                }else{
                    let fits=overloads.iter().filter(|p|Self::named_call_fits(p,arguments)).collect::<Vec<_>>();
                    if let Some(exact)=fits.iter().find(|p|p.len()==arguments.len()){
                        *exact
                    }else if fits.len()==1{
                        fits[0]
                    }else{
                        errors.push(Diagnostic{span:call_span.clone(),message:format!("no unique overload of '{fname}' matches the supplied arguments")});
                        return;
                    }
                };
                let has_defaults=params.iter().any(|(_,d,_)|d.is_some());
                if !has_named&&!has_defaults{return;}

                let n = params.len();
                let mut slots: Vec<Option<Expr>> = vec![None; n];
                let mut seen_named = false;
                let mut pos_idx = 0usize;
                let mut eval_bindings: Vec<Statement> = Vec::new();
                let mut reordered = false;

                let taken_args = std::mem::take(arguments);
                for arg in taken_args {
                    if let Some((k, v, span, _)) = Self::unpack_named_arg(&arg) {
                        seen_named = true;
                        let Some(target_idx) = params.iter().position(|(pn, _, _)| pn == k) else {
                            errors.push(Diagnostic {
                                span: span.clone(),
                                message: format!("unknown named argument '{k}' in call to '{fname}'"),
                            });
                            return;
                        };
                        if slots[target_idx].is_some() {
                            errors.push(Diagnostic {
                                span,
                                message: format!(
                                    "duplicate argument for parameter '{k}' in call to '{fname}'"
                                ),
                            });
                            return;
                        }
                        if target_idx != eval_bindings.len() {
                            reordered = true;
                        }
                        let id = self.next_sugar_id();
                        let tmp = format!("{TUPLE_BINDING_PREFIX}arg_{id}");
                        eval_bindings.push(Statement::Let {
                            name: tmp.clone(),
                            ty: params[target_idx].2.clone(),
                            value: v.clone(),
                        });
                        slots[target_idx] = Some(Expr::Variable(tmp));
                    } else {
                        if seen_named {
                            errors.push(Diagnostic {
                                span:call_span.clone(),
                                message:format!(
                                    "positional argument cannot follow named argument in call to '{fname}'"
                                ),
                            });
                            return;
                        }
                        if pos_idx >= n {
                            errors.push(Diagnostic {
                                span:call_span.clone(),
                                message:format!("too many arguments in call to '{fname}'"),
                            });
                            return;
                        }
                        let id = self.next_sugar_id();
                        let tmp = format!("{TUPLE_BINDING_PREFIX}arg_{id}");
                        eval_bindings.push(Statement::Let {
                            name: tmp.clone(),
                            ty: params[pos_idx].2.clone(),
                            value: arg,
                        });
                        slots[pos_idx] = Some(Expr::Variable(tmp));
                        pos_idx += 1;
                    }
                }

                let mut final_args = Vec::with_capacity(n);
                for (i, slot) in slots.into_iter().enumerate() {
                    if let Some(v) = slot {
                        final_args.push(v);
                    } else if let Some(def) = &params[i].1 {
                        final_args.push(def.clone());
                    } else {
                        errors.push(Diagnostic {
                            span:call_span.clone(),
                                message:format!(
                                    "missing required argument '{}' in call to '{fname}'",
                                params[i].0
                            ),
                        });
                        return;
                    }
                }

                if !reordered {
                    // Explicit arguments occupy a contiguous prefix; keep ordinary call typing.
                    for (slot,binding) in final_args.iter_mut().zip(eval_bindings){
                        if let Statement::Let{value,..}=binding{*slot=value;}
                    }
                    *arguments=final_args;
                } else {
                    // Preserve exact left-to-right call-site evaluation order via let bindings.
                    let call_expr = Expr::Call {
                        callee: Box::new(Expr::Variable(fname)),
                        arguments: final_args,
                    };
                    eval_bindings.push(Statement::Expr(call_expr));
                    *expr = Expr::Case {
                        scrutinee: Box::new(Expr::Boolean(true)),
                        arms: vec![MatchArm {
                            pattern: Pattern::Wildcard,
                            body: eval_bindings,
                        }],
                    };
                }
            }
            _ => ast_walk::children(expr, &mut |child| self.rewrite_named_expr(child, sigs, errors)),
        }
    }
}

/// Finalize registrations after imported aliases are resolved. Idempotent.
pub(super) fn finalize_defers(program:&mut Program)->Result<(),String>{
    let mut lower=Parser::new(vec![Token{kind:Kind::Eof,span:0..0}]);
    lower.desugar_program_defers(program);
    if let Some(error)=lower.diagnostics.into_iter().next(){return Err(error.message);}
    Ok(())
}
