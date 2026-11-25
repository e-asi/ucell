use super::ops::trap_if;
use super::FAULT_ARITHMETIC;
use cranelift_codegen::ir::{types, Block, InstBuilder, Value as ClifVal};
use cranelift_frontend::FunctionBuilder;
use ucellc_mir::nested::{Binary, Block as MirBlock, Exit, Function, Op};
use ucellc_mir::sum_layout::{Value, ValueShape};

// If-convert a pair of scalar Phi updates where just one arm increments
// a bound. Speculative overflow is a fault only when that arm was taken.
pub(super) fn select_increment(
    f: &Function,
    yes: MirBlock,
    no: MirBlock,
    predecessors: &[usize],
    safepoints: &[bool],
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
