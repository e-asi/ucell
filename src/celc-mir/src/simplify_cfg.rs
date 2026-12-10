//! CFG simplification for lowered Typed MIR:
//! - Folds `Equal(bool_reg, Const(Bool(true/false)))` feeding `Exit::Branch`.
//! - Propagates known boolean values down single-predecessor branch edges.
//! - Jump-threads constant-condition incoming edges through Phi-only branch blocks
//!   (e.g., short-circuit `&&` / `||` and pattern-match guard chains).
//! - Collapses empty unconditional jump forwarding blocks and prunes unreachable blocks.
//! - Eliminates duplicate constant-index `Op::Index` loads on immutable `Binary` values
//!   within single-predecessor dominator chains.

use std::collections::{HashMap, HashSet};

use crate::nested::{defined_register_iter, operand_iter, Block, Exit, Function, Op, Reg};
use crate::sum_layout::{Value, ValueShape};

pub fn simplify_functions(functions: &mut [Function]) {
    for func in functions.iter_mut() {
        simplify_function(func);
    }
}

pub fn simplify_function(func: &mut Function) {
    if simplify_function_inner(func) {
        compact_registers(func);
    }
}

/// Simplifies forward-only (acyclic) CFGs for JIT lowering while preserving `func.kinds`
/// so logical frame-size metering matches the original MIR function.
pub fn simplify_acyclic_for_jit(func: &mut Function) -> bool {
    let is_forward_only = func.blocks.iter().enumerate().all(|(i, b)| match b.exit {
        Some(Exit::Jump(t)) => t.0 > i,
        Some(Exit::Branch { yes, no, .. }) => yes.0 > i && no.0 > i,
        Some(Exit::Return(_) | Exit::ReturnUnit | Exit::ReturnCaptured { .. } | Exit::Trap) => true,
        None => false,
    });
    if !is_forward_only {
        return false;
    }
    simplify_function_inner(func)
}

fn simplify_function_inner(func: &mut Function) -> bool {
    if func.blocks.len() < 3 {
        return false;
    }
    if func.blocks.iter().any(|b| b.exit.is_none()) {
        return false;
    }

    let mut ever_changed = false;
    for _ in 0..24 {
        let mut changed = false;
        changed |= fold_branch_bool_equals(func);
        changed |= simplify_trivial_phis(func);
        changed |= fold_const_branches(func);
        changed |= propagate_branch_booleans(func);
        if changed {
            prune_dead_pure_ops(func);
        }
        changed |= thread_bool_phi_branches(func);
        changed |= collapse_empty_jumps(func);
        if changed {
            ever_changed = true;
            prune_unreachable_blocks(func);
        } else {
            break;
        }
    }

    if ever_changed {
        simplify_trivial_phis(func);
        prune_dead_pure_ops(func);
    }
    let cse_changed = cse_immutable_binary_const_index(func);
    ever_changed || cse_changed
}

fn collect_const_bools(func: &Function) -> Vec<Option<bool>> {
    let mut out = vec![None; func.kinds.len()];
    for b in &func.blocks {
        for op in &b.operations {
            if let Op::Const { dest, value: Value::Bool(v) } = op {
                out[dest.0] = Some(*v);
            }
        }
    }
    out
}

fn compute_preds(func: &Function) -> Vec<Vec<usize>> {
    let mut preds = vec![Vec::new(); func.blocks.len()];
    for (bi, b) in func.blocks.iter().enumerate() {
        match b.exit {
            Some(Exit::Jump(t)) => {
                if !preds[t.0].contains(&bi) {
                    preds[t.0].push(bi);
                }
            }
            Some(Exit::Branch { yes, no, .. }) => {
                if !preds[yes.0].contains(&bi) {
                    preds[yes.0].push(bi);
                }
                if !preds[no.0].contains(&bi) {
                    preds[no.0].push(bi);
                }
            }
            _ => {}
        }
    }
    preds
}

