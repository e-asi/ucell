//! `Shared<T>` is disabled in favor of Actor-private state and ETS-style
//! `std_table` / `std_atomic` / `std_mutex` resources. This module retains only
//! the compile-time rejection entry points and `cancel_request` external marker.
use crate::{fail, Result};
use std::collections::HashSet;
use ucellc_parser::{
    self as ast, Expr as E, Function, Item, Program, Statement as S, Type, TypeDecl,
};

const PREFIX: &str = "__ucell_shared_";
pub const DISABLED_MESSAGE: &str =
    "Shared<T> is disabled; use std_table, std_atomic, or std_mutex instead";

pub fn operation(name: &str) -> bool {
    matches!(
        name,
        "shared_new" | "shared_get" | "shared_set" | "shared_swap" | "shared_add" | "shared_close"
    )
}

/// Validate source before specialization can erase template names.
/// Business code must not use `Shared<T>` or compiler-reserved `__ucell_shared_*` names.
pub fn validate_source(program: &Program) -> Result<()> {
    if needed(program) {
        return fail(DISABLED_MESSAGE);
    }
    for declaration in &program.types {
        let name = match declaration {
            TypeDecl::Struct(s) => &s.name,
            TypeDecl::Enum(e) => &e.name,
        };
        if name == "Shared" || name.starts_with(PREFIX) {
            return fail(DISABLED_MESSAGE);
        }
    }
    for item in &program.items {
        match item {
            Item::Function(f) if f.name.starts_with(PREFIX) || operation(&f.name) => {
                return fail(DISABLED_MESSAGE);
            }
            Item::Actor(a) if a.name.starts_with(PREFIX) => {
                return fail(DISABLED_MESSAGE);
            }
            _ => {}
        }
    }
    Ok(())
}

pub fn external(name: &str) -> bool {
    name == "__ucell_local_op_ref_cancel_request_0"
}

#[derive(Clone, Default)]
pub struct Registry;
impl Registry {
    pub fn restore(&self, t: &Type) -> Type {
        t.clone()
    }
    pub fn display_name(&self, _name: &str) -> Option<String> {
        None
    }
    pub fn merge(&mut self, _other: &Self) {}
    pub fn retain_shapes<'a>(
        &mut self,
        _shapes: impl IntoIterator<Item = &'a ucellc_mir::sum_layout::ValueShape>,
    ) {
        let _ = HashSet::<String>::new();
    }
}

pub fn needed(program: &Program) -> bool {
    fn ty(t: &Type) -> bool {
        t.name == "Shared" || t.arguments.iter().any(ty)
    }
    fn expr(e: &E) -> bool {
        match e {
            E::Call { callee, arguments } => {
                matches!(bare(callee), E::Variable(n) if operation(n))
                    || expr(callee)
                    || arguments.iter().any(expr)
            }
            E::Unary { operand, .. } | E::Group(operand) | E::Field { base: operand, .. } => {
                expr(operand)
            }
            E::Binary { left, right, .. }
            | E::Index {
                base: left,
                index: right,
            } => expr(left) || expr(right),
            E::Record { fields, .. } => fields.iter().any(|(_, e)| expr(e)),
            E::Array(v) => v.iter().any(expr),
            E::Slice { base, start, end } => {
                expr(base) || start.iter().chain(end).any(|e| expr(e))
            }
            _ => ast::comprehension::children(e).into_iter().any(expr),
        }
    }
    fn body(b: &[S]) -> bool {
        b.iter().any(|s| match s {
            S::Let { ty: t, value, .. } => t.as_ref().is_some_and(ty) || expr(value),
            S::Expr(e) | S::Return(Some(e)) => expr(e),
            S::Block(b) => body(b),
            S::For {
                iterable, body: b, ..
            } => expr(iterable) || body(b),
            S::While { condition, body: b } => expr(condition) || body(b),
            S::If {
                condition,
                then_body,
                else_body,
            } => expr(condition) || body(then_body) || body(else_body),
            S::Match { scrutinee, arms } => expr(scrutinee) || arms.iter().any(|a| body(&a.body)),
            _ => false,
        })
    }
    fn function(f: &Function) -> bool {
        f.params.iter().any(|p| ty(&p.ty)) || f.output.as_ref().is_some_and(ty) || body(&f.body)
    }
    program.types.iter().any(|d| match d {
        TypeDecl::Struct(s) => s.fields.iter().any(|p| ty(&p.ty)),
        TypeDecl::Enum(e) => e
            .variants
            .iter()
            .any(|v| v.payload.as_ref().is_some_and(ty)),
    }) || program.items.iter().any(|i| match i {
        Item::Function(f) => function(f),
        Item::Actor(a) => {
            a.params.iter().any(|p| ty(&p.ty))
                || a.state.iter().any(|s| ty(&s.ty) || expr(&s.initial))
                || a.handlers.iter().any(function)
        }
    })
}

fn bare(e: &E) -> &E {
    if let E::Group(e) = e {
        bare(e)
    } else {
        e
    }
}

pub fn expand(program: &Program) -> Result<Program> {
    Ok(expand_registered(program)?.0)
}

pub fn expand_registered(program: &Program) -> Result<(Program, Registry)> {
    validate_source(program)?;
    Ok((program.clone(), Registry))
}
