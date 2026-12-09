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

/// When a single-predecessor block `yes` is entered only on `cl < cr` for `i64`/`u64`,
/// `cl <= MAX - 1` throughout the region dominated by `yes`, so `cl + 1` cannot overflow.
pub(super) fn checked_induction_ops(f: &Function, predecessors: &[usize]) -> HashSet<Reg> {
    let mut safe = HashSet::new();
    let has_add = f.blocks.iter().flat_map(|block| &block.operations).any(|op|
        matches!(op, Op::Binary { op: Binary::Add, .. }));
    if !has_add {
        return safe;
    }
    let mut definitions = vec![None; f.kinds.len()];
    for (block, body) in f.blocks.iter().enumerate() {
        for op in &body.operations {
            for register in defined_register_iter(op) {
                definitions[register.0] = Some((block, op));
            }
        }
    }
    let mut preds: Vec<Vec<usize>> = vec![Vec::new(); f.blocks.len()];
    for (bi, blk) in f.blocks.iter().enumerate() {
        match blk.exit {
            Some(Exit::Jump(t)) => preds[t.0].push(bi),
            Some(Exit::Branch { yes: y, no: n, .. }) => {
                preds[y.0].push(bi);
                preds[n.0].push(bi);
            }
            _ => {}
        }
    }
    for block in &f.blocks {
        let Some(Exit::Branch { condition, yes, .. }) = block.exit else { continue; };
        if yes.0 == 0 || predecessors[yes.0] != 1 {
            continue;
        }
        let Some((_, Op::Binary { op: Binary::Less, left: cl, .. })) = definitions[condition.0] else {
            continue;
        };
        if !matches!(f.kinds[cl.0], ValueShape::I64 | ValueShape::U64) {
            continue;
        }
        let is_one = |r: Reg| match (&f.kinds[cl.0], definitions[r.0]) {
            (ValueShape::I64, Some((_, Op::Const { value: Value::I64(1), .. }))) => true,
            (ValueShape::U64, Some((_, Op::Const { value: Value::U64(1), .. }))) => true,
            _ => false,
        };
        let mut dom = vec![false; f.blocks.len()];
        dom[yes.0] = true;
        loop {
            let mut changed = false;
            for bi in 0..f.blocks.len() {
                if dom[bi] || preds[bi].is_empty() { continue; }
                if preds[bi].iter().all(|&p| dom[p]) {
                    dom[bi] = true;
                    changed = true;
                }
            }
            if !changed { break; }
        }
        for (bi, &in_dom) in dom.iter().enumerate() {
            if !in_dom { continue; }
            for op in &f.blocks[bi].operations {
                if let Op::Binary { dest, op: Binary::Add, left, right } = op {
                    if (*left == *cl && is_one(*right)) || (*right == *cl && is_one(*left)) {
                        safe.insert(*dest);
                    }
                }
            }
        }
    }
    safe
}

