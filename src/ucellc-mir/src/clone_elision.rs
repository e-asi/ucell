//! MEM-08 / MEM-09: Typed MIR Last-Use Clone Elision & Automatic Move Pass.
//!
//! Uses exact backward CFG liveness to identify `Op::Clone`, `Op::VecClone`,
//! and `Op::TextClone` instructions where:
//! 1. `source` is strictly dead after the clone (never read again on any path,
//!    including loop back-edges and successor `Op::Phi` nodes).
//! 2. `dest` and `source` are single-definition SSA registers of identical
//!    `ValueShape`.
//!
//! Under these invariants, replacing every use of `dest` with `source` and
//! removing the clone instruction is 100% semantics-preserving across all
//! backends (MIR interpreter, Bytecode VM, Cranelift JIT, LLVM AOT) while
//! eliminating deep heap copies and reference-count churn.

use crate::nested::{self, Exit, Function, Op, Reg};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CloneElisionStats {
    pub clones_elided: usize,
    pub vec_clones_elided: usize,
    pub text_clones_elided: usize,
}

impl CloneElisionStats {
    pub fn total(&self) -> usize {
        self.clones_elided + self.vec_clones_elided + self.text_clones_elided
    }
}

fn clone_elision_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| {
        !matches!(
            std::env::var("UCELL_CLONE_ELISION").as_deref(),
            Ok("0" | "false" | "FALSE" | "off" | "OFF")
        )
    })
}

/// Run last-use clone elision across all lowered MIR functions.
/// Supports `UCELL_CLONE_ELISION=0` for A/B verification (`AUD-14`).
pub fn elide_redundant_clones(functions: &mut [Function]) -> CloneElisionStats {
    let mut stats = CloneElisionStats::default();
    if !clone_elision_enabled() {
        return stats;
    }
    for f in functions {
        elide_function(f, &mut stats);
    }
    stats
}

fn exit_uses(exit: &Exit, out: &mut HashSet<Reg>) {
    match exit {
        Exit::Return(r) => {
            out.insert(*r);
        }
        Exit::ReturnCaptured { reply, values } => {
            if let Some(r) = reply {
                out.insert(*r);
            }
            for &v in values {
                out.insert(v);
            }
        }
        Exit::Branch { condition, .. } => {
            out.insert(*condition);
        }
        Exit::ReturnUnit | Exit::Jump(_) | Exit::Trap => {}
    }
}

