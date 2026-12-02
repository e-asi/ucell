//! Resolve source assignment names before type, ownership and Ref-origin checks.
use super::*;
use list_patterns::{CASE_BIND, MATCH_BIND, PREFIX};

// A case capture can hide an outer name for the duration of one guard or arm.
#[derive(Default)]
struct Scope {
    names: HashMap<String, Option<String>>,
    undo: Vec<(String, Option<Option<String>>)>,
    depth: usize,
}
impl Scope {
    fn get(&self, name: &str) -> Option<&Option<String>> { self.names.get(name) }
    fn insert(&mut self, name: String, alias: Option<String>) {
        if self.depth == 0 { self.names.insert(name, alias); }
        else {
            let previous = self.names.insert(name.clone(), alias);
            self.undo.push((name, previous));
        }
    }
    fn enter(&mut self) -> usize { self.depth += 1; self.undo.len() }
    fn leave(&mut self, mark: usize) {
        while self.undo.len() > mark {
            let (name, previous) = self.undo.pop().expect("scope undo");
            match previous {
                Some(alias) => { self.names.insert(name, alias); }
                None => { self.names.remove(&name); }
            }
        }
        self.depth -= 1;
    }
}
impl FromIterator<(String, Option<String>)> for Scope {
    fn from_iter<T: IntoIterator<Item=(String, Option<String>)>>(iter: T) -> Self {
        Self { names: iter.into_iter().collect(), ..Self::default() }
    }
}

#[derive(Default)]
struct Resolver {
    next_temporary: usize,
}

impl Resolver {
    fn function(&mut self, function: &mut Function, implicit: Option<&str>) {
        self.next_temporary = 0;
        let mut scope = function.params.iter().map(|param| (param.name.clone(), None)).collect::<Scope>();
        if let Some(name) = implicit { scope.insert(name.to_owned(), None); }
        self.body(&mut function.body, &mut scope);
    }

    fn scoped_body(&mut self, body: &mut Vec<Statement>, scope: &mut Scope) {
        let mark=scope.enter();
        self.body(body, scope);
        scope.leave(mark);
    }

    fn body(&mut self, body: &mut Vec<Statement>, scope: &mut Scope) {
        let mut resolved = Vec::with_capacity(body.len());
        for statement in std::mem::take(body) {
            match statement {
                Statement::Let { name, ty, mut value } => {
                    self.expr(&mut value, scope);
                    let pattern_binding = match &mut value {
                        Expr::Call { callee, arguments } if arguments.len() == 1 => match callee.as_ref() {
                            Expr::Variable(marker) if marker == MATCH_BIND || marker == CASE_BIND =>
                                arguments.pop().map(|input| (marker == MATCH_BIND, input)),
                            _ => None,
                        },
                        _ => None,
                    };
                    if let Some((assignment, input)) = pattern_binding {
                        value = input;
                        if let Some(alias) = scope.get(&name) {
                            if assignment {
                                if let Some(ty) = ty {
                                    let temporary = format!("{PREFIX}_typed_assignment_{}", self.next_temporary);
                                    self.next_temporary += 1;
                                    resolved.push(Statement::Let { name: temporary.clone(), ty: Some(ty), value });
                                    value = Expr::Variable(temporary);
                                }
                                resolved.push(Statement::Expr(Expr::Binary {
                                    operator: "=".into(), left: Box::new(Expr::Variable(alias.clone().unwrap_or(name))), right: Box::new(value),
                                }));
                            } else {
                                let local = format!("{PREFIX}_case_binding_{}", self.next_temporary);
                                self.next_temporary += 1;
                                scope.insert(name, Some(local.clone()));
                                resolved.push(Statement::Let { name: local, ty, value });
                            }
                            continue;
                        }
                    }
                    scope.insert(name.clone(), None);
                    resolved.push(Statement::Let { name, ty, value });
                }
                mut statement => {
                    match &mut statement {
                        Statement::Expr(value) | Statement::Return(Some(value)) => self.expr(value, scope),
                        Statement::Block(body) => self.scoped_body(body, scope),
                        Statement::If { condition, then_body, else_body } => {
                            self.expr(condition, scope);
                            self.scoped_body(then_body, scope);
                            self.scoped_body(else_body, scope);
                        }
                        Statement::While { condition, body } => {
                            self.expr(condition, scope);
                            self.scoped_body(body, scope);
                        }
                        Statement::For { name, iterable, body } => {
                            self.expr(iterable, scope);
                            let mark = scope.enter();
                            scope.insert(name.clone(), None);
                            self.body(body, scope);
                            scope.leave(mark);
                        }
                        Statement::Match { scrutinee, arms } => self.arms(scrutinee, arms, scope),
                        _ => {}
                    }
                    resolved.push(statement);
                }
            }
        }
        *body = resolved;
    }