fn replace_reg_in_op(op: &mut Op, old: Reg, new: Reg) {
    let r = |reg: &mut Reg| {
        if *reg == old {
            *reg = new;
        }
    };
    match op {
        Op::Const { .. } | Op::MapNew { .. } | Op::BinaryNew { .. } => {}
        Op::Array { elements, .. } | Op::Record { fields: elements, .. } => {
            for e in elements { r(e); }
        }
        Op::Index { source, index, .. } => { r(source); r(index); }
        Op::WithIndex { source, index, value, .. } => { r(source); r(index); r(value); }
        Op::Slice { source, start, end, .. } => { r(source); r(start); r(end); }
        Op::Len { source, .. }
        | Op::TextClone { source, .. }
        | Op::Clone { source, .. }
        | Op::VecFrom { source, .. }
        | Op::VecClear { source, .. }
        | Op::VecClone { source, .. }
        | Op::VecReverse { source, .. }
        | Op::VecPop { source, .. }
        | Op::Capacity { source, .. }
        | Op::Field { source, .. }
        | Op::Test { source, .. }
        | Op::Extract { source, .. } => r(source),
        Op::TextConcat { left, right, .. }
        | Op::BinaryConcat { left, right, .. }
        | Op::Equal { left, right, .. }
        | Op::Binary { left, right, .. } => { r(left); r(right); }
        Op::TextSplice { source, start, end, replacement, .. } => {
            r(source); r(start); r(end); r(replacement);
        }
        Op::TextTruncate { source, length, .. } | Op::VecTruncate { source, length, .. } => {
            r(source); r(length);
        }
        Op::TextQuery { source, needle, .. } => { r(source); r(needle); }
        Op::MapPut { source, key, value, .. } => { r(source); r(key); r(value); }
        Op::MapGet { source, key, .. } | Op::MapRemove { source, key, .. } => {
            r(source); r(key);
        }
        Op::BinaryPush { source, value, .. }
        | Op::VecPush { source, value, .. }
        | Op::WithField { source, value, .. } => { r(source); r(value); }
        Op::VecNew { capacity, .. } => r(capacity),
        Op::VecInsert { source, index, value, .. } => { r(source); r(index); r(value); }
        Op::VecReserve { source, additional, .. } => { r(source); r(additional); }
        Op::VecExtend { source, other, .. } => { r(source); r(other); }
        Op::VecSwap { source, left, right, .. } => { r(source); r(left); r(right); }
        Op::VecRemove { source, index, .. } => { r(source); r(index); }
        Op::Make { payload, .. } => {
            if let Some(p) = payload { r(p); }
        }
        Op::Unary { value, .. } => r(value),
        Op::Call { args, .. } | Op::CallUnit { args, .. } => {
            for a in args { r(a); }
        }
        Op::Phi { sources, .. } => {
            for (_, src) in sources { r(src); }
        }
    }
}

fn replace_reg_uses(func: &mut Function, old: Reg, new: Reg) {
    if old == new {
        return;
    }
    for b in &mut func.blocks {
        for op in &mut b.operations {
            replace_reg_in_op(op, old, new);
        }
        match &mut b.exit {
            Some(Exit::Branch { condition, .. }) if *condition == old => *condition = new,
            Some(Exit::Return(r)) if *r == old => *r = new,
            Some(Exit::ReturnCaptured { reply, values }) => {
                if let Some(r) = reply {
                    if *r == old { *r = new; }
                }
                for v in values {
                    if *v == old { *v = new; }
                }
            }
            _ => {}
        }
    }
}

fn remove_phi_pred(func: &mut Function, target: usize, pred: usize) {
    for op in &mut func.blocks[target].operations {
        if let Op::Phi { sources, .. } = op {
            sources.retain(|(b, _)| b.0 != pred);
        }
    }
}