fn elide_function(f: &mut Function, stats: &mut CloneElisionStats) {
    if f.blocks.is_empty() || f.kinds.is_empty() {
        return;
    }
    // AUD-14 fast-path: skip def-use & liveness analysis entirely if function has zero clone ops.
    let has_clone_candidate = f.blocks.iter().any(|b| {
        b.operations
            .iter()
            .any(|op| matches!(op, Op::Clone { .. } | Op::VecClone { .. } | Op::TextClone { .. }))
    });
    if !has_clone_candidate {
        return;
    }

    let mut def_counts = vec![0usize; f.kinds.len()];
    for &p in &f.parameters {
        if p.0 < def_counts.len() {
            def_counts[p.0] += 1;
        }
    }
    for block in &f.blocks {
        for op in &block.operations {
            for r in nested::defined_register_iter(op) {
                if r.0 < def_counts.len() {
                    def_counts[r.0] += 1;
                }
            }
        }
    }

    let (live_out, _) = compute_liveness(f);

    let mut replacements: HashMap<Reg, Reg> = HashMap::new();
    let mut replaced_sources: HashSet<Reg> = HashSet::new();
    let mut removed_ops: HashSet<(usize, usize)> = HashSet::new();

    for (block_idx, block) in f.blocks.iter().enumerate() {
        let mut live = live_out[block_idx].clone();
        if let Some(exit) = &block.exit {
            exit_uses(exit, &mut live);
        }

        for (op_idx, op) in block.operations.iter().enumerate().rev() {
            if matches!(op, Op::Phi { .. }) {
                for d in nested::defined_register_iter(op) {
                    live.remove(&d);
                }
                continue;
            }
            let candidate = match op {
                Op::Clone { dest, source } => Some((*dest, *source, 0u8)),
                Op::VecClone { dest, source } => Some((*dest, *source, 1u8)),
                Op::TextClone { dest, source } => Some((*dest, *source, 2u8)),
                _ => None,
            };

            if let Some((dest, source, kind)) = candidate {
                let same_kind = dest.0 < f.kinds.len()
                    && source.0 < f.kinds.len()
                    && f.kinds[dest.0] == f.kinds[source.0];
                let ssa_ok = dest != source
                    && def_counts[dest.0] == 1
                    && def_counts[source.0] == 1
                    && !replacements.contains_key(&dest)
                    && !replaced_sources.contains(&source);
                if same_kind && ssa_ok && !live.contains(&source) {
                    replacements.insert(dest, source);
                    replaced_sources.insert(source);
                    removed_ops.insert((block_idx, op_idx));
                    match kind {
                        0 => stats.clones_elided += 1,
                        1 => stats.vec_clones_elided += 1,
                        _ => stats.text_clones_elided += 1,
                    }
                    live.remove(&dest);
                    live.insert(source);
                    continue;
                }
            }

            for d in nested::defined_register_iter(op) {
                live.remove(&d);
            }
            for u in nested::operand_iter(op) {
                live.insert(u);
            }
        }
    }

    if replacements.is_empty() {
        return;
    }

    let mut resolved = HashMap::with_capacity(replacements.len());
    for (&k, &v) in &replacements {
        let mut cur = v;
        let mut hops = 0usize;
        while let Some(&next) = replacements.get(&cur) {
            cur = next;
            hops += 1;
            if hops > replacements.len() {
                break;
            }
        }
        resolved.insert(k, cur);
    }

    let remap = |r: &mut Reg| {
        if let Some(&target) = resolved.get(r) {
            *r = target;
        }
    };

    let sync_locs = f.locations.len() == f.blocks.len();
    for (block_idx, block) in f.blocks.iter_mut().enumerate() {
        let mut kept = Vec::with_capacity(block.operations.len());
        let mut kept_locs = if sync_locs {
            Vec::with_capacity(f.locations[block_idx].len())
        } else {
            Vec::new()
        };
        let old_locs = if sync_locs {
            std::mem::take(&mut f.locations[block_idx])
        } else {
            Vec::new()
        };
        let mut loc_iter = old_locs.into_iter();
        for (op_idx, mut op) in block.operations.drain(..).enumerate() {
            let loc = loc_iter.next();
            if removed_ops.contains(&(block_idx, op_idx)) {
                continue;
            }
            remap_op_operands(&mut op, &resolved);
            kept.push(op);
            if sync_locs {
                if let Some(l) = loc {
                    kept_locs.push(l);
                }
            }
        }
        block.operations = kept;
        if sync_locs {
            f.locations[block_idx] = kept_locs;
        }

        if let Some(exit) = &mut block.exit {
            match exit {
                Exit::Return(r) => remap(r),
                Exit::ReturnCaptured { reply, values } => {
                    if let Some(r) = reply {
                        remap(r);
                    }
                    for v in values {
                        remap(v);
                    }
                }
                Exit::Branch { condition, .. } => remap(condition),
                Exit::ReturnUnit | Exit::Jump(_) | Exit::Trap => {}
            }
        }
    }

    // Compact `f.kinds` and renumber remaining registers densely so every
    // register ID in `0..f.kinds.len()` has a valid definition.
    let mut new_id: HashMap<Reg, Reg> = HashMap::with_capacity(f.kinds.len());
    let mut new_kinds = Vec::with_capacity(f.kinds.len());
    for (old_idx, kind) in f.kinds.iter().enumerate() {
        let old_reg = Reg(old_idx);
        if resolved.contains_key(&old_reg) {
            continue;
        }
        let next = Reg(new_kinds.len());
        new_id.insert(old_reg, next);
        new_kinds.push(kind.clone());
    }
    f.kinds = new_kinds;
    for param in &mut f.parameters {
        if let Some(&r) = new_id.get(param) {
            *param = r;
        }
    }
    for block in &mut f.blocks {
        for op in &mut block.operations {
            remap_op_defs(op, &new_id);
            remap_op_operands(op, &new_id);
        }
        if let Some(exit) = &mut block.exit {
            match exit {
                Exit::Return(r) => {
                    if let Some(&nr) = new_id.get(r) {
                        *r = nr;
                    }
                }
                Exit::ReturnCaptured { reply, values } => {
                    if let Some(r) = reply {
                        if let Some(&nr) = new_id.get(r) {
                            *r = nr;
                        }
                    }
                    for v in values {
                        if let Some(&nr) = new_id.get(v) {
                            *v = nr;
                        }
                    }
                }
                Exit::Branch { condition, .. } => {
                    if let Some(&nr) = new_id.get(condition) {
                        *condition = nr;
                    }
                }
                Exit::ReturnUnit | Exit::Jump(_) | Exit::Trap => {}
            }
        }
    }
}

