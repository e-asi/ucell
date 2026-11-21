//! Coalescing has the same control flow and ownership as an Option case.
use super::{Expr, MatchArm, Pattern, Statement};

pub(super) const PREFIX: &str = "__ucell_coalesce_value_";

pub(super) fn expression(subject: Expr, fallback: Expr, binding: String) -> Expr {
    // Keep this a value expression even when the parser lowers tail cases
    // to statement matches. The surrounding expression can supply its type.
    Expr::Group(Box::new(Expr::Case {
        scrutinee: Box::new(subject),
        arms: vec![
            MatchArm {
                pattern: Pattern::Variant { name: "Some".into(), binding: Some(binding.clone()) },
                body: vec![Statement::Expr(Expr::Variable(binding))],
            },
            MatchArm {
                pattern: Pattern::Variant { name: "None".into(), binding: None },
                body: vec![Statement::Expr(fallback)],
            },
        ],
    }))
}

pub fn fallback(arms: &[MatchArm]) -> Option<&Expr> {
    let [some, none] = arms else { return None };
    if matches!(&some.pattern, Pattern::Variant { name, binding: Some(binding) }
        if name == "Some" && binding.starts_with(PREFIX))
    {
        if let Some(Statement::Expr(fallback)) = none.body.last() {
            return Some(fallback);
        }
    }
    None
}

/// A direct Some constructor can infer its payload. A nullary None uses the
/// fallback for that purpose. A typed subject retains its own type.
pub fn constructor_hint<'a>(mut subject: &'a Expr, arms: &'a [MatchArm]) -> Option<&'a Expr> {
    let fallback = fallback(arms)?;
    while let Expr::Group(inner) = subject { subject = inner; }
    match subject {
        Expr::Variable(name) if name == "None" => Some(fallback),
        Expr::Call { callee, arguments } => match (callee.as_ref(), arguments.as_slice()) {
            (Expr::Variable(name), [payload]) if name == "Some" => Some(payload),
            (Expr::Variable(name), []) if name == "None" => Some(fallback),
            _ => None,
        },
        _ => None,
    }
}