fn fold_branch_bool_equals(func: &mut Function) -> bool {
    let const_bool = collect_const_bools(func);
    let mut eq_defs: HashMap<Reg, (Reg, Reg)> = HashMap::new();
    for b in &func.blocks {
        for op in &b.operations {
            if let Op::Equal { dest, left, right } = op {
                eq_defs.insert(*dest, (*left, *right));
            }
        }
    }
    let mut changed = false;
    for b in &mut func.blocks {
        if let Some(Exit::Branch { condition, yes, no }) = b.exit {
            if yes == no {
                b.exit = Some(Exit::Jump(yes));
                changed = true;
                continue;
            }
            if let Some(&(left, right)) = eq_defs.get(&condition) {
                if func.kinds[left.0] == ValueShape::Bool {
                    if let Some(cv) = const_bool[right.0] {
                        b.exit = Some(if cv {
                            Exit::Branch { condition: left, yes, no }
                        } else {
                            Exit::Branch { condition: left, yes: no, no: yes }
                        });
                        changed = true;
                        continue;
                    }
                }
                if func.kinds[right.0] == ValueShape::Bool {
                    if let Some(cv) = const_bool[left.0] {
                        b.exit = Some(if cv {
                            Exit::Branch { condition: right, yes, no }
                        } else {
                            Exit::Branch { condition: right, yes: no, no: yes }
                        });
                        changed = true;
                    }
                }
            }
        }
    }
    changed
}

fn simplify_trivial_phis(func: &mut Function) -> bool {
    let mut replacements: Vec<(Reg, Reg)> = Vec::new();
    for b in &mut func.blocks {
        b.operations.retain(|op| {
            let Op::Phi { dest, sources } = op else { return true; };
            let mut unique: Option<Reg> = None;
            for &(_, src) in sources {
                if src == *dest {
                    continue;
                }
                match unique {
                    None => unique = Some(src),
                    Some(prev) if prev == src => {}
                    Some(_) => return true,
                }
            }
            if let Some(u) = unique {
                replacements.push((*dest, u));
                false
            } else {
                true
            }
        });
    }
    if replacements.is_empty() {
        return false;
    }
    for (old, new) in replacements {
        replace_reg_uses(func, old, new);
    }
    true
}

fn fold_const_branches(func: &mut Function) -> bool {
    let const_bool = collect_const_bools(func);
    let mut changed = false;
    let mut to_remove_phi: Vec<(usize, usize)> = Vec::new();
    for (bi, b) in func.blocks.iter_mut().enumerate() {
        if let Some(Exit::Branch { condition, yes, no }) = b.exit {
            if let Some(cv) = const_bool[condition.0] {
                let (taken, untaken) = if cv { (yes, no) } else { (no, yes) };
                b.exit = Some(Exit::Jump(taken));
                if taken != untaken {
                    to_remove_phi.push((untaken.0, bi));
                }
                changed = true;
            }
        }
    }
    for (target, pred) in to_remove_phi {
        remove_phi_pred(func, target, pred);
    }
    changed
}

/// Computes single-predecessor dominator tree and known boolean facts along
/// single-predecessor branch edges.
fn compute_single_pred_bool_facts(func: &Function) -> Vec<HashMap<Reg, bool>> {
    let n = func.blocks.len();
    let preds = compute_preds(func);
    let mut children = vec![Vec::new(); n];
    let mut edge_fact: Vec<Option<(Reg, bool)>> = vec![None; n];
    let mut roots = Vec::new();

    for b in 0..n {
        if b == 0 || preds[b].len() != 1 {
            roots.push(b);
            continue;
        }
        let p = preds[b][0];
        children[p].push(b);
        if let Some(Exit::Branch { condition, yes, no }) = func.blocks[p].exit {
            if yes != no {
                if yes.0 == b {
                    edge_fact[b] = Some((condition, true));
                } else if no.0 == b {
                    edge_fact[b] = Some((condition, false));
                }
            }
        }
    }

    let mut known: Vec<HashMap<Reg, bool>> = vec![HashMap::new(); n];
    let mut stack: Vec<(usize, HashMap<Reg, bool>)> = roots
        .into_iter()
        .map(|r| (r, HashMap::new()))
        .collect();
    while let Some((b, mut map)) = stack.pop() {
        if let Some((reg, val)) = edge_fact[b] {
            map.insert(reg, val);
        }
        known[b] = map.clone();
        for &ch in &children[b] {
            stack.push((ch, map.clone()));
        }
    }
    known
}