pub(crate) fn remap_op_defs(op: &mut Op, map: &HashMap<Reg, Reg>) {
    let r = |reg: &mut Reg| {
        if let Some(&target) = map.get(reg) {
            *reg = target;
        }
    };
    match op {
        Op::VecPop { dest, updated, .. }
        | Op::VecRemove { dest, updated, .. }
        | Op::MapRemove { dest, updated, .. } => {
            r(dest);
            r(updated);
        }
        Op::Const { dest, .. }
        | Op::Array { dest, .. }
        | Op::Index { dest, .. }
        | Op::WithIndex { dest, .. }
        | Op::Slice { dest, .. }
        | Op::Len { dest, .. }
        | Op::TextConcat { dest, .. }
        | Op::TextClone { dest, .. }
        | Op::TextSplice { dest, .. }
        | Op::TextTruncate { dest, .. }
        | Op::TextQuery { dest, .. }
        | Op::Clone { dest, .. }
        | Op::VecNew { dest, .. }
        | Op::MapNew { dest }
        | Op::MapPut { dest, .. }
        | Op::MapGet { dest, .. }
        | Op::BinaryNew { dest }
        | Op::BinaryPush { dest, .. }
        | Op::BinaryConcat { dest, .. }
        | Op::VecFrom { dest, .. }
        | Op::VecPush { dest, .. }
        | Op::VecInsert { dest, .. }
        | Op::VecReserve { dest, .. }
        | Op::VecClear { dest, .. }
        | Op::VecClone { dest, .. }
        | Op::VecExtend { dest, .. }
        | Op::VecTruncate { dest, .. }
        | Op::VecReverse { dest, .. }
        | Op::VecSwap { dest, .. }
        | Op::Capacity { dest, .. }
        | Op::Record { dest, .. }
        | Op::Field { dest, .. }
        | Op::WithField { dest, .. }
        | Op::Make { dest, .. }
        | Op::Test { dest, .. }
        | Op::Extract { dest, .. }
        | Op::Equal { dest, .. }
        | Op::Binary { dest, .. }
        | Op::Unary { dest, .. }
        | Op::Call { dest, .. }
        | Op::Phi { dest, .. } => r(dest),
        Op::CallUnit { .. } => {}
    }
}

