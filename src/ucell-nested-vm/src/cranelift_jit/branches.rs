use std::collections::HashSet;

use super::ops::trap_if;
use super::FAULT_ARITHMETIC;
use cranelift_codegen::ir::{types, Block, InstBuilder, Value as ClifVal};
use cranelift_frontend::FunctionBuilder;
use ucellc_mir::nested::{defined_register_iter, Binary, Block as MirBlock, Exit, Function, Op, Reg};
use ucellc_mir::sum_layout::{Value, ValueShape};

/// With lo < hi on the only incoming edge, hi - lo fits and so does
/// lo + (hi - lo) / 2. The midpoint is below hi, so its increment fits too.
pub(super) fn checked_midpoint_ops(f: &Function, predecessors: &[usize]) -> HashSet<Reg> {
    let mut safe = HashSet::new();
    if !f.blocks.iter().flat_map(|block| &block.operations).any(|op|
        matches!(op, Op::Binary { op: Binary::Divide, .. }))
    {
        return safe;
    }
    let mut definitions = vec![None; f.kinds.len()];
    let mut midpoints = HashSet::new();
    for (block, body) in f.blocks.iter().enumerate() {
        for op in &body.operations {
            for register in defined_register_iter(op) {
                definitions[register.0] = Some((block, op));
            }
        }
    }
    for block in &f.blocks {
        let Some(Exit::Branch { condition, yes, .. }) = block.exit else { continue; };
        if yes.0 == 0 || predecessors[yes.0] != 1 {
            continue;
        }
        let Some((_, Op::Binary { op: Binary::Less, left: lo, right: hi, .. })) =
            definitions[condition.0] else { continue; };
        if f.kinds[lo.0] != ValueShape::U64 {
            continue;
        }
        for op in &f.blocks[yes.0].operations {
            let Op::Binary { dest, op: Binary::Add, left, right } = op else { continue; };
            if left != lo {
                continue;
            }
            let Some((div_block, Op::Binary { op: Binary::Divide, left: span, right: divisor, .. })) =
                definitions[right.0] else { continue; };
            if div_block != yes.0 || !matches!(definitions[divisor.0],
                Some((_, Op::Const { value: Value::U64(2), .. })))
            {
                continue;
            }
            let Some((sub_block, Op::Binary { op: Binary::Subtract, left: upper, right: lower, .. })) =
                definitions[span.0] else { continue; };
            if sub_block == yes.0 && upper == hi && lower == lo {
                safe.insert(*span);
                safe.insert(*dest);
                midpoints.insert(*dest);
            }
        }
    }
    if !midpoints.is_empty() {
        for block in &f.blocks {
            for op in &block.operations {
                if let Op::Binary { dest, op: Binary::Add, left, right } = op {
                    if midpoints.contains(left) && matches!(definitions[right.0],
                        Some((_, Op::Const { value: Value::U64(1), .. })))
                    {
                        safe.insert(*dest);
                    }
                }
            }
        }
    }
    safe
}

// If-convert a pair of scalar Phi updates where just one arm increments
// a bound. Speculative overflow is a fault only when that arm was taken.
pub(super) fn select_increment(
    f: &Function,
    yes: MirBlock,
    no: MirBlock,
    predecessors: &[usize],
    safepoints: &[bool],
    safe_ops: &HashSet<Reg>,
    builder: &mut FunctionBuilder,
    cond: ClifVal,
    regs: &mut [Vec<ClifVal>],
    fault: Block,
) -> Option<(MirBlock, Vec<ClifVal>)> {
    if yes == no
        || predecessors[yes.0] != 1
        || predecessors[no.0] != 1
        || safepoints[yes.0]
        || safepoints[no.0]
    {
        return None;
    }
    let left = &f.blocks[yes.0];
    let right = &f.blocks[no.0];
    let Some(Exit::Jump(join)) = left.exit else {
        return None;
    };
    if right.exit != left.exit || join == yes || join == no {
        return None;
    }
    let (ops, on_true) = if left.operations.is_empty() {
        (&right.operations, false)
    } else if right.operations.is_empty() {
        (&left.operations, true)
    } else {
        return None;
    };
    let [Op::Const {
        dest: one,
        value: Value::U64(1),
    }, Op::Binary {
        dest,
        op: Binary::Add,
        left: value,
        right: rhs,
    }] = ops.as_slice()
    else {
        return None;
    };
    if rhs != one || value == one || f.kinds[dest.0] != ValueShape::U64 {
        return None;
    }
    let phis = &f.blocks[join.0].operations;
    if !matches!(phis.get(1), Some(Op::Phi { .. })) {
        return None;
    }
    let one_val = builder.ins().iconst(types::I64, 1);
    let next = if safe_ops.contains(dest) {
        builder.ins().iadd(regs[value.0][0], one_val)
    } else {
        let (next, overflow) = builder.ins().uadd_overflow(regs[value.0][0], one_val);
        let taken = if on_true {
            cond
        } else {
            builder
                .ins()
                .icmp_imm(cranelift_codegen::ir::condcodes::IntCC::Equal, cond, 0)
        };
        let bad = builder.ins().band(taken, overflow);
        trap_if(builder, bad, fault, FAULT_ARITHMETIC);
        next
    };
    regs[one.0] = vec![one_val];
    regs[dest.0] = vec![next];
    let mut args = Vec::new();
    for op in phis {
        let Op::Phi { sources, .. } = op else { break };
        let source = |block| sources.iter().find(|(b, _)| *b == block).unwrap().1;
        for (&a, &b) in regs[source(yes).0].iter().zip(&regs[source(no).0]) {
            args.push(if a == b {
                a
            } else {
                builder.ins().select(cond, a, b)
            });
        }
    }
    Some((join, args))
}
