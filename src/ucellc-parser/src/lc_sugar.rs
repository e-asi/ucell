//! Parser-level desugaring for LC-08 (struct field defaults & `..base` update
//! syntax) and LC-06 (`maybe ... ?= ... [else ...] end` expressions).

use super::*;
use std::collections::HashMap;

pub(super) const RECORD_BASE_FIELD: &str = "__ucell_record_base__";

fn pattern_family(pat: &list_patterns::CasePattern) -> Option<&'static str> {
    let name = match pat {
        list_patterns::CasePattern::Ordinary(Pattern::Variant { name, .. }) => name.as_str(),
        list_patterns::CasePattern::Aggregate(list_patterns::ListElement::Variant(v)) => {
            v.name.as_str()
        }
        _ => return None,
    };
    match name {
        "Some" | "None" => Some("Option"),
        "Ok" | "Err" => Some("Result"),
        _ => None,
    }
}

fn arm_matches_family(arm: &list_patterns::CaseArm, family: Option<&'static str>) -> bool {
    let Some(expected) = family else {
        return true;
    };
    match pattern_family(&arm.pattern) {
        Some(actual) => actual == expected,
        None => true, // Wildcards, bindings, or non-Option/Result patterns apply
    }
}

enum MaybeStep {
    Bind {
        pattern: list_patterns::CasePattern,
        rhs: Expr,
    },
    Stmt(Statement),
}