fn compute_liveness(f: &Function) -> (Vec<HashSet<Reg>>, Vec<HashSet<Reg>>) {
    let n = f.blocks.len();
    let mut live_in = vec![HashSet::new(); n];
    let mut live_out = vec![HashSet::new(); n];

    let mut block_use = vec![HashSet::new(); n];
    let mut block_def = vec![HashSet::new(); n];
    for (idx, block) in f.blocks.iter().enumerate() {
        for op in &block.operations {
            if let Op::Phi { dest, .. } = op {
                block_def[idx].insert(*dest);
                continue;
            }
            for u in nested::operand_iter(op) {
                if !block_def[idx].contains(&u) {
                    block_use[idx].insert(u);
                }
            }
            for d in nested::defined_register_iter(op) {
                block_def[idx].insert(d);
            }
        }
        if let Some(exit) = &block.exit {
            let mut uses = HashSet::new();
            exit_uses(exit, &mut uses);
            for u in uses {
                if !block_def[idx].contains(&u) {
                    block_use[idx].insert(u);
                }
            }
        }
    }

    let mut changed = true;
    while changed {
        changed = false;
        for idx in (0..n).rev() {
            let mut out = HashSet::new();
            if let Some(exit) = &f.blocks[idx].exit {
                let succs: Vec<usize> = match exit {
                    Exit::Jump(to) => vec![to.0],
                    Exit::Branch { yes, no, .. } => vec![yes.0, no.0],
                    Exit::Return(_)
                    | Exit::ReturnUnit
                    | Exit::ReturnCaptured { .. }
                    | Exit::Trap => Vec::new(),
                };
                for succ in succs {
                    if succ < n {
                        for &r in &live_in[succ] {
                            out.insert(r);
                        }
                        for op in &f.blocks[succ].operations {
                            if let Op::Phi { sources, .. } = op {
                                for &(pred, reg) in sources {
                                    if pred.0 == idx {
                                        out.insert(reg);
                                    }
                                }
                            }
                        }
                    }
                }
            }
            let mut inp = block_use[idx].clone();
            for &r in &out {
                if !block_def[idx].contains(&r) {
                    inp.insert(r);
                }
            }
            if out != live_out[idx] || inp != live_in[idx] {
                live_out[idx] = out;
                live_in[idx] = inp;
                changed = true;
            }
        }
    }
    (live_out, live_in)
}