fn propagate_branch_booleans(func: &mut Function) -> bool {
    let known = compute_single_pred_bool_facts(func);
    let mut changed = false;
    let mut to_remove_phi: Vec<(usize, usize)> = Vec::new();
    let mut phi_const_updates: Vec<(usize, usize, usize, bool)> = Vec::new(); // (target, op_idx, pred, val)

    for bi in 0..func.blocks.len() {
        if known[bi].is_empty() {
            continue;
        }
        if let Some(Exit::Branch { condition, yes, no }) = func.blocks[bi].exit {
            if let Some(&val) = known[bi].get(&condition) {
                let (taken, untaken) = if val { (yes, no) } else { (no, yes) };
                func.blocks[bi].exit = Some(Exit::Jump(taken));
                if taken != untaken {
                    to_remove_phi.push((untaken.0, bi));
                }
                changed = true;
                continue;
            }
        }
        // If this block jumps to a successor with a Phi that reads a known-constant bool from `bi`,
        // materialize a Const(Bool(val)) in `bi` and substitute it in the Phi source.
        if let Some(Exit::Jump(t)) = func.blocks[bi].exit {
            for (oi, op) in func.blocks[t.0].operations.iter().enumerate() {
                if let Op::Phi { sources, .. } = op {
                    for &(pred, src) in sources {
                        if pred.0 == bi {
                            if let Some(&val) = known[bi].get(&src) {
                                phi_const_updates.push((t.0, oi, bi, val));
                            }
                        }
                    }
                }
            }
        }
    }

    for (target, pred) in to_remove_phi {
        remove_phi_pred(func, target, pred);
    }

    if !phi_const_updates.is_empty() {
        let mut const_regs: HashMap<(usize, bool), Reg> = HashMap::new();
        for (target, oi, pred, val) in phi_const_updates {
            let creg = *const_regs.entry((pred, val)).or_insert_with(|| {
                let r = Reg(func.kinds.len());
                func.kinds.push(ValueShape::Bool);
                func.blocks[pred].operations.push(Op::Const {
                    dest: r,
                    value: Value::Bool(val),
                });
                r
            });
            if let Op::Phi { sources, .. } = &mut func.blocks[target].operations[oi] {
                for (p, s) in sources.iter_mut() {
                    if p.0 == pred && *s != creg {
                        *s = creg;
                        changed = true;
                    }
                }
            }
        }
    }

    changed
}

fn reachable_from(func: &Function, start: usize) -> HashSet<usize> {
    let mut visited = HashSet::new();
    let mut stack = vec![start];
    while let Some(b) = stack.pop() {
        if !visited.insert(b) {
            continue;
        }
        match func.blocks[b].exit {
            Some(Exit::Jump(t)) => stack.push(t.0),
            Some(Exit::Branch { yes, no, .. }) => {
                stack.push(yes.0);
                stack.push(no.0);
            }
            _ => {}
        }
    }
    visited
}

fn reg_used_in_blocks(func: &Function, reg: Reg, blocks: &HashSet<usize>) -> bool {
    for &bi in blocks {
        let b = &func.blocks[bi];
        for op in &b.operations {
            if operand_iter(op).any(|r| r == reg) {
                return true;
            }
        }
        match &b.exit {
            Some(Exit::Branch { condition, .. }) if *condition == reg => return true,
            Some(Exit::Return(r)) if *r == reg => return true,
            Some(Exit::ReturnCaptured { reply, values }) => {
                if reply.is_some_and(|r| r == reg) || values.contains(&reg) {
                    return true;
                }
            }
            _ => {}
        }
    }
    false
}