    fn arms(&mut self, scrutinee: &mut Expr, arms: &mut [MatchArm], scope: &mut Scope) {
        self.expr(scrutinee, scope);
        for arm in arms {
            let mark=scope.enter();
            if let Pattern::Variant { binding: Some(name), .. } = &arm.pattern {
                scope.insert(name.clone(), None);
            }
            self.body(&mut arm.body, scope);
            scope.leave(mark);
        }
    }

    fn expr(&mut self, expr: &mut Expr, scope: &mut Scope) {
        match expr {
            Expr::Variable(name) => if let Some(Some(local)) = scope.get(name) { name.clone_from(local); },
            Expr::Case { scrutinee, arms } => self.arms(scrutinee, arms, scope),
            Expr::Call { callee, arguments } => {
                self.expr(callee, scope);
                for argument in arguments { self.expr(argument, scope); }
            }
            Expr::Binary { left, right, .. } | Expr::Index { base: left, index: right } => {
                self.expr(left, scope);
                self.expr(right, scope);
            }
            Expr::Unary { operand, .. } | Expr::Group(operand) |
            Expr::Typed { expression: operand, .. } | Expr::Field { base: operand, .. } => self.expr(operand, scope),
            Expr::Slice { base, start, end } => {
                self.expr(base, scope);
                for bound in start.iter_mut().chain(end) { self.expr(bound, scope); }
            }
            Expr::Record { fields, .. } => for (_, value) in fields { self.expr(value, scope); },
            Expr::Array(values) | Expr::BinaryLiteral(values) => for value in values { self.expr(value, scope); },
            Expr::MapLiteral(entries) => for (key, value) in entries {
                self.expr(key, scope);
                self.expr(value, scope);
            },
            Expr::Comprehension { output, qualifiers } => {
                let mark=scope.enter();
                for qualifier in qualifiers {
                    match qualifier {
                        Qualifier::Generate { name, iterable } | Qualifier::BinaryGenerate { name, iterable } => {
                            self.expr(iterable, scope);
                            scope.insert(name.clone(), None);
                        }
                        Qualifier::MapGenerate { key, value, iterable } => {
                            self.expr(iterable, scope);
                            scope.insert(key.clone(), None);
                            scope.insert(value.clone(), None);
                        }
                        Qualifier::Filter(condition) => self.expr(condition, scope),
                    }
                }
                match output {
                    ComprehensionOutput::List(value) => self.expr(value, scope),
                    ComprehensionOutput::Map { key, value } => {
                        self.expr(key, scope);
                        self.expr(value, scope);
                    }
                    ComprehensionOutput::Binary(values) => for value in values { self.expr(value, scope); },
                }
                scope.leave(mark);
            }
            _ => {}
        }
    }
}

pub(super) fn resolve(program: &mut Program) {
    let mut resolver = Resolver::default();
    for item in &mut program.items {
        match item {
            Item::Function(function) => resolver.function(function, None),
            Item::Actor(actor) => {
                let mut scope = actor.params.iter().map(|param| (param.name.clone(), None)).collect();
                for field in &mut actor.state { resolver.expr(&mut field.initial, &mut scope); }
                for handler in &mut actor.handlers { resolver.function(handler, Some("state")); }
                for upgrade in &mut actor.upgrades {
                    let mut scope=std::iter::once((upgrade.old_parameter.clone(),None)).collect();
                    resolver.body(&mut upgrade.body, &mut scope);
                }
            }
        }
    }
    for declaration in &mut program.traits {
        for method in &mut declaration.methods { resolver.function(&mut method.function, None); }
    }
    for declaration in &mut program.impls {
        for method in &mut declaration.methods { resolver.function(method, None); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scope_undo_restores_shadowed_and_absent_names() {
        let mut scope=Scope::default();
        scope.insert("outer".into(),Some("original".into()));
        let first=scope.enter();
        scope.insert("outer".into(),None);
        scope.insert("local".into(),Some("inner".into()));
        let second=scope.enter();
        scope.insert("local".into(),None);
        scope.leave(second);
        assert_eq!(scope.get("local"),Some(&Some("inner".into())));
        scope.leave(first);
        assert_eq!(scope.get("outer"),Some(&Some("original".into())));
        assert!(scope.get("local").is_none());
    }
}