pub(crate) fn remap_op_operands(op: &mut Op, map: &HashMap<Reg, Reg>) {
    let r = |reg: &mut Reg| {
        if let Some(&target) = map.get(reg) {
            *reg = target;
        }
    };
    match op {
        Op::Const { .. } | Op::MapNew { .. } | Op::BinaryNew { .. } => {}
        Op::Array { elements, .. } | Op::Record { fields: elements, .. } => {
            for e in elements {
                r(e);
            }
        }
        Op::Index { source, index, .. } | Op::VecRemove { source, index, .. } => {
            r(source);
            r(index);
        }
        Op::WithIndex {
            source,
            index,
            value,
            ..
        }
        | Op::VecInsert {
            source,
            index,
            value,
            ..
        } => {
            r(source);
            r(index);
            r(value);
        }
        Op::Slice {
            source, start, end, ..
        } => {
            r(source);
            r(start);
            r(end);
        }
        Op::Len { source, .. }
        | Op::Capacity { source, .. }
        | Op::TextClone { source, .. }
        | Op::Clone { source, .. }
        | Op::VecFrom { source, .. }
        | Op::VecClear { source, .. }
        | Op::VecClone { source, .. }
        | Op::VecReverse { source, .. }
        | Op::VecPop { source, .. }
        | Op::Field { source, .. }
        | Op::Test { source, .. }
        | Op::Extract { source, .. } => r(source),
        Op::TextConcat { left, right, .. }
        | Op::BinaryConcat { left, right, .. }
        | Op::Equal { left, right, .. }
        | Op::Binary { left, right, .. } => {
            r(left);
            r(right);
        }
        Op::TextSplice {
            source,
            start,
            end,
            replacement,
            ..
        } => {
            r(source);
            r(start);
            r(end);
            r(replacement);
        }
        Op::TextTruncate { source, length, .. } | Op::VecTruncate { source, length, .. } => {
            r(source);
            r(length);
        }
        Op::TextQuery { source, needle, .. } => {
            r(source);
            r(needle);
        }
        Op::MapPut {
            source, key, value, ..
        } => {
            r(source);
            r(key);
            r(value);
        }
        Op::MapGet { source, key, .. } | Op::MapRemove { source, key, .. } => {
            r(source);
            r(key);
        }
        Op::BinaryPush { source, value, .. }
        | Op::VecPush { source, value, .. }
        | Op::WithField { source, value, .. } => {
            r(source);
            r(value);
        }
        Op::VecNew { capacity, .. } => r(capacity),
        Op::VecReserve {
            source, additional, ..
        } => {
            r(source);
            r(additional);
        }
        Op::VecExtend { source, other, .. } => {
            r(source);
            r(other);
        }
        Op::VecSwap {
            source,
            left,
            right,
            ..
        } => {
            r(source);
            r(left);
            r(right);
        }
        Op::Make { payload, .. } => {
            if let Some(p) = payload {
                r(p);
            }
        }
        Op::Unary { value, .. } => r(value),
        Op::Call { args, .. } | Op::CallUnit { args, .. } => {
            for a in args {
                r(a);
            }
        }
        Op::Phi { sources, .. } => {
            for (_, reg) in sources {
                r(reg);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nested::{BasicBlock, Signature};
    use crate::sum_layout::ValueShape;

    #[test]
    fn elides_last_use_clone_and_preserves_live_clone() {
        let vec_shape = ValueShape::Vector(Box::new(ValueShape::I64));

        // Case 1: source Reg(0) is still live after VecClone -> MUST preserve clone.
        let mut live_fn = Function {
            name: "keep_clone".into(),
            signature: Signature {
                parameters: vec![vec_shape.clone()],
                result: Some(ValueShape::U64),
            },
            parameters: vec![Reg(0)],
            kinds: vec![
                vec_shape.clone(),
                vec_shape.clone(),
                ValueShape::U64,
                ValueShape::U64,
                ValueShape::U64,
            ],
            blocks: vec![BasicBlock {
                operations: vec![
                    Op::VecClone {
                        dest: Reg(1),
                        source: Reg(0),
                    },
                    Op::Len {
                        dest: Reg(2),
                        source: Reg(1),
                    },
                    Op::Len {
                        dest: Reg(3),
                        source: Reg(0),
                    },
                    Op::Binary {
                        dest: Reg(4),
                        op: nested::Binary::Add,
                        left: Reg(2),
                        right: Reg(3),
                    },
                ],
                exit: Some(Exit::Return(Reg(4))),
            }],
            captures: vec![],
            recoverable: false,
            file: None,
            locations: vec![],const_tables:Vec::new(),
        };
        let mut st = CloneElisionStats::default();
        elide_function(&mut live_fn, &mut st);
        assert_eq!(st.total(), 0, "must preserve clone when source is still live");

        // Case 2: source Reg(0) is dead after VecClone -> MUST elide clone and remap Reg(1) -> Reg(0).
        let mut dead_fn = Function {
            name: "elide_clone".into(),
            signature: Signature {
                parameters: vec![vec_shape.clone()],
                result: Some(ValueShape::U64),
            },
            parameters: vec![Reg(0)],
            kinds: vec![vec_shape.clone(), vec_shape, ValueShape::U64],
            blocks: vec![BasicBlock {
                operations: vec![
                    Op::VecClone {
                        dest: Reg(1),
                        source: Reg(0),
                    },
                    Op::Len {
                        dest: Reg(2),
                        source: Reg(1),
                    },
                ],
                exit: Some(Exit::Return(Reg(2))),
            }],
            captures: vec![],
            recoverable: false,
            file: None,
            locations: vec![],const_tables:Vec::new(),
        };
        elide_function(&mut dead_fn, &mut st);
        assert_eq!(st.vec_clones_elided, 1, "must elide last-use VecClone");
        assert_eq!(dead_fn.blocks[0].operations.len(), 1);
        assert_eq!(
            dead_fn.blocks[0].operations[0],
            Op::Len {
                dest: Reg(1),
                source: Reg(0),
            }
        );
    }
}