/// Threads constant-condition incoming edges `P -> M` directly to `M`'s taken successor `T`
/// when `M` is a Phi-only (or dead-Const/Equal + Phi) branch block and `T` has no Phis.
fn thread_bool_phi_branches(func: &mut Function) -> bool {
    let const_bool = collect_const_bools(func);
    let known = compute_single_pred_bool_facts(func);
    let preds = compute_preds(func);

    // Count uses of each reg outside its defining block.
    let mut reg_def_block: Vec<Option<usize>> = vec![None; func.kinds.len()];
    for (bi, b) in func.blocks.iter().enumerate() {
        for op in &b.operations {
            for r in defined_register_iter(op) {
                reg_def_block[r.0] = Some(bi);
            }
        }
    }
    let mut used_outside_def: Vec<bool> = vec![false; func.kinds.len()];
    for (bi, b) in func.blocks.iter().enumerate() {
        for op in &b.operations {
            for r in operand_iter(op) {
                if reg_def_block[r.0] != Some(bi) {
                    used_outside_def[r.0] = true;
                }
            }
        }
        match &b.exit {
            Some(Exit::Branch { condition, .. }) => {
                if reg_def_block[condition.0] != Some(bi) {
                    used_outside_def[condition.0] = true;
                }
            }
            Some(Exit::Return(r)) => {
                if reg_def_block[r.0] != Some(bi) {
                    used_outside_def[r.0] = true;
                }
            }
            Some(Exit::ReturnCaptured { reply, values }) => {
                for r in reply.iter().chain(values.iter()) {
                    if reg_def_block[r.0] != Some(bi) {
                        used_outside_def[r.0] = true;
                    }
                }
            }
            _ => {}
        }
    }

    for m in (1..func.blocks.len()).rev() {
        let Some(Exit::Branch { condition, yes, no }) = func.blocks[m].exit else {
            continue;
        };
        if yes.0 == m || no.0 == m || yes == no {
            continue;
        }
        // Only thread through blocks whose operations are strictly Phis and/or
        // dead pure Const/Equal ops (no side effects or live non-Phi defs).
        let mut phi_dests: Vec<Reg> = Vec::new();
        let mut cond_phi_sources: Option<Vec<(Block, Reg)>> = None;
        let mut eligible = true;
        for op in &func.blocks[m].operations {
            match op {
                Op::Phi { dest, sources } => {
                    phi_dests.push(*dest);
                    if *dest == condition {
                        cond_phi_sources = Some(sources.clone());
                    }
                }
                Op::Const { dest, .. } | Op::Equal { dest, .. } => {
                    if used_outside_def[dest.0] {
                        eligible = false;
                        break;
                    }
                }
                _ => {
                    eligible = false;
                    break;
                }
            }
        }
        if !eligible || preds[m].len() < 2 {
            continue;
        }

        for &p in &preds[m] {
            // Determine if `condition` is known constant on edge `p -> m`.
            let edge_val = if let Some(ref sources) = cond_phi_sources {
                sources
                    .iter()
                    .find(|(pb, _)| pb.0 == p)
                    .and_then(|(_, src)| const_bool[src.0].or_else(|| known[p].get(src).copied()))
            } else {
                const_bool[condition.0].or_else(|| known[p].get(&condition).copied())
            };
            let Some(val) = edge_val else { continue; };
            let target = if val { yes } else { no };

            // Target must have no Phis so redirecting `p -> target` requires no Phi patching.
            if func.blocks[target.0]
                .operations
                .iter()
                .any(|op| matches!(op, Op::Phi { .. }))
            {
                continue;
            }

            // Ensure no Phi defined in `m` is used anywhere reachable from `target`.
            let needs_reach_check = phi_dests.iter().any(|d| used_outside_def[d.0]);
            if needs_reach_check {
                let reach = reachable_from(func, target.0);
                if reach.contains(&m)
                    || phi_dests
                        .iter()
                        .any(|&d| used_outside_def[d.0] && reg_used_in_blocks(func, d, &reach))
                {
                    continue;
                }
            }

            // Redirect edge `p -> m` to `p -> target`.
            let mut redirected = false;
            match &mut func.blocks[p].exit {
                Some(Exit::Jump(t)) if t.0 == m => {
                    *t = target;
                    redirected = true;
                }
                Some(Exit::Branch { yes: py, no: pn, .. }) => {
                    if py.0 == m {
                        *py = target;
                        redirected = true;
                    }
                    if pn.0 == m {
                        *pn = target;
                        redirected = true;
                    }
                }
                _ => {}
            }
            if redirected {
                remove_phi_pred(func, m, p);
                return true;
            }
        }
    }

    false
}

