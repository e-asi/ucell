//! Resolve source assignment names before type, ownership and Ref-origin checks.
use super::*;
use list_patterns::{MATCH_BIND, PREFIX};

type Scope = HashSet<String>;

#[derive(Default)]
struct Resolver {
    next_temporary: usize,
}

impl Resolver {
    fn function(&mut self, function: &mut Function, implicit: Option<&str>) {
        self.next_temporary = 0;
        let mut scope = function.params.iter().map(|param| param.name.clone()).collect::<Scope>();
        scope.extend(implicit.map(str::to_owned));
        self.body(&mut function.body, &mut scope);
    }

    fn body(&mut self, body: &mut Vec<Statement>, scope: &mut Scope) {
        let mut resolved = Vec::with_capacity(body.len());
        for statement in std::mem::take(body) {
            match statement {
                Statement::Let { name, ty, mut value } => {
                    self.expr(&mut value, scope);
                    let source_assignment = match &mut value {
                        Expr::Call { callee, arguments } if matches!(callee.as_ref(), Expr::Variable(marker) if marker == MATCH_BIND) =>
                            arguments.pop(),
                        _ => None,
                    };
                    if let Some(mut value) = source_assignment {
                        if scope.contains(&name) {
                            if let Some(ty) = ty {
                                let temporary = format!("{PREFIX}_typed_assignment_{}", self.next_temporary);
                                self.next_temporary += 1;
                                resolved.push(Statement::Let { name: temporary.clone(), ty: Some(ty), value });
                                value = Expr::Variable(temporary);
                            }
                            resolved.push(Statement::Expr(Expr::Binary {
                                operator: "=".into(), left: Box::new(Expr::Variable(name)), right: Box::new(value),
                            }));
                            continue;
                        }
                        resolved.push(Statement::Let { name: name.clone(), ty, value });
                    } else {
                        resolved.push(Statement::Let { name: name.clone(), ty, value });
                    }
                    scope.insert(name);
                }
                mut statement => {
                    match &mut statement {
                        Statement::Expr(value) | Statement::Return(Some(value)) => self.expr(value, scope),
                        Statement::Block(body) => self.body(body, &mut scope.clone()),
                        Statement::If { condition, then_body, else_body } => {
                            self.expr(condition, scope);
                            self.body(then_body, &mut scope.clone());
                            self.body(else_body, &mut scope.clone());
                        }
                        Statement::While { condition, body } => {
                            self.expr(condition, scope);
                            self.body(body, &mut scope.clone());
                        }
                        Statement::For { name, iterable, body } => {
                            self.expr(iterable, scope);
                            let mut inner = scope.clone();
                            inner.insert(name.clone());
                            self.body(body, &mut inner);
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

    fn arms(&mut self, scrutinee: &mut Expr, arms: &mut [MatchArm], scope: &Scope) {
        self.expr(scrutinee, scope);
        for arm in arms {
            let mut inner = scope.clone();
            if let Pattern::Variant { binding: Some(name), .. } = &arm.pattern {
                inner.insert(name.clone());
            }
            self.body(&mut arm.body, &mut inner);
        }
    }

    fn expr(&mut self, expr: &mut Expr, scope: &Scope) {
        match expr {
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
                let mut inner = scope.clone();
                for qualifier in qualifiers {
                    match qualifier {
                        Qualifier::Generate { name, iterable } | Qualifier::BinaryGenerate { name, iterable } => {
                            self.expr(iterable, &inner);
                            inner.insert(name.clone());
                        }
                        Qualifier::MapGenerate { key, value, iterable } => {
                            self.expr(iterable, &inner);
                            inner.insert(key.clone());
                            inner.insert(value.clone());
                        }
                        Qualifier::Filter(condition) => self.expr(condition, &inner),
                    }
                }
                match output {
                    ComprehensionOutput::List(value) => self.expr(value, &inner),
                    ComprehensionOutput::Map { key, value } => {
                        self.expr(key, &inner);
                        self.expr(value, &inner);
                    }
                    ComprehensionOutput::Binary(values) => for value in values { self.expr(value, &inner); },
                }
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
                let scope = actor.params.iter().map(|param| param.name.clone()).collect();
                for field in &mut actor.state { resolver.expr(&mut field.initial, &scope); }
                for handler in &mut actor.handlers { resolver.function(handler, Some("state")); }
                for upgrade in &mut actor.upgrades {
                    resolver.body(&mut upgrade.body, &mut Scope::from([upgrade.old_parameter.clone()]));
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
