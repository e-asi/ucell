use std::collections::HashMap;
use ucellc_parser::{Expr, Function, Statement};

pub(crate) fn direct_call(mut value: &Expr) -> Option<(&str, &[Expr])> {
    while let Expr::Group(inner) = value {
        value = inner;
    }
    let Expr::Call { callee, arguments } = value else { return None };
    let Expr::Variable(target) = callee.as_ref() else { return None };
    Some((target, arguments))
}

pub(crate) fn recursive_tail(function: &Function) -> bool {
    body_has_tail(&function.body, &mut |target| target == function.name, true)
}

fn value_has_tail(mut value: &Expr, visit: &mut impl FnMut(&str) -> bool) -> bool {
    while let Expr::Group(inner) = value {
        value = inner;
    }
    if let Expr::Case { arms, .. } = value {
        return arms.iter().any(|arm| body_has_tail(&arm.body, visit, true));
    }
    direct_call(value).is_some_and(|(target, _)| visit(target))
}

fn body_has_tail(body: &[Statement], visit: &mut impl FnMut(&str) -> bool, tail: bool) -> bool {
    body.iter().enumerate().any(|(index, stmt)| {
        let last = tail && matches!(&body[index + 1..], [] | [Statement::Return(None)]);
        match stmt {
            Statement::Return(Some(value)) => value_has_tail(value, visit),
            Statement::Expr(Expr::Case { arms, .. }) | Statement::Match { arms, .. } => {
                arms.iter().any(|arm| body_has_tail(&arm.body, visit, last))
            }
            Statement::Expr(value) if last => value_has_tail(value, visit),
            Statement::If { then_body, else_body, .. } => {
                body_has_tail(then_body, visit, last) || body_has_tail(else_body, visit, last)
            }
            Statement::Block(body) => body_has_tail(body, visit, last),
            Statement::While { body, .. } | Statement::For { body, .. } => {
                body_has_tail(body, visit, false)
            }
            _ => false,
        }
    })
}

/// Return strongly connected components of the eligible tail-call graph.
/// Ordinary calls do not contribute edges, even when they are recursive.
pub(crate) fn mutual_groups(
    functions: &[&Function],
    eligible: impl Fn(usize, usize) -> bool,
) -> Vec<Vec<usize>> {
    let indices: HashMap<_, _> = functions.iter().enumerate().map(|(index, function)|
        (function.name.as_str(), index)).collect();
    let mut forward = vec![Vec::new(); functions.len()];
    let mut reverse = vec![Vec::new(); functions.len()];
    for (source, function) in functions.iter().enumerate() {
        body_has_tail(&function.body, &mut |target| {
            if let Some(&target) = indices.get(target) {
                if source != target && eligible(source, target) {
                    forward[source].push(target);
                    reverse[target].push(source);
                }
            }
            false
        }, true);
    }

    let mut seen = vec![false; functions.len()];
    let mut order = Vec::new();
    for start in 0..functions.len() {
        let mut pending = vec![(start, false)];
        while let Some((index, finished)) = pending.pop() {
            if finished {
                order.push(index);
            } else if !std::mem::replace(&mut seen[index], true) {
                pending.push((index, true));
                pending.extend(forward[index].iter().map(|&target| (target, false)));
            }
        }
    }
    seen.fill(false);
    let mut groups = Vec::new();
    for start in order.into_iter().rev() {
        let mut members = Vec::new();
        let mut pending = vec![start];
        while let Some(index) = pending.pop() {
            if !std::mem::replace(&mut seen[index], true) {
                members.push(index);
                pending.extend(&reverse[index]);
            }
        }
        if members.len() > 1 {
            members.sort_unstable();
            groups.push(members);
        }
    }
    groups
}