fn collapse_empty_jumps(func: &mut Function) -> bool {
    let mut changed = false;
    for m in 1..func.blocks.len() {
        if !func.blocks[m].operations.is_empty() {
            continue;
        }
        let Some(Exit::Jump(target)) = func.blocks[m].exit else {
            continue;
        };
        if target.0 == m {
            continue;
        }
        // Only bypass `m` if `target` has no Phis (otherwise predecessor identity matters).
        if func.blocks[target.0]
            .operations
            .iter()
            .any(|op| matches!(op, Op::Phi { .. }))
        {
            continue;
        }
        for p in 0..func.blocks.len() {
            if p == m {
                continue;
            }
            match &mut func.blocks[p].exit {
                Some(Exit::Jump(t)) if t.0 == m => {
                    *t = target;
                    changed = true;
                }
                Some(Exit::Branch { yes, no, .. }) => {
                    if yes.0 == m {
                        *yes = target;
                        changed = true;
                    }
                    if no.0 == m {
                        *no = target;
                        changed = true;
                    }
                }
                _ => {}
            }
        }
    }
    changed
}

fn prune_unreachable_blocks(func: &mut Function) {
    let reach = reachable_from(func, 0);
    if reach.len() == func.blocks.len() {
        return;
    }
    let mut old_to_new: Vec<Option<usize>> = vec![None; func.blocks.len()];
    let mut new_blocks = Vec::with_capacity(reach.len());
    for (old_idx, block) in func.blocks.drain(..).enumerate() {
        if reach.contains(&old_idx) {
            let new_idx = new_blocks.len();
            old_to_new[old_idx] = Some(new_idx);
            new_blocks.push(block);
        }
    }
    for b in &mut new_blocks {
        for op in &mut b.operations {
            if let Op::Phi { sources, .. } = op {
                sources.retain_mut(|(pred, _)| {
                    if let Some(ni) = old_to_new[pred.0] {
                        *pred = Block(ni);
                        true
                    } else {
                        false
                    }
                });
            }
        }
        match &mut b.exit {
            Some(Exit::Jump(t)) => {
                *t = Block(old_to_new[t.0].expect("reachable jump target"));
            }
            Some(Exit::Branch { yes, no, .. }) => {
                *yes = Block(old_to_new[yes.0].expect("reachable branch yes"));
                *no = Block(old_to_new[no.0].expect("reachable branch no"));
            }
            _ => {}
        }
    }
    func.blocks = new_blocks;
}