/// Sound `[min, max]` interval analysis for `u64` registers.
/// Proves `Add`, `Subtract`, `Multiply` cannot overflow/underflow,
/// `ShiftLeft`/`ShiftRight` shift amount is `< 64`, and non-constant
/// `Divide`/`Remainder` cannot divide by zero.
pub(super) struct U64RangeInfo {
    pub regs: Vec<Option<(u64, u64)>>,
    pub record_fields: std::collections::HashMap<(Reg, usize), (u64, u64)>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SumPayloadRange {
    Unset,
    Empty,
    Range(u64, u64),
    Unknown,
}

impl SumPayloadRange {
    #[inline]
    fn join(self, other: Self) -> Self {
        match (self, other) {
            (Self::Unknown, _) | (_, Self::Unknown) => Self::Unknown,
            (Self::Unset, x) | (x, Self::Unset) => x,
            (Self::Empty, x) | (x, Self::Empty) => x,
            (Self::Range(a0, a1), Self::Range(b0, b1)) => Self::Range(a0.min(b0), a1.max(b1)),
        }
    }
}

fn is_u64_sum_shape(shape: &ValueShape) -> bool {
    matches!(shape, ValueShape::Result(_, _) | ValueShape::Option(_))
}

fn scalar_leaf_return_range(f: &Function) -> Option<(u64, u64)> {
    let [blk] = f.blocks.as_slice() else { return None };
    let Some(Exit::Return(ret)) = blk.exit else { return None };
    if f.kinds.get(ret.0) != Some(&ValueShape::U64) {
        return None;
    }
    if blk.operations.iter().any(|op| matches!(op, Op::Call { .. } | Op::CallUnit { .. })) {
        return None;
    }
    let (_, info) = checked_u64_range_ops_with_args(f, None, None, None);
    info.regs.get(ret.0).copied().flatten()
}

fn sum_leaf_return_range(f: &Function) -> Option<(u64, u64)> {
    if f.blocks.is_empty() || f.blocks.len() > 8 {
        return None;
    }
    if !f.signature.result.as_ref().is_some_and(is_u64_sum_shape) {
        return None;
    }
    for (bi, blk) in f.blocks.iter().enumerate() {
        if blk.operations.iter().any(|op| matches!(op, Op::Call { .. } | Op::CallUnit { .. })) {
            return None;
        }
        match blk.exit {
            Some(Exit::Jump(t)) if t.0 > bi => {}
            Some(Exit::Branch { yes, no, .. }) if yes.0 > bi && no.0 > bi => {}
            Some(Exit::Return(_)) => {}
            _ => return None,
        }
    }
    let (_, _, sum_ranges) = checked_u64_range_ops_inner(f, None, None, None);
    let mut joined = SumPayloadRange::Unset;
    let mut saw_ret = false;
    for blk in &f.blocks {
        if let Some(Exit::Return(ret)) = blk.exit {
            saw_ret = true;
            let sr = sum_ranges.get(ret.0).copied().unwrap_or(SumPayloadRange::Unknown);
            if sr == SumPayloadRange::Unset || sr == SumPayloadRange::Unknown {
                return None;
            }
            joined = joined.join(sr);
        }
    }
    if !saw_ret {
        return None;
    }
    match joined {
        SumPayloadRange::Range(lo, hi) => Some((lo, hi)),
        _ => None,
    }
}

pub(super) fn checked_u64_range_ops(
    f: &Function,
    functions: &std::collections::HashMap<&str, &Function>,
) -> (HashSet<Reg>, U64RangeInfo) {
    checked_u64_range_ops_with_args(f, None, None, Some(functions))
}

pub(super) fn checked_u64_range_ops_with_args(
    f: &Function,
    param_ranges: Option<&[Option<(u64, u64)>]>,
    param_field_ranges: Option<&std::collections::HashMap<(usize, usize), (u64, u64)>>,
    functions: Option<&std::collections::HashMap<&str, &Function>>,
) -> (HashSet<Reg>, U64RangeInfo) {
    let (safe, info, _) = checked_u64_range_ops_inner(f, param_ranges, param_field_ranges, functions);
    (safe, info)
}

fn find_pure_local_u64_vecs(f: &Function) -> Vec<Option<usize>> {
    let n = f.kinds.len();
    let mut alias_root: Vec<Option<usize>> = vec![None; n];
    let mut roots: Vec<usize> = Vec::new();
    for blk in &f.blocks {
        for op in &blk.operations {
            if let Op::VecNew { dest, .. } = op {
                if matches!(&f.kinds[dest.0], ValueShape::Vector(elem) if **elem == ValueShape::U64) {
                    alias_root[dest.0] = Some(dest.0);
                    roots.push(dest.0);
                }
            }
        }
    }
    if roots.is_empty() {
        return alias_root;
    }
    let mut invalid: HashSet<usize> = HashSet::new();
    let mut changed = true;
    while changed {
        changed = false;
        for blk in &f.blocks {
            for op in &blk.operations {
                match op {
                    Op::VecPush { dest, source, .. } => {
                        if let Some(r) = alias_root[source.0] {
                            if alias_root[dest.0] != Some(r) {
                                alias_root[dest.0] = Some(r);
                                changed = true;
                            }
                        }
                    }
                    Op::Clone { dest, source } => {
                        if let Some(r) = alias_root[source.0] {
                            if alias_root[dest.0] != Some(r) {
                                alias_root[dest.0] = Some(r);
                                changed = true;
                            }
                        }
                    }
                    Op::Phi { dest, sources } => {
                        let mut found: Option<usize> = None;
                        let mut all_same = !sources.is_empty();
                        for &(_, s) in sources {
                            match (found, alias_root[s.0]) {
                                (None, Some(r)) => found = Some(r),
                                (Some(r0), Some(r1)) if r0 == r1 => {}
                                _ => { all_same = false; }
                            }
                        }
                        if let Some(r) = found {
                            if all_same {
                                if alias_root[dest.0] != Some(r) {
                                    alias_root[dest.0] = Some(r);
                                    changed = true;
                                }
                            } else {
                                invalid.insert(r);
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    for blk in &f.blocks {
        for op in &blk.operations {
            match op {
                Op::VecNew { .. }
                | Op::VecPush { .. }
                | Op::Clone { .. }
                | Op::Phi { .. }
                | Op::Len { .. }
                | Op::Index { .. } => {}
                _ => {
                    for r in celc_mir::nested::operand_iter(op) {
                        if let Some(root) = alias_root[r.0] {
                            invalid.insert(root);
                        }
                    }
                }
            }
        }
        match &blk.exit {
            Some(Exit::Return(r)) => {
                if let Some(root) = alias_root[r.0] { invalid.insert(root); }
            }
            Some(Exit::ReturnCaptured { reply, values }) => {
                for r in reply.iter().chain(values.iter()) {
                    if let Some(root) = alias_root[r.0] { invalid.insert(root); }
                }
            }
            _ => {}
        }
    }
    if !invalid.is_empty() {
        for slot in &mut alias_root {
            if let Some(r) = *slot {
                if invalid.contains(&r) {
                    *slot = None;
                }
            }
        }
    }
    alias_root
}

fn checked_u64_range_ops_inner(
    f: &Function,
    param_ranges: Option<&[Option<(u64, u64)>]>,
    param_field_ranges: Option<&std::collections::HashMap<(usize, usize), (u64, u64)>>,
    functions: Option<&std::collections::HashMap<&str, &Function>>,
) -> (HashSet<Reg>, U64RangeInfo, Vec<SumPayloadRange>) {
    use celc_parser::bitwise::Bitwise;

    let mut safe = HashSet::new();
    let n = f.kinds.len();
    let has_interest = f.blocks.iter().flat_map(|b| &b.operations).any(|op| {
        matches!(
            op,
            Op::Binary {
                dest,
                op: Binary::Add
                    | Binary::Subtract
                    | Binary::Multiply
                    | Binary::Divide
                    | Binary::Remainder
                    | Binary::Bits(Bitwise::Left | Bitwise::Right),
                ..
            } if f.kinds[dest.0] == ValueShape::U64
        ) || matches!(op, Op::Call { .. } | Op::Make { .. })
    });
    if !has_interest {
        return (
            safe,
            U64RangeInfo { regs: vec![None; n], record_fields: std::collections::HashMap::new() },
            vec![SumPayloadRange::Unknown; n],
        );
    }

    #[inline]
    fn bit_union_max(a: u64, b: u64) -> u64 {
        let m = a | b;
        if m == 0 {
            0
        } else {
            u64::MAX >> m.leading_zeros()
        }
    }

    let vec_alias_root = find_pure_local_u64_vecs(f);
    let mut vec_elem_ranges: std::collections::HashMap<usize, (u64, u64)> = std::collections::HashMap::new();
    let mut record_fields: std::collections::HashMap<(Reg, usize), (u64, u64)> = std::collections::HashMap::new();
    let mut sum_ranges: Vec<SumPayloadRange> = vec![SumPayloadRange::Unknown; n];

    let mut ranges: Vec<Option<(u64, u64)>> = vec![None; n];
    let mut phi_updates: Vec<u8> = vec![0; n];

    if let Some(pfr) = param_field_ranges {
        for (&(param_idx, field_idx), &rng) in pfr {
            if let Some(&param_reg) = f.parameters.get(param_idx) {
                record_fields.insert((param_reg, field_idx), rng);
            }
        }
    }

    let mut handled_sum = vec![false; n];
    for blk in &f.blocks {
        for op in &blk.operations {
            match op {
                Op::Make { dest, .. } | Op::Clone { dest, .. } | Op::Phi { dest, .. }
                    if is_u64_sum_shape(&f.kinds[dest.0]) =>
                {
                    handled_sum[dest.0] = true;
                    sum_ranges[dest.0] = SumPayloadRange::Unset;
                }
                Op::Call { dest, name, .. } if is_u64_sum_shape(&f.kinds[dest.0]) => {
                    if let Some((lo, hi)) = functions
                        .and_then(|fns| fns.get(name.as_str()).copied())
                        .and_then(sum_leaf_return_range)
                    {
                        handled_sum[dest.0] = true;
                        sum_ranges[dest.0] = SumPayloadRange::Range(lo, hi);
                    }
                }
                _ => {}
            }
        }
    }

    // Parameters and any non-handled defining ops start at full u64 range
    // (or caller-provided bounds when analyzing an inlined leaf).
    let mut handled_def = vec![false; n];
    for blk in &f.blocks {
        for op in &blk.operations {
            match op {
                Op::Const { dest, value: Value::U64(_) }
                | Op::Clone { dest, .. }
                | Op::Phi { dest, .. }
                | Op::Binary { dest, .. }
                | Op::Len { dest, .. }
                    if f.kinds[dest.0] == ValueShape::U64 =>
                {
                    handled_def[dest.0] = true;
                }
                Op::Field { dest, .. } if f.kinds[dest.0] == ValueShape::U64 => {
                    handled_def[dest.0] = true;
                }
                Op::Extract { dest, source, .. }
                    if f.kinds[dest.0] == ValueShape::U64 && handled_sum[source.0] =>
                {
                    handled_def[dest.0] = true;
                }
                Op::Index { dest, source, .. }
                    if f.kinds[dest.0] == ValueShape::U64
                        && (f.kinds[source.0] == ValueShape::Binary || vec_alias_root[source.0].is_some()) =>
                {
                    handled_def[dest.0] = true;
                }
                Op::Call { dest, name, .. } if f.kinds[dest.0] == ValueShape::U64 => {
                    if let Some(r) = functions
                        .and_then(|fns| fns.get(name.as_str()).copied())
                        .and_then(scalar_leaf_return_range)
                    {
                        handled_def[dest.0] = true;
                        ranges[dest.0] = Some(r);
                    } else {
                        ranges[dest.0] = Some((0, u64::MAX));
                    }
                }
                _ => {
                    for r in defined_register_iter(op) {
                        if f.kinds[r.0] == ValueShape::U64 {
                            ranges[r.0] = Some((0, u64::MAX));
                        }
                    }
                }
            }
        }
    }
    for (r, shape) in f.kinds.iter().enumerate() {
        if *shape == ValueShape::U64 && !handled_def[r] {
            ranges[r] = Some((0, u64::MAX));
        }
    }
    if let Some(pr) = param_ranges {
        for (i, &param) in f.parameters.iter().enumerate() {
            if f.kinds[param.0] == ValueShape::U64 {
                if let Some(r) = pr.get(i).copied().flatten() {
                    ranges[param.0] = Some(r);
                }
            }
        }
    }

    let mut converged = false;
    for _iter in 0..16 {
        let mut changed = false;
        for blk in &f.blocks {
            for op in &blk.operations {
                match op {
                    Op::Const { dest, value: Value::U64(v) }
                        if f.kinds[dest.0] == ValueShape::U64 =>
                    {
                        let next = Some((*v, *v));
                        if ranges[dest.0] != next {
                            ranges[dest.0] = next;
                            changed = true;
                        }
                    }
                    Op::VecPush { source, value, .. } => {
                        if let (Some(root), Some((v_lo, v_hi))) = (vec_alias_root[source.0], ranges[value.0]) {
                            let next = match vec_elem_ranges.get(&root).copied() {
                                None => (v_lo, v_hi),
                                Some((o_lo, o_hi)) => (o_lo.min(v_lo), o_hi.max(v_hi)),
                            };
                            if vec_elem_ranges.get(&root).copied() != Some(next) {
                                vec_elem_ranges.insert(root, next);
                                changed = true;
                            }
                        }
                    }
                    Op::Record { dest, fields } => {
                        for (fi, &f_reg) in fields.iter().enumerate() {
                            if f.kinds[f_reg.0] == ValueShape::U64 {
                                if let Some(r) = ranges[f_reg.0] {
                                    if record_fields.get(&(*dest, fi)).copied() != Some(r) {
                                        record_fields.insert((*dest, fi), r);
                                        changed = true;
                                    }
                                }
                            }
                        }
                    }
                    Op::Field { dest, source, index } if f.kinds[dest.0] == ValueShape::U64 => {
                        let next = record_fields.get(&(*source, *index)).copied().or(Some((0, u64::MAX)));
                        if ranges[dest.0] != next {
                            ranges[dest.0] = next;
                            changed = true;
                        }
                    }
                    Op::Make { dest, payload, .. } if handled_sum[dest.0] => {
                        let next = match payload {
                            None => SumPayloadRange::Empty,
                            Some(p) if f.kinds[p.0] == ValueShape::U64 => match ranges[p.0] {
                                Some((lo, hi)) => SumPayloadRange::Range(lo, hi),
                                None => SumPayloadRange::Unset,
                            },
                            Some(_) => SumPayloadRange::Unknown,
                        };
                        if sum_ranges[dest.0] != next {
                            sum_ranges[dest.0] = next;
                            changed = true;
                        }
                    }
                    Op::Extract { dest, source, .. }
                        if f.kinds[dest.0] == ValueShape::U64 && handled_sum[source.0] =>
                    {
                        let next = match sum_ranges[source.0] {
                            SumPayloadRange::Range(lo, hi) => Some((lo, hi)),
                            SumPayloadRange::Unknown => Some((0, u64::MAX)),
                            SumPayloadRange::Unset | SumPayloadRange::Empty => None,
                        };
                        if ranges[dest.0] != next {
                            ranges[dest.0] = next;
                            changed = true;
                        }
                    }
                    Op::Index { dest, source, .. }
                        if f.kinds[dest.0] == ValueShape::U64
                            && f.kinds[source.0] == ValueShape::Binary =>
                    {
                        let next = Some((0, 255));
                        if ranges[dest.0] != next {
                            ranges[dest.0] = next;
                            changed = true;
                        }
                    }
                    Op::Index { dest, source, .. }
                        if f.kinds[dest.0] == ValueShape::U64
                            && vec_alias_root[source.0].is_some() =>
                    {
                        let root = vec_alias_root[source.0].unwrap();
                        let next = vec_elem_ranges.get(&root).copied();
                        if ranges[dest.0] != next {
                            ranges[dest.0] = next;
                            changed = true;
                        }
                    }
                    Op::Len { dest, .. } if f.kinds[dest.0] == ValueShape::U64 => {
                        let next = Some((0, 1u64 << 48));
                        if ranges[dest.0] != next {
                            ranges[dest.0] = next;
                            changed = true;
                        }
                    }
                    Op::Clone { dest, source } => {
                        if f.kinds[dest.0] == ValueShape::U64 && f.kinds[source.0] == ValueShape::U64 {
                            let next = ranges[source.0];
                            if ranges[dest.0] != next {
                                ranges[dest.0] = next;
                                changed = true;
                            }
                        } else if handled_sum[dest.0] {
                            let next = sum_ranges[source.0];
                            if sum_ranges[dest.0] != next {
                                sum_ranges[dest.0] = next;
                                changed = true;
                            }
                        } else if let ValueShape::Struct { fields, .. } = &f.kinds[dest.0] {
                            for fi in 0..fields.len() {
                                if let Some(&r) = record_fields.get(&(*source, fi)) {
                                    if record_fields.get(&(*dest, fi)).copied() != Some(r) {
                                        record_fields.insert((*dest, fi), r);
                                        changed = true;
                                    }
                                }
                            }
                        }
                    }
                    Op::Phi { dest, sources } if handled_sum[dest.0] => {
                        let mut joined = SumPayloadRange::Unset;
                        for &(_, src) in sources {
                            joined = joined.join(sum_ranges[src.0]);
                        }
                        if sum_ranges[dest.0] != joined {
                            sum_ranges[dest.0] = joined;
                            changed = true;
                        }
                    }
                    Op::Phi { dest, sources } if f.kinds[dest.0] == ValueShape::U64 => {
                        let mut joined: Option<(u64, u64)> = None;
                        for &(_, src) in sources {
                            if let Some((lo, hi)) = ranges[src.0] {
                                joined = Some(match joined {
                                    None => (lo, hi),
                                    Some((jlo, jhi)) => (jlo.min(lo), jhi.max(hi)),
                                });
                            }
                        }
                        if let Some((mut lo, mut hi)) = joined {
                            if let Some((old_lo, old_hi)) = ranges[dest.0] {
                                if lo < old_lo || hi > old_hi {
                                    if phi_updates[dest.0] >= 2 {
                                        lo = 0;
                                        hi = u64::MAX;
                                    } else {
                                        phi_updates[dest.0] += 1;
                                    }
                                }
                            } else {
                                phi_updates[dest.0] = 1;
                            }
                            let next = Some((lo, hi));
                            if ranges[dest.0] != next {
                                ranges[dest.0] = next;
                                changed = true;
                            }
                        }
                    }
                    Op::Binary { dest, op: bin_op, left, right }
                        if f.kinds[dest.0] == ValueShape::U64 =>
                    {
                        let next = if f.kinds[left.0] == ValueShape::U64
                            && f.kinds[right.0] == ValueShape::U64
                        {
                            match (ranges[left.0], ranges[right.0]) {
                                (Some((l_lo, l_hi)), Some((r_lo, r_hi))) => {
                                    let r = match bin_op {
                                        Binary::Bits(Bitwise::And) => (0, l_hi.min(r_hi)),
                                        Binary::Bits(Bitwise::Or) => {
                                            (l_lo.max(r_lo), bit_union_max(l_hi, r_hi))
                                        }
                                        Binary::Bits(Bitwise::Xor) => (0, bit_union_max(l_hi, r_hi)),
                                        Binary::Bits(Bitwise::Right) => {
                                            if r_hi < 64 {
                                                (l_lo >> r_hi, l_hi >> r_lo)
                                            } else {
                                                (0, l_hi)
                                            }
                                        }
                                        Binary::Bits(Bitwise::Left) => {
                                            if r_hi < 64 && l_hi <= (u64::MAX >> r_hi) {
                                                (l_lo << r_lo, l_hi << r_hi)
                                            } else {
                                                (0, u64::MAX)
                                            }
                                        }
                                        Binary::Add => {
                                            (l_lo.saturating_add(r_lo), l_hi.saturating_add(r_hi))
                                        }
                                        Binary::Subtract => {
                                            (l_lo.saturating_sub(r_hi), l_hi.saturating_sub(r_lo))
                                        }
                                        Binary::Multiply => {
                                            (l_lo.saturating_mul(r_lo), l_hi.saturating_mul(r_hi))
                                        }
                                        Binary::Divide => {
                                            if r_lo > 0 {
                                                (l_lo / r_hi, l_hi / r_lo)
                                            } else if r_hi > 0 {
                                                (l_lo / r_hi, l_hi)
                                            } else {
                                                (0, 0)
                                            }
                                        }
                                        Binary::Remainder => {
                                            if r_hi > 0 {
                                                (0, l_hi.min(r_hi - 1))
                                            } else {
                                                (0, 0)
                                            }
                                        }
                                        _ => (0, u64::MAX),
                                    };
                                    Some(r)
                                }
                                _ => None,
                            }
                        } else {
                            Some((0, u64::MAX))
                        };
                        if ranges[dest.0] != next {
                            ranges[dest.0] = next;
                            changed = true;
                        }
                    }
                    _ => {}
                }
            }
        }
        if !changed {
            converged = true;
            break;
        }
    }
    if !converged {
        return (
            safe,
            U64RangeInfo { regs: vec![None; n], record_fields: std::collections::HashMap::new() },
            vec![SumPayloadRange::Unknown; n],
        );
    }

    for blk in &f.blocks {
        for op in &blk.operations {
            let Op::Binary { dest, op: bin_op, left, right } = op else { continue; };
            if f.kinds[dest.0] != ValueShape::U64
                || f.kinds[left.0] != ValueShape::U64
                || f.kinds[right.0] != ValueShape::U64
            {
                continue;
            }
            let (Some((l_lo, l_hi)), Some((r_lo, r_hi))) = (ranges[left.0], ranges[right.0]) else {
                continue;
            };
            let is_safe = match bin_op {
                Binary::Add => l_hi.checked_add(r_hi).is_some(),
                Binary::Subtract => l_lo >= r_hi,
                Binary::Multiply => l_hi.checked_mul(r_hi).is_some(),
                Binary::Divide | Binary::Remainder => r_lo > 0 && r_lo != r_hi,
                Binary::Bits(Bitwise::Left | Bitwise::Right) => r_hi < 64,
                _ => false,
            };
            if is_safe {
                safe.insert(*dest);
            }
        }
    }
    (safe, U64RangeInfo { regs: ranges, record_fields }, sum_ranges)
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


/// If-convert a small, pure/guarded scalar diamond or branch chain (e.g. `case`
/// literals, `if` chains, guarded comparisons) into branchless `select` (`cmov`).
pub(super) fn select_diamond(
    f: &Function,
    root_idx: usize,
    yes: MirBlock,
    no: MirBlock,
    predecessors: &[usize],
    safepoints: &[bool],
    costs: &[u64],
    block_phis: &[Vec<(Reg, Vec<(MirBlock, Reg)>)>],
    copies: &std::collections::HashMap<(usize, usize), HashSet<Reg>>,
    threaded_targets: &[bool],
    is_split_loop: &dyn Fn(usize) -> bool,
    safe_ops: &HashSet<Reg>,
    const_ints: &mut [Option<u64>],
    builder: &mut FunctionBuilder,
    root_cond: ClifVal,
    regs: &mut [Vec<ClifVal>],
    fault: Block,
) -> Option<(MirBlock, Vec<ClifVal>, Vec<usize>)> {
    use celc_mir::nested::Unary;
    use celc_parser::bitwise::Bitwise;
    use cranelift_codegen::ir::condcodes::{FloatCC, IntCC};

    if yes == no {
        return None;
    }

    let find_join = |start: MirBlock| -> Option<MirBlock> {
        let mut cur = start;
        for _ in 0..16 {
            if predecessors[cur.0] != 1 {
                return Some(cur);
            }
            match f.blocks[cur.0].exit.as_ref()? {
                Exit::Jump(next) => cur = *next,
                Exit::Branch { yes: y, .. } => cur = *y,
                _ => return None,
            }
        }
        None
    };

    let join = find_join(yes).or_else(|| find_join(no))?;
    if join.0 == root_idx || block_phis[join.0].is_empty() || is_split_loop(join.0) {
        return None;
    }

    enum RegionNode {
        Leaf { pred_block: MirBlock },
        Jump { block: usize, next: Box<RegionNode> },
        Branch { block: usize, cond_reg: Reg, yes: Box<RegionNode>, no: Box<RegionNode> },
        SubDiamond {
            block: usize,
            cond_reg: Reg,
            yes: Box<RegionNode>,
            no: Box<RegionNode>,
            sub_join: usize,
            cont: Box<RegionNode>,
        },
    }

    let is_scalar_int = |s: &ValueShape| matches!(s, ValueShape::I64 | ValueShape::U64);
    let is_scalar_cmp = |s: &ValueShape| {
        matches!(s, ValueShape::I64 | ValueShape::U64 | ValueShape::Bool | ValueShape::Narrow(_) | ValueShape::Float(_))
    };

    let op_admissible = |op: &Op, local_consts: &std::collections::HashMap<Reg, u64>| -> bool {
        match op {
            Op::Const { dest, value } => {
                matches!(f.kinds[dest.0], ValueShape::I64 | ValueShape::U64 | ValueShape::Bool)
                    && matches!(value, Value::I64(_) | Value::U64(_) | Value::Bool(_))
            }
            Op::Clone { source, .. } => is_scalar_cmp(&f.kinds[source.0]),
            Op::Equal { left, .. } => is_scalar_cmp(&f.kinds[left.0]),
            Op::Unary { op: u_op, value, .. } => {
                let s = &f.kinds[value.0];
                match u_op {
                    Unary::Not => matches!(s, ValueShape::Bool),
                    Unary::BitNot => is_scalar_int(s),
                    Unary::Neg => matches!(s, ValueShape::Float(_)),
                    _ => false,
                }
            }
            Op::Binary { op: b_op, left, right, .. } => {
                let s = &f.kinds[left.0];
                if is_scalar_int(s) {
                    match b_op {
                        Binary::Bits(Bitwise::And | Bitwise::Or | Bitwise::Xor)
                        | Binary::NotEqual
                        | Binary::Less
                        | Binary::LessEqual
                        | Binary::Greater
                        | Binary::GreaterEqual => true,
                        Binary::Bits(Bitwise::Left | Bitwise::Right) => {
                            let shift = const_ints[right.0].or_else(|| local_consts.get(right).copied());
                            shift.is_some_and(|v| v < 64)
                        }
                        Binary::Add | Binary::Subtract => true,
                        _ => false,
                    }
                } else if matches!(s, ValueShape::Float(_)) {
                    matches!(
                        b_op,
                        Binary::Add
                            | Binary::Subtract
                            | Binary::Multiply
                            | Binary::Divide
                            | Binary::NotEqual
                            | Binary::Less
                            | Binary::LessEqual
                            | Binary::Greater
                            | Binary::GreaterEqual
                    )
                } else {
                    false
                }
            }
            _ => false,
        }
    };

    let mut interior: Vec<usize> = Vec::new();
    let mut seen: HashSet<usize> = HashSet::new();
    let mut local_consts: std::collections::HashMap<Reg, u64> = std::collections::HashMap::new();
    let mut leaf_preds: Vec<MirBlock> = Vec::new();

    #[allow(clippy::too_many_arguments)]
    fn build_node(
        f: &Function,
        join: MirBlock,
        parent_blk: usize,
        target: MirBlock,
        predecessors: &[usize],
        safepoints: &[bool],
        costs: &[u64],
        block_phis: &[Vec<(Reg, Vec<(MirBlock, Reg)>)>],
        copies: &std::collections::HashMap<(usize, usize), HashSet<Reg>>,
        threaded_targets: &[bool],
        is_split_loop: &dyn Fn(usize) -> bool,
        interior: &mut Vec<usize>,
        seen: &mut HashSet<usize>,
        local_consts: &mut std::collections::HashMap<Reg, u64>,
        leaf_preds: &mut Vec<MirBlock>,
        op_admissible: &dyn Fn(&Op, &std::collections::HashMap<Reg, u64>) -> bool,
        is_scalar_cmp: &dyn Fn(&ValueShape) -> bool,
    ) -> Option<RegionNode> {
        if target == join {
            if copies.contains_key(&(parent_blk, join.0)) {
                return None;
            }
            leaf_preds.push(MirBlock(parent_blk));
            return Some(RegionNode::Leaf { pred_block: MirBlock(parent_blk) });
        }
        let b = target.0;
        if interior.len() >= 16
            || !seen.insert(b)
            || predecessors[b] != 1
            || safepoints[b]
            || costs[b] != 0
            || !block_phis[b].is_empty()
            || copies.contains_key(&(parent_blk, b))
            || threaded_targets[b]
            || is_split_loop(b)
        {
            return None;
        }
        let blk = &f.blocks[b];
        if blk.operations.len() > 16 {
            return None;
        }
        for op in &blk.operations {
            if !op_admissible(op, local_consts) {
                return None;
            }
            if let Op::Const { dest, value } = op {
                match value {
                    Value::I64(v) => { local_consts.insert(*dest, *v as u64); }
                    Value::U64(v) => { local_consts.insert(*dest, *v); }
                    Value::Bool(v) => { local_consts.insert(*dest, u64::from(*v)); }
                    _ => {}
                }
            }
        }
        interior.push(b);
        match blk.exit.as_ref()? {
            Exit::Jump(next) => {
                let child = build_node(
                    f, join, b, *next, predecessors, safepoints, costs, block_phis, copies, threaded_targets,
                    is_split_loop, interior, seen, local_consts, leaf_preds, op_admissible, is_scalar_cmp,
                )?;
                Some(RegionNode::Jump { block: b, next: Box::new(child) })
            }
            Exit::Branch { condition, yes, no } => {
                // Check if this branch converges at a private interior sub-join (e.g. nested if/else-if chain).
                let find_sub = |start: MirBlock| -> Option<MirBlock> {
                    let mut cur = start;
                    for _ in 0..16 {
                        if cur == join {
                            return None;
                        }
                        if predecessors[cur.0] != 1 {
                            return Some(cur);
                        }
                        match f.blocks[cur.0].exit.as_ref()? {
                            Exit::Jump(next) => cur = *next,
                            Exit::Branch { yes: y, .. } => cur = *y,
                            _ => return None,
                        }
                    }
                    None
                };
                if let Some(sub_join) = find_sub(*yes).or_else(|| find_sub(*no)) {
                    let sj = sub_join.0;
                    if interior.len() < 16
                        && !seen.contains(&sj)
                        && predecessors[sj] >= 2
                        && !safepoints[sj]
                        && costs[sj] == 0
                        && !threaded_targets[sj]
                        && !is_split_loop(sj)
                        && !block_phis[sj].is_empty()
                    {
                        let mut sub_leaves = Vec::new();
                        let y = build_node(
                            f, sub_join, b, *yes, predecessors, safepoints, costs, block_phis, copies, threaded_targets,
                            is_split_loop, interior, seen, local_consts, &mut sub_leaves, op_admissible, is_scalar_cmp,
                        )?;
                        let n = build_node(
                            f, sub_join, b, *no, predecessors, safepoints, costs, block_phis, copies, threaded_targets,
                            is_split_loop, interior, seen, local_consts, &mut sub_leaves, op_admissible, is_scalar_cmp,
                        )?;
                        if sub_leaves.len() != predecessors[sj] || !seen.insert(sj) {
                            return None;
                        }
                        let sj_blk = &f.blocks[sj];
                        if sj_blk.operations.len() > 16 {
                            return None;
                        }
                        for op in &sj_blk.operations {
                            if let Op::Phi { dest, sources } = op {
                                if !is_scalar_cmp(&f.kinds[dest.0]) {
                                    return None;
                                }
                                for &pred in &sub_leaves {
                                    if !sources.iter().any(|(pb, _)| *pb == pred) {
                                        return None;
                                    }
                                }
                            } else {
                                if !op_admissible(op, local_consts) {
                                    return None;
                                }
                                if let Op::Const { dest, value } = op {
                                    match value {
                                        Value::I64(v) => { local_consts.insert(*dest, *v as u64); }
                                        Value::U64(v) => { local_consts.insert(*dest, *v); }
                                        Value::Bool(v) => { local_consts.insert(*dest, u64::from(*v)); }
                                        _ => {}
                                    }
                                }
                            }
                        }
                        interior.push(sj);
                        let cont = match sj_blk.exit.as_ref()? {
                            Exit::Jump(next) => build_node(
                                f, join, sj, *next, predecessors, safepoints, costs, block_phis, copies, threaded_targets,
                                is_split_loop, interior, seen, local_consts, leaf_preds, op_admissible, is_scalar_cmp,
                            )?,
                            _ => return None,
                        };
                        return Some(RegionNode::SubDiamond {
                            block: b,
                            cond_reg: *condition,
                            yes: Box::new(y),
                            no: Box::new(n),
                            sub_join: sj,
                            cont: Box::new(cont),
                        });
                    }
                }
                let y = build_node(
                    f, join, b, *yes, predecessors, safepoints, costs, block_phis, copies, threaded_targets,
                    is_split_loop, interior, seen, local_consts, leaf_preds, op_admissible, is_scalar_cmp,
                )?;
                let n = build_node(
                    f, join, b, *no, predecessors, safepoints, costs, block_phis, copies, threaded_targets,
                    is_split_loop, interior, seen, local_consts, leaf_preds, op_admissible, is_scalar_cmp,
                )?;
                Some(RegionNode::Branch { block: b, cond_reg: *condition, yes: Box::new(y), no: Box::new(n) })
            }
            _ => None,
        }
    }

    let yes_node = build_node(
        f, join, root_idx, yes, predecessors, safepoints, costs, block_phis, copies, threaded_targets,
        is_split_loop, &mut interior, &mut seen, &mut local_consts, &mut leaf_preds, &op_admissible, &is_scalar_cmp,
    )?;
    let no_node = build_node(
        f, join, root_idx, no, predecessors, safepoints, costs, block_phis, copies, threaded_targets,
        is_split_loop, &mut interior, &mut seen, &mut local_consts, &mut leaf_preds, &op_admissible, &is_scalar_cmp,
    )?;

    if interior.is_empty() {
        return None;
    }

    let join_ops = &f.blocks[join.0].operations;
    for op in join_ops {
        let Op::Phi { dest, sources } = op else { break };
        if !is_scalar_cmp(&f.kinds[dest.0]) {
            return None;
        }
        for &pred in &leaf_preds {
            if !sources.iter().any(|(b, _)| *b == pred) {
                return None;
            }
        }
    }

    fn emit_block_ops(
        f: &Function,
        b: usize,
        taken: ClifVal,
        safe_ops: &HashSet<Reg>,
        const_ints: &mut [Option<u64>],
        builder: &mut FunctionBuilder,
        regs: &mut [Vec<ClifVal>],
        any_ov: &mut Option<ClifVal>,
    ) {
        for op in &f.blocks[b].operations {
            if matches!(op, Op::Phi { .. }) {
                continue;
            }
            match op {
                Op::Const { dest, value } => {
                    let v = match value {
                        Value::I64(x) => { const_ints[dest.0] = Some(*x as u64); builder.ins().iconst(types::I64, *x) }
                        Value::U64(x) => { const_ints[dest.0] = Some(*x); builder.ins().iconst(types::I64, *x as i64) }
                        Value::Bool(x) => { const_ints[dest.0] = Some(u64::from(*x)); builder.ins().iconst(types::I8, i64::from(*x)) }
                        _ => unreachable!(),
                    };
                    regs[dest.0] = vec![v];
                }
                Op::Clone { dest, source } => {
                    regs[dest.0] = regs[source.0].clone();
                }
                Op::Equal { dest, left, right } => {
                    let a = regs[left.0][0];
                    let b = regs[right.0][0];
                    let eq = if matches!(f.kinds[left.0], ValueShape::Float(_)) {
                        builder.ins().fcmp(FloatCC::Equal, a, b)
                    } else {
                        builder.ins().icmp(IntCC::Equal, a, b)
                    };
                    regs[dest.0] = vec![eq];
                }
                Op::Unary { dest, op: u_op, value } => {
                    let v = regs[value.0][0];
                    let out = match u_op {
                        Unary::Not => builder.ins().bxor_imm(v, 1),
                        Unary::BitNot => builder.ins().bnot(v),
                        Unary::Neg => builder.ins().fneg(v),
                        _ => unreachable!(),
                    };
                    regs[dest.0] = vec![out];
                }
                Op::Binary { dest, op: b_op, left, right } => {
                    let a = regs[left.0][0];
                    let b_val = regs[right.0][0];
                    let s = &f.kinds[left.0];
                    let out = if matches!(s, ValueShape::Float(_)) {
                        match b_op {
                            Binary::Add => builder.ins().fadd(a, b_val),
                            Binary::Subtract => builder.ins().fsub(a, b_val),
                            Binary::Multiply => builder.ins().fmul(a, b_val),
                            Binary::Divide => builder.ins().fdiv(a, b_val),
                            Binary::NotEqual => builder.ins().fcmp(FloatCC::NotEqual, a, b_val),
                            Binary::Less => builder.ins().fcmp(FloatCC::LessThan, a, b_val),
                            Binary::LessEqual => builder.ins().fcmp(FloatCC::LessThanOrEqual, a, b_val),
                            Binary::Greater => builder.ins().fcmp(FloatCC::GreaterThan, a, b_val),
                            Binary::GreaterEqual => builder.ins().fcmp(FloatCC::GreaterThanOrEqual, a, b_val),
                            _ => unreachable!(),
                        }
                    } else {
                        let signed = *s == ValueShape::I64;
                        match b_op {
                            Binary::Bits(Bitwise::And) => builder.ins().band(a, b_val),
                            Binary::Bits(Bitwise::Or) => builder.ins().bor(a, b_val),
                            Binary::Bits(Bitwise::Xor) => builder.ins().bxor(a, b_val),
                            Binary::Bits(Bitwise::Left) => builder.ins().ishl(a, b_val),
                            Binary::Bits(Bitwise::Right) => if signed { builder.ins().sshr(a, b_val) } else { builder.ins().ushr(a, b_val) },
                            Binary::NotEqual => builder.ins().icmp(IntCC::NotEqual, a, b_val),
                            Binary::Less => builder.ins().icmp(if signed { IntCC::SignedLessThan } else { IntCC::UnsignedLessThan }, a, b_val),
                            Binary::LessEqual => builder.ins().icmp(if signed { IntCC::SignedLessThanOrEqual } else { IntCC::UnsignedLessThanOrEqual }, a, b_val),
                            Binary::Greater => builder.ins().icmp(if signed { IntCC::SignedGreaterThan } else { IntCC::UnsignedGreaterThan }, a, b_val),
                            Binary::GreaterEqual => builder.ins().icmp(if signed { IntCC::SignedGreaterThanOrEqual } else { IntCC::UnsignedGreaterThanOrEqual }, a, b_val),
                            Binary::Add => {
                                if safe_ops.contains(dest) {
                                    builder.ins().iadd(a, b_val)
                                } else {
                                    let (res, ov) = if signed {
                                        builder.ins().sadd_overflow(a, b_val)
                                    } else {
                                        builder.ins().uadd_overflow(a, b_val)
                                    };
                                    let bad = builder.ins().band(taken, ov);
                                    *any_ov = Some(match *any_ov {
                                        Some(prev) => builder.ins().bor(prev, bad),
                                        None => bad,
                                    });
                                    res
                                }
                            }
                            Binary::Subtract => {
                                if safe_ops.contains(dest) {
                                    builder.ins().isub(a, b_val)
                                } else {
                                    let (res, ov) = if signed {
                                        builder.ins().ssub_overflow(a, b_val)
                                    } else {
                                        builder.ins().usub_overflow(a, b_val)
                                    };
                                    let bad = builder.ins().band(taken, ov);
                                    *any_ov = Some(match *any_ov {
                                        Some(prev) => builder.ins().bor(prev, bad),
                                        None => bad,
                                    });
                                    res
                                }
                            }
                            _ => unreachable!(),
                        }
                    };
                    regs[dest.0] = vec![out];
                }
                _ => unreachable!(),
            }
        }
    }

    fn eval_phi(
        node: &RegionNode,
        sources: &[(MirBlock, Reg)],
        builder: &mut FunctionBuilder,
        regs: &[Vec<ClifVal>],
    ) -> ClifVal {
        match node {
            RegionNode::Leaf { pred_block } => {
                let r = sources.iter().find(|(b, _)| *b == *pred_block).unwrap().1;
                regs[r.0][0]
            }
            RegionNode::Jump { next, .. } => eval_phi(next, sources, builder, regs),
            RegionNode::Branch { cond_reg, yes, no, .. } => {
                let vy = eval_phi(yes, sources, builder, regs);
                let vn = eval_phi(no, sources, builder, regs);
                if vy == vn {
                    vy
                } else {
                    let c = regs[cond_reg.0][0];
                    builder.ins().select(c, vy, vn)
                }
            }
            RegionNode::SubDiamond { cont, .. } => eval_phi(cont, sources, builder, regs),
        }
    }

    fn emit_region(
        f: &Function,
        node: &RegionNode,
        taken: ClifVal,
        safe_ops: &HashSet<Reg>,
        const_ints: &mut [Option<u64>],
        builder: &mut FunctionBuilder,
        regs: &mut [Vec<ClifVal>],
        any_ov: &mut Option<ClifVal>,
    ) {
        match node {
            RegionNode::Leaf { .. } => {}
            RegionNode::Jump { block, next } => {
                emit_block_ops(f, *block, taken, safe_ops, const_ints, builder, regs, any_ov);
                emit_region(f, next, taken, safe_ops, const_ints, builder, regs, any_ov);
            }
            RegionNode::Branch { block, cond_reg, yes, no } => {
                emit_block_ops(f, *block, taken, safe_ops, const_ints, builder, regs, any_ov);
                let c = regs[cond_reg.0][0];
                let taken_yes = builder.ins().band(taken, c);
                let not_c = builder.ins().bxor_imm(c, 1);
                let taken_no = builder.ins().band(taken, not_c);
                emit_region(f, yes, taken_yes, safe_ops, const_ints, builder, regs, any_ov);
                emit_region(f, no, taken_no, safe_ops, const_ints, builder, regs, any_ov);
            }
            RegionNode::SubDiamond { block, cond_reg, yes, no, sub_join, cont } => {
                emit_block_ops(f, *block, taken, safe_ops, const_ints, builder, regs, any_ov);
                let c = regs[cond_reg.0][0];
                let taken_yes = builder.ins().band(taken, c);
                let not_c = builder.ins().bxor_imm(c, 1);
                let taken_no = builder.ins().band(taken, not_c);
                emit_region(f, yes, taken_yes, safe_ops, const_ints, builder, regs, any_ov);
                emit_region(f, no, taken_no, safe_ops, const_ints, builder, regs, any_ov);
                for op in &f.blocks[*sub_join].operations {
                    let Op::Phi { dest, sources } = op else { break };
                    let vy = eval_phi(yes, sources, builder, regs);
                    let vn = eval_phi(no, sources, builder, regs);
                    regs[dest.0] = vec![if vy == vn {
                        vy
                    } else {
                        builder.ins().select(c, vy, vn)
                    }];
                }
                emit_block_ops(f, *sub_join, taken, safe_ops, const_ints, builder, regs, any_ov);
                emit_region(f, cont, taken, safe_ops, const_ints, builder, regs, any_ov);
            }
        }
    }

    let taken_yes = root_cond;
    let taken_no = builder.ins().bxor_imm(root_cond, 1);
    let mut any_ov: Option<ClifVal> = None;
    emit_region(f, &yes_node, taken_yes, safe_ops, const_ints, builder, regs, &mut any_ov);
    emit_region(f, &no_node, taken_no, safe_ops, const_ints, builder, regs, &mut any_ov);
    if let Some(bad) = any_ov {
        trap_if(builder, bad, fault, FAULT_ARITHMETIC);
    }

    let mut args = Vec::new();
    for op in join_ops {
        let Op::Phi { sources, .. } = op else { break };
        let vy = eval_phi(&yes_node, sources, builder, regs);
        let vn = eval_phi(&no_node, sources, builder, regs);
        args.push(if vy == vn {
            vy
        } else {
            builder.ins().select(root_cond, vy, vn)
        });
    }

    Some((join, args, interior))
}

/// O(1) open-addressing hash table mapping sparse 64-bit integer keys to
/// compact dense arm indices `0..targets.len()` (or `default_idx` on miss)
/// for Cranelift `br_table` lowering of large dynamic `case`/multi-clause BSTs.
pub(super) const MAX_PARAM_SLOTS: usize = 4;

pub(super) struct DispatchTable {
    mask: u64,
    default_idx: u32,
    slots: Vec<(u64, u32)>,
    params: Vec<[u64; MAX_PARAM_SLOTS]>,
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
        Box::new(Self { mask, default_idx, slots, params: Vec::new() })
    }

    pub(super) fn new_param(entries: &[(u64, [u64; MAX_PARAM_SLOTS])]) -> Box<Self> {
        let cap = (entries.len().saturating_mul(2).max(16)).next_power_of_two();
        let mask = (cap - 1) as u64;
        let mut slots = vec![(0u64, u32::MAX); cap];
        let mut params = Vec::with_capacity(entries.len());
        for (i, &(key, vals)) in entries.iter().enumerate() {
            let mut pos = (Self::hash(key) & mask) as usize;
            while slots[pos].1 != u32::MAX {
                pos = (pos + 1) & (mask as usize);
            }
            slots[pos] = (key, i as u32);
            params.push(vals);
        }
        Box::new(Self { mask, default_idx: entries.len() as u32, slots, params })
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

pub(super) extern "C" fn jit_dispatch_lookup_params(
    table: *const DispatchTable,
    key: u64,
    out: *mut u64,
) -> u8 {
    let tbl = unsafe { &*table };
    let idx = tbl.lookup(key) as usize;
    if idx >= tbl.params.len() {
        return 0;
    }
    let vals = unsafe { *tbl.params.get_unchecked(idx) };
    unsafe {
        std::ptr::copy_nonoverlapping(vals.as_ptr(), out, MAX_PARAM_SLOTS);
    }
    1
}

pub(super) struct ParamFoldPlan {
    pub(super) template_block: MirBlock,
    /// `(op_idx in template_block, slot_idx in 0..MAX_PARAM_SLOTS)`.
    pub(super) const_op_slots: Vec<(usize, usize)>,
    pub(super) param_entries: Vec<(u64, [u64; MAX_PARAM_SLOTS])>,
}

pub(super) struct IntDispatchPlan {
    /// Number of leading ops in the root block to keep before emitting the dispatch lookup.
    pub(super) keep_ops: usize,
    pub(super) scrutinee: Reg,
    pub(super) entries: Vec<(u64, MirBlock)>,
    pub(super) default_block: MirBlock,
    pub(super) param_fold: Option<ParamFoldPlan>,
}

fn scalar_const_bits(v: &Value) -> Option<u64> {
    match v {
        Value::I64(n) => Some(*n as u64),
        Value::U64(n) => Some(*n),
        Value::Bool(b) => Some(u64::from(*b)),
        _ => None,
    }
}

/// Detect when all arms of an `IntDispatchPlan` are structurally identical
/// single-block `Exit::Return` bodies differing only in `1..=MAX_PARAM_SLOTS`
/// scalar `Op::Const` values. Folding them collapses O(N) arm blocks into 1
/// template block + 1 O(1) hash table lookup.
fn try_detect_param_fold(
    func: &Function,
    entries: &[(u64, MirBlock)],
    predecessors: &[usize],
    block_phis: &[Vec<(Reg, Vec<(MirBlock, Reg)>)>],
    costs: &[u64],
) -> Option<ParamFoldPlan> {
    if entries.len() < 32 {
        return None;
    }
    let tmpl_blk = entries[0].1;
    let tmpl = &func.blocks[tmpl_blk.0];
    let tmpl_ret = match tmpl.exit {
        Some(Exit::Return(r)) => r,
        _ => return None,
    };
    if tmpl.operations.is_empty() || tmpl.operations.len() > 32 {
        return None;
    }
    if predecessors[tmpl_blk.0] != 1 || !block_phis[tmpl_blk.0].is_empty() {
        return None;
    }
    let tmpl_cost = costs[tmpl_blk.0];

    // Identify scalar Op::Const positions in template block.
    let mut tmpl_const_ops: Vec<(usize, u64)> = Vec::new();
    let mut tmpl_local: HashSet<Reg> = HashSet::with_capacity(tmpl.operations.len());
    for (op_idx, op) in tmpl.operations.iter().enumerate() {
        if let Op::Const { dest, value } = op {
            if let Some(bits) = scalar_const_bits(value) {
                tmpl_const_ops.push((op_idx, bits));
            }
            tmpl_local.insert(*dest);
        } else {
            for r in defined_register_iter(op) {
                tmpl_local.insert(r);
            }
        }
    }
    if tmpl_const_ops.is_empty() {
        return None;
    }

    let mut varying = vec![false; tmpl_const_ops.len()];
    let mut all_const_vals: Vec<Vec<u64>> = Vec::with_capacity(entries.len());
    all_const_vals.push(tmpl_const_ops.iter().map(|&(_, b)| b).collect());

    let mut seen_blocks = HashSet::with_capacity(entries.len());
    seen_blocks.insert(tmpl_blk.0);

    let mut reg_map: std::collections::HashMap<Reg, Reg> = std::collections::HashMap::with_capacity(tmpl.operations.len());
    for &(_, arm_blk) in &entries[1..] {
        if !seen_blocks.insert(arm_blk.0) {
            return None;
        }
        if predecessors[arm_blk.0] != 1 || !block_phis[arm_blk.0].is_empty() || costs[arm_blk.0] != tmpl_cost {
            return None;
        }
        let arm = &func.blocks[arm_blk.0];
        let arm_ret = match arm.exit {
            Some(Exit::Return(r)) => r,
            _ => return None,
        };
        if arm.operations.len() != tmpl.operations.len() {
            return None;
        }
        reg_map.clear();
        let same_reg = |r_arm: Reg, r_tmpl: Reg, map: &std::collections::HashMap<Reg, Reg>| -> bool {
            if let Some(&mapped) = map.get(&r_arm) {
                mapped == r_tmpl
            } else {
                !tmpl_local.contains(&r_tmpl) && r_arm == r_tmpl
            }
        };
        let mut arm_consts = Vec::with_capacity(tmpl_const_ops.len());
        let mut c_cursor = 0usize;
        for (op_idx, (t_op, a_op)) in tmpl.operations.iter().zip(&arm.operations).enumerate() {
            match (t_op, a_op) {
                (Op::Const { dest: dt, value: vt }, Op::Const { dest: da, value: va }) => {
                    if func.kinds[dt.0] != func.kinds[da.0] { return None; }
                    if c_cursor < tmpl_const_ops.len() && tmpl_const_ops[c_cursor].0 == op_idx {
                        let bits = scalar_const_bits(va)?;
                        if bits != tmpl_const_ops[c_cursor].1 {
                            varying[c_cursor] = true;
                        }
                        arm_consts.push(bits);
                        c_cursor += 1;
                    } else if vt != va {
                        return None;
                    }
                    reg_map.insert(*da, *dt);
                }
                (Op::Binary { dest: dt, op: ot, left: lt, right: rt },
                 Op::Binary { dest: da, op: oa, left: la, right: ra }) => {
                    if ot != oa || func.kinds[dt.0] != func.kinds[da.0]
                        || !same_reg(*la, *lt, &reg_map) || !same_reg(*ra, *rt, &reg_map) {
                        return None;
                    }
                    reg_map.insert(*da, *dt);
                }
                (Op::Unary { dest: dt, op: ot, value: xt },
                 Op::Unary { dest: da, op: oa, value: xa }) => {
                    if ot != oa || func.kinds[dt.0] != func.kinds[da.0] || !same_reg(*xa, *xt, &reg_map) {
                        return None;
                    }
                    reg_map.insert(*da, *dt);
                }
                (Op::Equal { dest: dt, left: lt, right: rt },
                 Op::Equal { dest: da, left: la, right: ra }) => {
                    if !same_reg(*la, *lt, &reg_map) || !same_reg(*ra, *rt, &reg_map) {
                        return None;
                    }
                    reg_map.insert(*da, *dt);
                }
                (Op::Call { dest: dt, name: nt, args: at },
                 Op::Call { dest: da, name: na, args: aa }) => {
                    if nt != na || func.kinds[dt.0] != func.kinds[da.0]
                        || at.len() != aa.len()
                        || !aa.iter().zip(at).all(|(ra, rt)| same_reg(*ra, *rt, &reg_map)) {
                        return None;
                    }
                    reg_map.insert(*da, *dt);
                }
                (Op::Record { dest: dt, fields: ft }, Op::Record { dest: da, fields: fa }) => {
                    if func.kinds[dt.0] != func.kinds[da.0]
                        || ft.len() != fa.len()
                        || !fa.iter().zip(ft).all(|(ra, rt)| same_reg(*ra, *rt, &reg_map)) {
                        return None;
                    }
                    reg_map.insert(*da, *dt);
                }
                (Op::Make { dest: dt, variant: vt, payload: pt },
                 Op::Make { dest: da, variant: va, payload: pa }) => {
                    if vt != va || func.kinds[dt.0] != func.kinds[da.0] { return None; }
                    match (pt, pa) {
                        (None, None) => {}
                        (Some(rt), Some(ra)) if same_reg(*ra, *rt, &reg_map) => {}
                        _ => return None,
                    }
                    reg_map.insert(*da, *dt);
                }
                _ => return None,
            }
        }
        if !same_reg(arm_ret, tmpl_ret, &reg_map) {
            return None;
        }
        all_const_vals.push(arm_consts);
    }

    // Collect varying scalar Op::Const indices.
    let mut const_op_slots: Vec<(usize, usize)> = Vec::new();
    let mut varying_c_indices: Vec<usize> = Vec::new();
    for (ci, &is_var) in varying.iter().enumerate() {
        if is_var {
            if const_op_slots.len() >= MAX_PARAM_SLOTS {
                return None;
            }
            let slot = const_op_slots.len();
            const_op_slots.push((tmpl_const_ops[ci].0, slot));
            varying_c_indices.push(ci);
        }
    }
    if const_op_slots.is_empty() {
        return None;
    }

    let mut param_entries = Vec::with_capacity(entries.len());
    for ((k, _), vals) in entries.iter().zip(all_const_vals.iter()) {
        let mut arr = [0u64; MAX_PARAM_SLOTS];
        for (slot, &ci) in varying_c_indices.iter().enumerate() {
            arr[slot] = vals[ci];
        }
        param_entries.push((*k, arr));
    }

    Some(ParamFoldPlan {
        template_block: tmpl_blk,
        const_op_slots,
        param_entries,
    })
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
        let param_fold = try_detect_param_fold(func, &entries, predecessors, block_phis, costs);
        if param_fold.is_some() {
            for &(_, arm_blk) in &entries[1..] {
                skipped[arm_blk.0] = true;
            }
        }
        plans.insert(root_idx, IntDispatchPlan {
            keep_ops,
            scrutinee,
            entries,
            default_block: def,
            param_fold,
        });
    }

    (plans, skipped)
}
