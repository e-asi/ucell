use std::collections::HashSet;

use super::ops::trap_if;
use super::FAULT_ARITHMETIC;
use cranelift_codegen::ir::{types, Block, InstBuilder, Value as ClifVal};
use cranelift_frontend::FunctionBuilder;
use celc_mir::nested::{defined_register_iter, Binary, Block as MirBlock, Exit, Function, Op, Reg};
use celc_mir::sum_layout::{Value, ValueShape};

/// With lo < hi on the only incoming edge, hi - lo fits and so does
/// lo + (hi - lo) / 2. The midpoint is below hi, so its increment fits too.
pub(super) fn checked_midpoint_ops(f: &Function, predecessors: &[usize]) -> HashSet<Reg> {
    let mut safe = HashSet::new();
    let has_div = f.blocks.iter().flat_map(|block| &block.operations).any(|op|
        matches!(op, Op::Binary { op: Binary::Divide, .. }));
    let has_sub = f.blocks.iter().flat_map(|block| &block.operations).any(|op|
        matches!(op, Op::Binary { op: Binary::Subtract, .. }));
    if !has_div && !has_sub {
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
        // Also prove `x - 1` cannot underflow on the true edge of `x > 0` (or `0 < x`).
        if let Some((_, Op::Binary { op: cmp_op, left: cl, right: cr, .. })) = definitions[condition.0] {
            let nonzero = match cmp_op {
                Binary::Greater if f.kinds[cl.0] == ValueShape::U64
                    && matches!(definitions[cr.0], Some((_, Op::Const { value: Value::U64(0), .. }))) => Some(*cl),
                Binary::Less if f.kinds[cr.0] == ValueShape::U64
                    && matches!(definitions[cl.0], Some((_, Op::Const { value: Value::U64(0), .. }))) => Some(*cr),
                _ => None,
            };
            if let Some(x) = nonzero {
                for op in &f.blocks[yes.0].operations {
                    if let Op::Binary { dest, op: Binary::Subtract, left, right } = op {
                        if *left == x && matches!(definitions[right.0], Some((_, Op::Const { value: Value::U64(1), .. }))) {
                            safe.insert(*dest);
                        }
                    }
                }
            }
        }
        if !has_div { continue; }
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

/// O(1) open-addressing hash table mapping sparse 64-bit integer keys to
/// compact dense arm indices `0..targets.len()` (or `default_idx` on miss)
/// for Cranelift `br_table` lowering of large dynamic `case`/multi-clause BSTs.
pub(super) struct DispatchTable {
    mask: u64,
    default_idx: u32,
    slots: Vec<(u64, u32)>,
}

impl DispatchTable {
    pub(super) fn new(entries: &[(u64, u32)], default_idx: u32) -> Box<Self> {
        let cap = (entries.len().saturating_mul(2).max(16)).next_power_of_two();
        let mask = (cap - 1) as u64;
        let mut slots = vec![(0u64, u32::MAX); cap];
        for &(key, idx) in entries {
            let mut pos = (Self::hash(key) & mask) as usize;
            while slots[pos].1 != u32::MAX {
                pos = (pos + 1) & (mask as usize);
            }
            slots[pos] = (key, idx);
        }
        Box::new(Self { mask, default_idx, slots })
    }

    #[inline(always)]
    fn hash(key: u64) -> u64 {
        let h = key.wrapping_mul(0x9E37_79B9_7F4A_7C15);
        h ^ (h >> 32)
    }

    #[inline(always)]
    fn lookup(&self, key: u64) -> u32 {
        let mask = self.mask as usize;
        let mut pos = (Self::hash(key) as usize) & mask;
        let slots = self.slots.as_slice();
        loop {
            let (k, v) = unsafe { *slots.get_unchecked(pos) };
            if v == u32::MAX {
                return self.default_idx;
            }
            if k == key {
                return v;
            }
            pos = (pos + 1) & mask;
        }
    }
}

pub(super) extern "C" fn jit_dispatch_lookup(table: *const DispatchTable, key: u64) -> u32 {
    unsafe { (*table).lookup(key) }
}

pub(super) struct IntDispatchPlan {
    /// Number of leading ops in the root block to keep before emitting the dispatch lookup.
    pub(super) keep_ops: usize,
    pub(super) scrutinee: Reg,
    pub(super) entries: Vec<(u64, MirBlock)>,
    pub(super) default_block: MirBlock,

}

fn const_scalar_u64(op: &Op) -> Option<(Reg, u64)> {
    match op {
        Op::Const { dest, value: Value::I64(v) } => Some((*dest, *v as u64)),
        Op::Const { dest, value: Value::U64(v) } => Some((*dest, *v)),
        _ => None,
    }
}

/// Detect large integer BSTs emitted by `celc_mir::nested::emit_int_bst` so
/// Cranelift can lower the entire comparison tree into a single O(1) hash lookup
/// plus a flat `br_table` jump table instead of `O(N)` comparison blocks.
pub(super) fn detect_int_dispatch_tables(
    func: &Function,
    predecessors: &[usize],
    block_phis: &[Vec<(Reg, Vec<(MirBlock, Reg)>)>],
    copies: &std::collections::HashMap<(usize, usize), HashSet<Reg>>,
    costs: &[u64],
) -> (std::collections::HashMap<usize, IntDispatchPlan>, Vec<bool>) {
    let mut plans = std::collections::HashMap::new();
    let mut skipped = vec![false; func.blocks.len()];
    if func.blocks.len() < 64 {
        return (plans, skipped);
    }

    // Helper: parse a root or interior BST node.
    // Returns Some((keep_ops, scrutinee, pivot_key, kind)) where kind is:
    //   0 => pivot split (Less -> left_block, ge_block has Equal -> pivot_target / right_block)
    //   1 => leaf equality (Equal -> target / fallback)
    fn parse_node(
        func: &Function,
        b_idx: usize,
        allow_prefix: bool,
        expected_scrutinee: Option<Reg>,
    ) -> Option<(usize, Reg, u64, bool, MirBlock, MirBlock, Option<(usize, MirBlock, MirBlock)>)> {
        let blk = &func.blocks[b_idx];
        let Some(Exit::Branch { condition, yes, no }) = blk.exit else { return None; };
        let ops = &blk.operations;
        if ops.len() < 2 {
            return None;
        }
        let n = ops.len();
        if !allow_prefix && n != 2 {
            return None;
        }
        let (probe_reg, key) = const_scalar_u64(&ops[n - 2])?;
        match &ops[n - 1] {
            Op::Binary { dest, op: Binary::Less, left, right } if *dest == condition && *right == probe_reg => {
                if let Some(exp) = expected_scrutinee {
                    if *left != exp { return None; }
                }
                if !matches!(func.kinds[left.0], ValueShape::I64 | ValueShape::U64) {
                    return None;
                }
                let ge = &func.blocks[no.0];
                if ge.operations.len() != 1 { return None; }
                let Op::Equal { dest: eq_dest, left: eq_l, right: eq_r } = &ge.operations[0] else { return None; };
                if *eq_l != *left || *eq_r != probe_reg { return None; }
                let Some(Exit::Branch { condition: ge_cond, yes: pivot_target, no: right_block }) = ge.exit else { return None; };
                if *eq_dest != ge_cond { return None; }
                Some((n - 2, *left, key, true, yes, no, Some((no.0, pivot_target, right_block))))
            }
            Op::Equal { dest, left, right } if *dest == condition && *right == probe_reg => {
                if let Some(exp) = expected_scrutinee {
                    if *left != exp { return None; }
                }
                if !matches!(func.kinds[left.0], ValueShape::I64 | ValueShape::U64) {
                    return None;
                }
                Some((n - 2, *left, key, false, yes, no, None))
            }
            _ => None,
        }
    }

    for root_idx in 0..func.blocks.len() {
        if skipped[root_idx] {
            continue;
        }
        let Some((keep_ops, scrutinee, _, is_split, _, _, _)) = parse_node(func, root_idx, true, None) else {
            continue;
        };
        if !is_split {
            continue;
        }
        let mut stack: Vec<(usize, bool)> = vec![(root_idx, true)];
        let mut entries: Vec<(u64, MirBlock)> = Vec::new();
        let mut interior: Vec<usize> = Vec::new();
        let mut default_block: Option<MirBlock> = None;
        let mut valid = true;

        while let Some((b, is_root)) = stack.pop() {
            if !is_root {
                if predecessors[b] != 1 || !block_phis[b].is_empty() || costs[b] != 0 {
                    valid = false;
                    break;
                }
            }
            let Some((_, _, key, split, yes, no, ge_info)) = parse_node(func, b, is_root, Some(scrutinee)) else {
                // Could be a bare Jump(default_block)
                if !is_root && func.blocks[b].operations.is_empty() {
                    if let Some(Exit::Jump(def)) = func.blocks[b].exit {
                        if default_block.is_some_and(|d| d != def) {
                            valid = false;
                            break;
                        }
                        default_block = Some(def);
                        interior.push(b);
                        continue;
                    }
                }
                valid = false;
                break;
            };
            if !is_root {
                interior.push(b);
            }
            if split {
                let (ge_idx, pivot_target, right_block) = ge_info.unwrap();
                if predecessors[ge_idx] != 1 || !block_phis[ge_idx].is_empty() || costs[ge_idx] != 0 {
                    valid = false;
                    break;
                }
                if !block_phis[pivot_target.0].is_empty() || copies.contains_key(&(ge_idx, pivot_target.0)) {
                    valid = false;
                    break;
                }
                interior.push(ge_idx);
                entries.push((key, pivot_target));
                stack.push((right_block.0, false));
                stack.push((yes.0, false));
            } else {
                // Leaf equality: yes = target, no = either check1 (next equality node) or default_block
                if !block_phis[yes.0].is_empty() || copies.contains_key(&(b, yes.0)) {
                    valid = false;
                    break;
                }
                entries.push((key, yes));
                // Check if `no` is a 1-key leaf equality node (the `[(k0, t0), (k1, t1)]` pattern)
                if predecessors[no.0] == 1 && block_phis[no.0].is_empty() && costs[no.0] == 0 {
                    if let Some((_, _, k1, false, t1, def1, None)) = parse_node(func, no.0, false, Some(scrutinee)) {
                        if !block_phis[t1.0].is_empty() || copies.contains_key(&(no.0, t1.0)) {
                            valid = false;
                            break;
                        }
                        interior.push(no.0);
                        entries.push((k1, t1));
                        if default_block.is_some_and(|d| d != def1) {
                            valid = false;
                            break;
                        }
                        default_block = Some(def1);
                        continue;
                    }
                }
                if default_block.is_some_and(|d| d != no) {
                    valid = false;
                    break;
                }
                default_block = Some(no);
            }
        }

        if !valid || entries.len() < 32 {
            continue;
        }
        let Some(def) = default_block else { continue; };
        if !block_phis[def.0].is_empty() {
            continue;
        }
        // Check no duplicate keys
        let mut seen = HashSet::with_capacity(entries.len());
        if !entries.iter().all(|(k, _)| seen.insert(*k)) {
            continue;
        }
        for &b in &interior {
            skipped[b] = true;
        }
        plans.insert(root_idx, IntDispatchPlan {
            keep_ops,
            scrutinee,
            entries,
            default_block: def,

        });
    }

    (plans, skipped)
}