fn prune_dead_pure_ops(func: &mut Function) {
    for _ in 0..4 {
        let mut used = vec![false; func.kinds.len()];
        for b in &func.blocks {
            for op in &b.operations {
                for r in operand_iter(op) {
                    used[r.0] = true;
                }
            }
            match &b.exit {
                Some(Exit::Branch { condition, .. }) => used[condition.0] = true,
                Some(Exit::Return(r)) => used[r.0] = true,
                Some(Exit::ReturnCaptured { reply, values }) => {
                    for r in reply.iter().chain(values.iter()) {
                        used[r.0] = true;
                    }
                }
                _ => {}
            }
        }
        let mut removed = false;
        for b in &mut func.blocks {
            let before = b.operations.len();
            b.operations.retain(|op| match op {
                Op::Const { dest, .. } | Op::Equal { dest, .. } | Op::Phi { dest, .. } => {
                    used[dest.0]
                }
                _ => true,
            });
            if b.operations.len() != before {
                removed = true;
            }
        }
        if !removed {
            break;
        }
    }
}

/// Eliminates duplicate `Op::Index { source, index }` on immutable `Binary` values
/// with the same constant index along single-predecessor dominator chains.
fn cse_immutable_binary_const_index(func: &mut Function) -> bool {
    let mut const_u64: Vec<Option<u64>> = vec![None; func.kinds.len()];
    let mut has_binary_index = false;
    for b in &func.blocks {
        for op in &b.operations {
            match op {
                Op::Const { dest, value: Value::U64(v) } => const_u64[dest.0] = Some(*v),
                Op::Const { dest, value: Value::I64(v) } if *v >= 0 => {
                    const_u64[dest.0] = Some(*v as u64);
                }
                Op::Index { source, .. } if func.kinds[source.0] == ValueShape::Binary => {
                    has_binary_index = true;
                }
                _ => {}
            }
        }
    }
    if !has_binary_index {
        return false;
    }

    let n = func.blocks.len();
    let preds = compute_preds(func);
    let mut children = vec![Vec::new(); n];
    let mut roots = Vec::new();
    for b in 0..n {
        if b == 0 || preds[b].len() != 1 {
            roots.push(b);
        } else {
            children[preds[b][0]].push(b);
        }
    }

    let mut replacements: Vec<(Reg, Reg)> = Vec::new();
    let mut to_remove: HashSet<(usize, usize)> = HashSet::new();
    let mut stack: Vec<(usize, HashMap<(Reg, u64), Reg>)> =
        roots.into_iter().map(|r| (r, HashMap::new())).collect();

    while let Some((bi, mut seen)) = stack.pop() {
        for (oi, op) in func.blocks[bi].operations.iter().enumerate() {
            if let Op::Index { dest, source, index } = op {
                if func.kinds[source.0] == ValueShape::Binary {
                    if let Some(k) = const_u64[index.0] {
                        if let Some(&prev) = seen.get(&(*source, k)) {
                            replacements.push((*dest, prev));
                            to_remove.insert((bi, oi));
                        } else {
                            seen.insert((*source, k), *dest);
                        }
                    }
                }
            }
        }
        for &ch in &children[bi] {
            stack.push((ch, seen.clone()));
        }
    }

    if replacements.is_empty() {
        return false;
    }
    for (bi, b) in func.blocks.iter_mut().enumerate() {
        let mut oi = 0usize;
        b.operations.retain(|_| {
            let keep = !to_remove.contains(&(bi, oi));
            oi += 1;
            keep
        });
    }
    for (old, new) in replacements {
        replace_reg_uses(func, old, new);
    }
    true
}