impl Parser<'_> {
    /// Contextual lookahead for `maybe ... end`: returns true only when `maybe`
    /// is followed by something that starts a `maybe` body (and NOT a variable
    /// use like `maybe: T = ...`, `maybe = ...`, `f(maybe)`, `maybe.x`).
    pub(super) fn starts_maybe_expression(&self) -> bool {
        if !matches!(&self.current().kind, Kind::Ident(s) if s == "maybe") {
            return false;
        }
        let Some(next) = self.tokens.get(self.pos + 1) else {
            return false;
        };
        match &next.kind {
            Kind::Eof => false,
            Kind::Symbol(sym) => matches!(*sym, "[" | "{" | "<<" | "#"),
            Kind::Keyword(kw) => !matches!(*kw, "end" | "else" | "of" | "after" | "when"),
            Kind::Ident(id) => !matches!(
                id.as_str(),
                "andalso" | "orelse" | "in" | "end" | "else" | "of" | "after" | "when"
            ),
            Kind::Integer(_)
            | Kind::UnsignedInteger(_)
            | Kind::WideInteger(_)
            | Kind::Float(_)
            | Kind::String(_)
            | Kind::Atom(_)
            | Kind::Char(_) => true,
        }
    }

    /// Scan ahead at nesting depth 0 to check whether the next item inside
    /// `maybe` is a conditional match `<Pattern> ?= <Expr>`.
    fn looks_like_maybe_bind(&self) -> bool {
        let mut depth = 0usize;
        let mut i = self.pos;
        while let Some(tok) = self.tokens.get(i) {
            match &tok.kind {
                Kind::Eof => return false,
                Kind::Symbol("(" | "[" | "{" | "<<") => depth += 1,
                Kind::Symbol(")" | "]" | "}" | ">>") => {
                    if depth == 0 {
                        return false;
                    }
                    depth -= 1;
                }
                Kind::Symbol("?=") if depth == 0 => return true,
                Kind::Symbol("," | ";" | "=" | "->") if depth == 0 => return false,
                Kind::Keyword("else" | "end") if depth == 0 => return false,
                Kind::Ident(s) if depth == 0 && matches!(s.as_str(), "else" | "end") => {
                    return false;
                }
                _ => {}
            }
            i += 1;
        }
        false
    }

    fn looks_like_maybe_let(&self) -> bool {
        if !matches!(self.current().kind, Kind::Ident(_)) {
            return false;
        }
        match self.tokens.get(self.pos + 1).map(|t| &t.kind) {
            Some(Kind::Symbol("=")) => true,
            Some(Kind::Symbol(":")) => {
                // Distinguish `x: Type = expr` from `mod:func(...)`
                let mut depth = 0usize;
                let mut i = self.pos + 2;
                while let Some(tok) = self.tokens.get(i) {
                    match &tok.kind {
                        Kind::Eof => return false,
                        Kind::Symbol("<" | "(" | "[" | "{") => depth += 1,
                        Kind::Symbol(">" | ")" | "]" | "}") => {
                            if depth == 0 { return false; }
                            depth -= 1;
                        }
                        Kind::Symbol("=") if depth == 0 => return true,
                        Kind::Symbol("," | ";" | "->") if depth == 0 => return false,
                        _ => {}
                    }
                    i += 1;
                }
                false
            }
            _ => false,
        }
    }

    /// Parse `maybe step1, step2, ..., tail [else arm1; arm2] end` and desugar
    /// directly into nested `case` CFG expressions (LC-06).
    pub(super) fn maybe_expression(&mut self) -> Result<Expr, Diagnostic> {
        self.expect("maybe")?;
        let mut steps: Vec<MaybeStep> = Vec::new();
        while !self.at("else") && !self.at("end") && !self.eof() {
            if self.looks_like_maybe_bind() {
                let pattern = self.case_pattern()?;
                self.expect("?=")?;
                let rhs = self.expression(0)?;
                steps.push(MaybeStep::Bind { pattern, rhs });
            } else if self.looks_like_maybe_let() {
                let name = self.name()?;
                let ty = if self.eat(":") { Some(self.ty()?) } else { None };
                self.expect("=")?;
                let value = self.expression(0)?;
                steps.push(MaybeStep::Stmt(Statement::Let { name, ty, value }));
            } else {
                let expr = self.expression(0)?;
                steps.push(MaybeStep::Stmt(Statement::Expr(expr)));
            }
            if !self.eat(",") && !self.eat(";") {
                break;
            }
        }
        if steps.is_empty() {
            return self.fail("maybe expression requires at least one body expression");
        }

        let mut else_arms: Vec<list_patterns::CaseArm> = Vec::new();
        if self.eat("else") {
            while !self.at("end") && !self.eof() {
                let first = self.case_pattern_with_alias()?;
                let mut alternatives = vec![first];
                while self.eat("|") {
                    alternatives.push(self.case_pattern_with_alias()?);
                }
                let mut iter = alternatives.into_iter();
                let (first_pat, _) = iter.next().expect("at least one else pattern");
                let (first_arm, control) = self.pattern_branch(first_pat, true)?;
                let guard_template = first_arm.guard.clone();
                let body_template = first_arm.body.clone();
                else_arms.push(first_arm);
                for (extra_pat, _) in iter {
                    else_arms.push(list_patterns::CaseArm {
                        pattern: extra_pat,
                        guard: guard_template.clone(),
                        body: body_template.clone(),
                    });
                }
                if self.at("end") {
                    break;
                }
                if !control {
                    self.expect(";")?;
                }
            }
        }
        self.expect("end")?;

        // Build body from right to left so each `?=` short-circuits into
        // `else_arms` (or returns the unmatched value when no `else` is given).
        let mut body: Vec<Statement> = Vec::new();
        for step in steps.into_iter().rev() {
            match step {
                MaybeStep::Stmt(stmt) => {
                    body.insert(0, stmt);
                }
                MaybeStep::Bind { pattern, rhs } => {
                    let id = self.binding_id();
                    let mut arms = Vec::with_capacity(1 + else_arms.len().max(1));
                    arms.push(list_patterns::CaseArm {
                        pattern,
                        guard: None,
                        body,
                    });
                    if else_arms.is_empty() {
                        let rhs_var = format!("__ucell_maybe_rhs_{id}");
                        arms.push(list_patterns::CaseArm {
                            pattern: list_patterns::CasePattern::Ordinary(Pattern::Wildcard),
                            guard: None,
                            body: vec![Statement::Expr(Expr::Variable(rhs_var.clone()))],
                        });
                        let lowered =
                            self.lower_list_case(Expr::Variable(rhs_var.clone()), arms, &id)?;
                        body = vec![
                            Statement::Let {
                                name: rhs_var,
                                ty: None,
                                value: rhs,
                            },
                            Statement::Expr(lowered),
                        ];
                    } else {
                        let family = pattern_family(&arms[0].pattern);
                        let filtered: Vec<_> = else_arms
                            .iter()
                            .filter(|arm| arm_matches_family(arm, family))
                            .cloned()
                            .collect();
                        if filtered.is_empty() {
                            arms.extend(else_arms.iter().cloned());
                        } else {
                            arms.extend(filtered);
                        }
                        let lowered = self.lower_list_case(rhs, arms, &id)?;
                        body = vec![Statement::Expr(lowered)];
                    }
                }
            }
        }

        if body.len() == 1 {
            if let Statement::Expr(expr) = body.remove(0) {
                return Ok(expr);
            }
        }
        Ok(Expr::Case {
            scrutinee: Box::new(Expr::Boolean(true)),
            arms: vec![MatchArm {
                pattern: Pattern::Wildcard,
                body,
            }],
        })
    }

    /// Post-parse desugaring for LC-08 struct field defaults and `..base`
    /// update syntax across all functions and actor handlers.
    pub(super) fn desugar_struct_records(&mut self, items: &mut [Item]) {
        if self.struct_defaults.is_empty() {
            return;
        }
        let defaults = self.struct_defaults.clone();
        for item in items {
            match item {
                Item::Function(f) => self.desugar_stmts_records(&mut f.body, &defaults),
                Item::Actor(actor) => {
                    for field in &mut actor.state {
                        self.desugar_expr_records(&mut field.initial, &defaults);
                    }
                    for handler in &mut actor.handlers {
                        self.desugar_stmts_records(&mut handler.body, &defaults);
                    }
                }
            }
        }
    }

    fn desugar_stmts_records(
        &mut self,
        stmts: &mut [Statement],
        defaults: &HashMap<String, Vec<(String, Option<Expr>)>>,
    ) {
        for stmt in stmts {
            match stmt {
                Statement::Let { value, .. } | Statement::Expr(value) => {
                    self.desugar_expr_records(value, defaults);
                }
                Statement::Return(Some(value)) => self.desugar_expr_records(value, defaults),
                Statement::Return(None) | Statement::Break | Statement::Continue => {}
                Statement::Block(inner) => self.desugar_stmts_records(inner, defaults),
                Statement::If {
                    condition,
                    then_body,
                    else_body,
                } => {
                    self.desugar_expr_records(condition, defaults);
                    self.desugar_stmts_records(then_body, defaults);
                    self.desugar_stmts_records(else_body, defaults);
                }
                Statement::While { condition, body } => {
                    self.desugar_expr_records(condition, defaults);
                    self.desugar_stmts_records(body, defaults);
                }
                Statement::For { iterable, body, .. } => {
                    self.desugar_expr_records(iterable, defaults);
                    self.desugar_stmts_records(body, defaults);
                }
                Statement::Match { scrutinee, arms } => {
                    self.desugar_expr_records(scrutinee, defaults);
                    for arm in arms {
                        self.desugar_stmts_records(&mut arm.body, defaults);
                    }
                }
            }
        }
    }

    fn desugar_expr_records(
        &mut self,
        expr: &mut Expr,
        defaults: &HashMap<String, Vec<(String, Option<Expr>)>>,
    ) {
        match expr {
            Expr::Integer(_)
            | Expr::UnsignedInteger(_)
            | Expr::WideInteger(_)
            | Expr::Float(_)
            | Expr::Boolean(_)
            | Expr::String(_)
            | Expr::Atom(_)
            | Expr::Char(_)
            | Expr::Variable(_) => {}
            Expr::Case { scrutinee, arms } => {
                self.desugar_expr_records(scrutinee, defaults);
                for arm in arms {
                    self.desugar_stmts_records(&mut arm.body, defaults);
                }
            }
            Expr::Typed { expression, .. }
            | Expr::Unary {
                operand: expression,
                ..
            }
            | Expr::Field {
                base: expression, ..
            }
            | Expr::Group(expression) => self.desugar_expr_records(expression, defaults),
            Expr::Binary { left, right, .. } => {
                self.desugar_expr_records(left, defaults);
                self.desugar_expr_records(right, defaults);
            }
            Expr::Call { callee, arguments } => {
                self.desugar_expr_records(callee, defaults);
                for arg in arguments {
                    self.desugar_expr_records(arg, defaults);
                }
            }
            Expr::Array(items) | Expr::BinaryLiteral(items) => {
                for item in items {
                    self.desugar_expr_records(item, defaults);
                }
            }
            Expr::MapLiteral(entries) => {
                for (k, v) in entries {
                    self.desugar_expr_records(k, defaults);
                    self.desugar_expr_records(v, defaults);
                }
            }
            Expr::Comprehension { output, qualifiers } => {
                match output {
                    ComprehensionOutput::List(v) => self.desugar_expr_records(v, defaults),
                    ComprehensionOutput::Map { key, value } => {
                        self.desugar_expr_records(key, defaults);
                        self.desugar_expr_records(value, defaults);
                    }
                    ComprehensionOutput::Binary(vs) => {
                        for v in vs {
                            self.desugar_expr_records(v, defaults);
                        }
                    }
                }
                for q in qualifiers {
                    match q {
                        Qualifier::Generate { iterable, .. }
                        | Qualifier::MapGenerate { iterable, .. }
                        | Qualifier::BinaryGenerate { iterable, .. } => {
                            self.desugar_expr_records(iterable, defaults);
                        }
                        Qualifier::Filter(cond) => self.desugar_expr_records(cond, defaults),
                    }
                }
            }
            Expr::Index { base, index } => {
                self.desugar_expr_records(base, defaults);
                self.desugar_expr_records(index, defaults);
            }
            Expr::Slice { base, start, end } => {
                self.desugar_expr_records(base, defaults);
                if let Some(s) = start {
                    self.desugar_expr_records(s, defaults);
                }
                if let Some(e) = end {
                    self.desugar_expr_records(e, defaults);
                }
            }
            Expr::Record { name, fields } => {
                for (_, value) in fields.iter_mut() {
                    self.desugar_expr_records(value, defaults);
                }
                let base_pos = fields.iter().position(|(k, _)| k == RECORD_BASE_FIELD);
                let base = base_pos.map(|idx| fields.remove(idx).1);
                let Some(schema) = defaults.get(name.as_str()) else {
                    if base.is_some() {
                        self.diagnostics.push(Diagnostic {
                            span: 0..0,
                            message: format!(
                                "struct update `..base` requires known struct declaration `{name}`"
                            ),
                        });
                    }
                    return;
                };
                if let Some(base_expr) = base {
                    let id = self.binding_id();
                    let explicit_names: HashSet<String> =
                        fields.iter().map(|(k, _)| k.clone()).collect();
                    let mut stmts = Vec::with_capacity(fields.len() + 2);
                    let mut explicit_temps = HashMap::new();
                    for (idx, (field_name, field_expr)) in std::mem::take(fields).into_iter().enumerate() {
                        let tmp = format!("__ucell_upd_f_{id}_{idx}");
                        stmts.push(Statement::Let {
                            name: tmp.clone(),
                            ty: self.struct_field_types.get(name.as_str()).and_then(|fields|fields.get(&field_name)).cloned(),
                            value: field_expr,
                        });
                        explicit_temps.insert(field_name, Expr::Variable(tmp));
                    }
                    // Prefix with TUPLE_BINDING_PREFIX so ucellc-ownership allows
                    // projecting each omitted owned field once without false partial-move errors.
                    let base_var = format!("{TUPLE_BINDING_PREFIX}upd_{id}");
                    stmts.push(Statement::Let {
                        name: base_var.clone(),
                        ty: None,
                        value: base_expr,
                    });
                    let mut full_fields = Vec::with_capacity(schema.len());
                    for (field_name, _) in schema {
                        if let Some(val) = explicit_temps.remove(field_name) {
                            full_fields.push((field_name.clone(), val));
                        } else if !explicit_names.contains(field_name) {
                            full_fields.push((
                                field_name.clone(),
                                Expr::Field {
                                    base: Box::new(Expr::Variable(base_var.clone())),
                                    name: field_name.clone(),
                                },
                            ));
                        }
                    }
                    // Preserve any extra/unknown fields so HIR still reports them.
                    for (field_name, val) in explicit_temps {
                        full_fields.push((field_name, val));
                    }
                    stmts.push(Statement::Expr(Expr::Record {
                        name: name.clone(),
                        fields: full_fields,
                    }));
                    *expr = Expr::Case {
                        scrutinee: Box::new(Expr::Boolean(true)),
                        arms: vec![MatchArm {
                            pattern: Pattern::Wildcard,
                            body: stmts,
                        }],
                    };
                } else {
                    let provided: HashSet<String> =
                        fields.iter().map(|(k, _)| k.clone()).collect();
                    for (field_name, default_opt) in schema {
                        if !provided.contains(field_name) {
                            if let Some(default_expr) = default_opt {
                                let key=(name.clone(),field_name.clone());
                                if self.default_expansion_stack.contains(&key)
                                    || self.default_expansion_stack.len()>=96
                                    || self.default_expansion_count>=100_000
                                {
                                    self.diagnostics.push(Diagnostic{
                                        span:0..0,
                                        message:format!("cyclic or excessive struct default expansion: {}.{}",name,field_name),
                                    });
                                    return;
                                }
                                self.default_expansion_count+=1;
                                self.default_expansion_stack.push(key);
                                let mut cloned=default_expr.clone();
                                self.desugar_expr_records(&mut cloned,defaults);
                                self.default_expansion_stack.pop();
                                fields.push((field_name.clone(),cloned));
                                if !self.diagnostics.is_empty(){return;}
                            }
                        }
                    }
                }
            }
        }
    }

    /// Resolve `name/arity` overloaded top-level functions (LC-05):
    /// Functions with a single arity keep their original name untouched.
    /// Functions with multiple distinct arities are mangled to
    /// `{name}__ucell_arity_{arity}` and call sites are rewritten by argument count.
    pub(super) fn resolve_arity_overloads(&mut self, items: &mut [Item]) {
        let mut arities: HashMap<String, Vec<usize>> = HashMap::new();
        for item in items.iter() {
            if let Item::Function(f) = item {
                arities.entry(f.name.clone()).or_default().push(f.params.len());
            }
        }
        arities.retain(|name, list| name != "main" && list.len() > 1);
        if arities.is_empty() {
            return;
        }
        for item in items.iter_mut() {
            if let Item::Function(f) = item {
                if arities.contains_key(&f.name) {
                    let mangled = format!("{}__ucell_arity_{}", f.name, f.params.len());
                    if let Some(spans) = self.function_spans.remove(&f.name) {
                        self.function_spans.insert(mangled.clone(), spans);
                    }
                    f.name = mangled;
                }
            }
        }
        for item in items.iter_mut() {
            match item {
                Item::Function(f) => self.rewrite_overloaded_stmts(&mut f.body, &arities),
                Item::Actor(actor) => {
                    for field in &mut actor.state {
                        self.rewrite_overloaded_expr(&mut field.initial, &arities);
                    }
                    for handler in &mut actor.handlers {
                        self.rewrite_overloaded_stmts(&mut handler.body, &arities);
                    }
                }
            }
        }
    }

    fn rewrite_overloaded_stmts(
        &mut self,
        stmts: &mut [Statement],
        arities: &HashMap<String, Vec<usize>>,
    ) {
        for stmt in stmts {
            match stmt {
                Statement::Let { value, .. } | Statement::Expr(value) => {
                    self.rewrite_overloaded_expr(value, arities);
                }
                Statement::Return(Some(value)) => self.rewrite_overloaded_expr(value, arities),
                Statement::Return(None) | Statement::Break | Statement::Continue => {}
                Statement::Block(inner) => self.rewrite_overloaded_stmts(inner, arities),
                Statement::If {
                    condition,
                    then_body,
                    else_body,
                } => {
                    self.rewrite_overloaded_expr(condition, arities);
                    self.rewrite_overloaded_stmts(then_body, arities);
                    self.rewrite_overloaded_stmts(else_body, arities);
                }
                Statement::While { condition, body } => {
                    self.rewrite_overloaded_expr(condition, arities);
                    self.rewrite_overloaded_stmts(body, arities);
                }
                Statement::For { iterable, body, .. } => {
                    self.rewrite_overloaded_expr(iterable, arities);
                    self.rewrite_overloaded_stmts(body, arities);
                }
                Statement::Match { scrutinee, arms } => {
                    self.rewrite_overloaded_expr(scrutinee, arities);
                    for arm in arms {
                        self.rewrite_overloaded_stmts(&mut arm.body, arities);
                    }
                }
            }
        }
    }

    fn rewrite_overloaded_expr(
        &mut self,
        expr: &mut Expr,
        arities: &HashMap<String, Vec<usize>>,
    ) {
        match expr {
            Expr::Integer(_)
            | Expr::UnsignedInteger(_)
            | Expr::WideInteger(_)
            | Expr::Float(_)
            | Expr::Boolean(_)
            | Expr::String(_)
            | Expr::Atom(_)
            | Expr::Char(_)
            | Expr::Variable(_) => {}
            Expr::Case { scrutinee, arms } => {
                self.rewrite_overloaded_expr(scrutinee, arities);
                for arm in arms {
                    self.rewrite_overloaded_stmts(&mut arm.body, arities);
                }
            }
            Expr::Typed { expression, .. }
            | Expr::Unary {
                operand: expression,
                ..
            }
            | Expr::Field {
                base: expression, ..
            }
            | Expr::Group(expression) => self.rewrite_overloaded_expr(expression, arities),
            Expr::Binary { left, right, .. } => {
                self.rewrite_overloaded_expr(left, arities);
                self.rewrite_overloaded_expr(right, arities);
            }
            Expr::Call { callee, arguments } => {
                for arg in arguments.iter_mut() {
                    self.rewrite_overloaded_expr(arg, arities);
                }
                if let Expr::Variable(name) = callee.as_mut() {
                    if let Some(valid) = arities.get(name.as_str()) {
                        let argc = arguments.len();
                        if valid.contains(&argc) {
                            *name = format!("{name}__ucell_arity_{argc}");
                        } else {
                            self.diagnostics.push(Diagnostic {
                                span: 0..0,
                                message: format!(
                                    "no overload of `{name}` accepts {argc} arguments (available arities: {valid:?})"
                                ),
                            });
                        }
                    }
                } else {
                    self.rewrite_overloaded_expr(callee, arities);
                }
            }
            Expr::Record { fields, .. } => {
                for (_, v) in fields {
                    self.rewrite_overloaded_expr(v, arities);
                }
            }
            Expr::Array(items) | Expr::BinaryLiteral(items) => {
                for item in items {
                    self.rewrite_overloaded_expr(item, arities);
                }
            }
            Expr::MapLiteral(entries) => {
                for (k, v) in entries {
                    self.rewrite_overloaded_expr(k, arities);
                    self.rewrite_overloaded_expr(v, arities);
                }
            }
            Expr::Comprehension { output, qualifiers } => {
                match output {
                    ComprehensionOutput::List(v) => self.rewrite_overloaded_expr(v, arities),
                    ComprehensionOutput::Map { key, value } => {
                        self.rewrite_overloaded_expr(key, arities);
                        self.rewrite_overloaded_expr(value, arities);
                    }
                    ComprehensionOutput::Binary(vs) => {
                        for v in vs {
                            self.rewrite_overloaded_expr(v, arities);
                        }
                    }
                }
                for q in qualifiers {
                    match q {
                        Qualifier::Generate { iterable, .. }
                        | Qualifier::MapGenerate { iterable, .. }
                        | Qualifier::BinaryGenerate { iterable, .. } => {
                            self.rewrite_overloaded_expr(iterable, arities);
                        }
                        Qualifier::Filter(c) => self.rewrite_overloaded_expr(c, arities),
                    }
                }
            }
            Expr::Index { base, index } => {
                self.rewrite_overloaded_expr(base, arities);
                self.rewrite_overloaded_expr(index, arities);
            }
            Expr::Slice { base, start, end } => {
                self.rewrite_overloaded_expr(base, arities);
                if let Some(s) = start {
                    self.rewrite_overloaded_expr(s, arities);
                }
                if let Some(e) = end {
                    self.rewrite_overloaded_expr(e, arities);
                }
            }
        }
    }

    /// LC-11: Check whether the current `move` identifier starts a `move <expr>`
    /// traversal modifier rather than a plain variable/call named `move`.
    pub(super) fn starts_move_traversal(&self) -> bool {
        if !matches!(&self.current().kind, Kind::Ident(s) if s == "move") {
            return false;
        }
        match self.tokens.get(self.pos + 1).map(|t| &t.kind) {
            None | Some(Kind::Eof) => false,
            Some(Kind::Symbol(s))
                if matches!(
                    *s,
                    "(" | "{" | "=" | ":" | "." | "," | ";" | ".." | "..=" | ")" | "]" | "}"
                ) =>
            {
                false
            }
            Some(Kind::Ident(s)) if s == "begin" => false,
            _ => true,
        }
    }

    /// LC-11: Parse a traversal iterable with optional `&` (explicit borrow) or
    /// contextual `move` (explicit consuming move) modifier.
    /// Returns `(iterable_expr, Some(temp_binding_name))` when `move` is used.
    pub(super) fn parse_traversal_iterable(
        &mut self,
        followed_by_block: bool,
    ) -> Result<(Expr, Option<String>), Diagnostic> {
        if self.eat("&") {
            let expr = self.expression_context(0, followed_by_block)?;
            return Ok((expr, None));
        }
        if self.starts_move_traversal() {
            self.advance();
            let expr = self.expression_context(0, followed_by_block)?;
            let id = self.binding_id();
            return Ok((expr, Some(format!("{TUPLE_BINDING_PREFIX}move_{id}"))));
        }
        let expr = self.expression_context(0, followed_by_block)?;
        Ok((expr, None))
    }

    /// LC-11: Wrap a `move` comprehension iterable in a single-arm `case` block
    /// that binds the source into a fresh temporary so ownership analysis marks
    /// the source moved before iteration.
    pub(super) fn wrap_move_iterable_expr(iterable: Expr, temp: String) -> Expr {
        Expr::Case {
            scrutinee: Box::new(Expr::Boolean(true)),
            arms: vec![MatchArm {
                pattern: Pattern::Wildcard,
                body: vec![
                    Statement::Let {
                        name: temp.clone(),
                        ty: None,
                        value: iterable,
                    },
                    Statement::Expr(Expr::Variable(temp)),
                ],
            }],
        }
    }

    /// LC-13: Contextual Actor call sugar:
    /// `send actor.Handler(args)`, `call actor.Handler(args)`,
    /// `request actor.Handler(args)`, `try_request actor.Handler(args)`,
    /// `remote_request actor.Handler(args)` (including field-access receivers
    /// such as `call state.worker.Ping()`).
    pub(super) fn try_actor_call_sugar(&mut self) -> Result<Option<Expr>, Diagnostic> {
        let op = match &self.current().kind {
            Kind::Ident(s)
                if matches!(
                    s.as_str(),
                    "send" | "call" | "request" | "try_request" | "remote_request"
                ) =>
            {
                s.clone()
            }
            _ => return Ok(None),
        };
        // Look ahead for: <ident> ( . <ident> )+ (
        let Some(Kind::Ident(first_ident)) = self.tokens.get(self.pos + 1).map(|t| &t.kind) else {
            return Ok(None);
        };
        if matches!(
            first_ident.as_str(),
            "if" | "case"
                | "for"
                | "while"
                | "fn"
                | "return"
                | "begin"
                | "receive"
                | "true"
                | "false"
                | "not"
                | "bnot"
                | "await"
                | "break"
                | "continue"
                | "in"
                | "end"
        ) {
            return Ok(None);
        }
        let mut idx = self.pos + 2;
        let mut segments = vec![first_ident.clone()];
        while matches!(self.tokens.get(idx).map(|t| &t.kind), Some(Kind::Symbol("."))) {
            let Some(Kind::Ident(seg)) = self.tokens.get(idx + 1).map(|t| &t.kind) else {
                return Ok(None);
            };
            segments.push(seg.clone());
            idx += 2;
        }
        if segments.len() < 2
            || !matches!(self.tokens.get(idx).map(|t| &t.kind), Some(Kind::Symbol("(")))
        {
            return Ok(None);
        }
        // Advance past op and the dotted path; `idx` now points to `(`.
        self.pos = idx;
        let arguments = self.call_arguments()?;
        let handler = segments.pop().expect("at least two segments");
        let mut seg_iter = segments.into_iter();
        let mut receiver = Expr::Variable(seg_iter.next().expect("receiver root"));
        for field in seg_iter {
            receiver = Expr::Field {
                base: Box::new(receiver),
                name: field,
            };
        }
        Ok(Some(Expr::Call {
            callee: Box::new(Expr::Variable(op)),
            arguments: vec![
                receiver,
                Expr::Call {
                    callee: Box::new(Expr::Variable(format!("__ucell_infer_actor__::{handler}"))),
                    arguments,
                },
            ],
        }))
    }
}
