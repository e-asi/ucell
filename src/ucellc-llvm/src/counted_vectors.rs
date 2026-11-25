use std::collections::HashMap;
use ucellc_mir::nested::{
    defined_register_iter, operand_iter, Binary, Block, Exit, Function, Op, Reg,
};
use ucellc_mir::sum_layout::{Value, ValueShape};

/// A private Vec built by one unconditional push on each iteration of
/// `i = 0; while i < n { ...; i += 1 }`. A capacity hint must never be
/// observable through a call, return, embedding, or capacity query.
pub(super) fn capacity_hints(f: &Function) -> HashMap<Reg, Reg> {
    let mut hints = HashMap::new();
    if f.signature.result.iter().any(|s| !s.is_copy_value())
        || !f.blocks.iter().flat_map(|b| &b.operations).all(|op| {
            matches!(
                op,
                Op::Phi { .. } | Op::Len { .. } | Op::Index { .. } | Op::Clone { .. }
            ) || matches!(op, Op::VecPush { value, .. } if f.kinds[value.0].is_copy_value())
                || operand_iter(op).all(|r| f.kinds[r.0].is_copy_value())
        })
    {
        return hints;
    }
    let mut definitions = vec![None; f.kinds.len()];
    for (block, op) in f
        .blocks
        .iter()
        .enumerate()
        .flat_map(|(b, body)| body.operations.iter().map(move |op| (Block(b), op)))
    {
        for r in defined_register_iter(op) {
            definitions[r.0] = Some((block, op));
        }
    }
    let constant = |r: Reg, n: u64| matches!(definitions[r.0], Some((_, Op::Const { value: Value::U64(v), .. })) if *v == n);
    for (h, header) in f.blocks.iter().enumerate() {
        let Some(Exit::Branch {
            condition,
            yes: body,
            ..
        }) = header.exit
        else {
            continue;
        };
        if f.blocks[body.0].exit != Some(Exit::Jump(Block(h))) {
            continue;
        }
        let Some((
            _,
            Op::Binary {
                op: Binary::Less,
                left: index,
                right: bound,
                ..
            },
        )) = definitions[condition.0]
        else {
            continue;
        };
        let edges = |r: Reg| {
            let (owner, Op::Phi { sources, .. }) = definitions[r.0]? else {
                return None;
            };
            if owner != Block(h) {
                return None;
            }
            let [a, b] = sources.as_slice() else {
                return None;
            };
            if a.0 == body {
                Some((*b, a.1))
            } else if b.0 == body {
                Some((*a, b.1))
            } else {
                None
            }
        };
        let Some(((pre, initial), next)) = edges(*index) else {
            continue;
        };
        let Some(((bound_pre, n), invariant)) = edges(*bound) else {
            continue;
        };
        if !constant(initial, 0)
            || bound_pre != pre
            || invariant != *bound
            || f.kinds[n.0] != ValueShape::U64
            || !f.parameters.contains(&n)
            || f.blocks[pre.0].exit != Some(Exit::Jump(Block(h)))
        {
            continue;
        }
        if !matches!(definitions[next.0], Some((b, Op::Binary { op: Binary::Add, left, right, .. }))
            if b == body && left == index && constant(*right, 1))
        {
            continue;
        }
        for op in &f.blocks[body.0].operations {
            let Op::VecPush { source, dest, .. } = op else {
                continue;
            };
            let Some(((from, empty), pushed)) = edges(*source) else {
                continue;
            };
            if from == pre
                && pushed == *dest
                && matches!(definitions[empty.0],
                Some((b, Op::VecNew { capacity, .. })) if b == pre && constant(*capacity, 0))
            {
                hints.insert(empty, n);
            }
        }
    }
    hints
}