fn remap_reg_in_op(op: &mut Op, map: &[Reg]) {
    let m = |r: &mut Reg| { *r = map[r.0]; };
    match op {
        Op::Const { dest, .. } | Op::MapNew { dest } | Op::BinaryNew { dest } => m(dest),
        Op::Array { dest, elements } | Op::Record { dest, fields: elements } => {
            m(dest); for e in elements { m(e); }
        }
        Op::Index { dest, source, index } => { m(dest); m(source); m(index); }
        Op::WithIndex { dest, source, index, value } => { m(dest); m(source); m(index); m(value); }
        Op::Slice { dest, source, start, end } => { m(dest); m(source); m(start); m(end); }
        Op::Len { dest, source }
        | Op::TextClone { dest, source }
        | Op::Clone { dest, source }
        | Op::VecFrom { dest, source }
        | Op::VecClear { dest, source }
        | Op::VecClone { dest, source }
        | Op::VecReverse { dest, source }
        | Op::Capacity { dest, source }
        | Op::Field { dest, source, .. }
        | Op::Test { dest, source, .. }
        | Op::Extract { dest, source, .. } => { m(dest); m(source); }
        Op::TextConcat { dest, left, right }
        | Op::BinaryConcat { dest, left, right }
        | Op::Equal { dest, left, right }
        | Op::Binary { dest, left, right, .. } => { m(dest); m(left); m(right); }
        Op::TextSplice { dest, source, start, end, replacement } => {
            m(dest); m(source); m(start); m(end); m(replacement);
        }
        Op::TextTruncate { dest, source, length } | Op::VecTruncate { dest, source, length } => {
            m(dest); m(source); m(length);
        }
        Op::TextQuery { dest, source, needle, .. } => { m(dest); m(source); m(needle); }
        Op::MapPut { dest, source, key, value } => { m(dest); m(source); m(key); m(value); }
        Op::MapGet { dest, source, key } => { m(dest); m(source); m(key); }
        Op::MapRemove { dest, updated, source, key } => { m(dest); m(updated); m(source); m(key); }
        Op::BinaryPush { dest, source, value }
        | Op::VecPush { dest, source, value }
        | Op::WithField { dest, source, value, .. } => { m(dest); m(source); m(value); }
        Op::VecNew { dest, capacity } => { m(dest); m(capacity); }
        Op::VecInsert { dest, source, index, value } => { m(dest); m(source); m(index); m(value); }
        Op::VecReserve { dest, source, additional } => { m(dest); m(source); m(additional); }
        Op::VecExtend { dest, source, other } => { m(dest); m(source); m(other); }
        Op::VecSwap { dest, source, left, right } => { m(dest); m(source); m(left); m(right); }
        Op::VecPop { dest, updated, source } => { m(dest); m(updated); m(source); }
        Op::VecRemove { dest, updated, source, index } => { m(dest); m(updated); m(source); m(index); }
        Op::Make { dest, payload, .. } => { m(dest); if let Some(p) = payload { m(p); } }
        Op::Unary { dest, value, .. } => { m(dest); m(value); }
        Op::Call { dest, args, .. } => { m(dest); for a in args { m(a); } }
        Op::CallUnit { args, .. } => { for a in args { m(a); } }
        Op::Phi { dest, sources } => { m(dest); for (_, s) in sources { m(s); } }
    }
}

fn compact_registers(func: &mut Function) {
    let mut defined = vec![false; func.kinds.len()];
    for &p in &func.parameters {
        defined[p.0] = true;
    }
    for b in &func.blocks {
        for op in &b.operations {
            for r in defined_register_iter(op) {
                defined[r.0] = true;
            }
        }
    }
    if defined.iter().all(|&d| d) {
        return;
    }
    let mut map = vec![Reg(0); func.kinds.len()];
    let mut new_kinds = Vec::with_capacity(func.kinds.len());
    for (old_idx, kind) in func.kinds.drain(..).enumerate() {
        if defined[old_idx] {
            let ni = new_kinds.len();
            map[old_idx] = Reg(ni);
            new_kinds.push(kind);
        }
    }
    func.kinds = new_kinds;
    for p in &mut func.parameters {
        *p = map[p.0];
    }
    for b in &mut func.blocks {
        for op in &mut b.operations {
            remap_reg_in_op(op, &map);
        }
        match &mut b.exit {
            Some(Exit::Branch { condition, .. }) => *condition = map[condition.0],
            Some(Exit::Return(r)) => *r = map[r.0],
            Some(Exit::ReturnCaptured { reply, values }) => {
                if let Some(r) = reply { *r = map[r.0]; }
                for v in values { *v = map[v.0]; }
            }
            _ => {}
        }
    }
}
