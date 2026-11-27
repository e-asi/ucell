//! Last-use information for the verified Typed MIR backends.
//! Native code tracks reusable heap buffers; the interpreter tracks every
//! owned (non-copy) register. A Phi uses its incoming register on the
//! corresponding predecessor edge, before replacing any destination.
use crate::nested::{self, operand_iter, Exit, Function, Op, Reg};
use crate::sum_layout::ValueShape;
use std::collections::{HashMap, HashSet};

mod private_vec;
pub use private_vec::private_vec_resets;

/// Index reads reached solely through the true edge of `i < len(v)`.
/// Require identical SSA operands and an unsigned index. The direct Len
/// definition dominates the guard and observes the same immutable value.
pub fn guarded_indices(f: &Function) -> HashMap<Reg, Reg> {
    let mut definitions = vec![None; f.kinds.len()];
    let mut predecessors = vec![0usize; f.blocks.len()];
    for block in &f.blocks {
        for op in &block.operations {
            for r in nested::defined_register_iter(op) { definitions[r.0] = Some(op); }
        }
        match block.exit {
            Some(Exit::Jump(to)) => predecessors[to.0] += 1,
            Some(Exit::Branch { yes, no, .. }) => { predecessors[yes.0] += 1; predecessors[no.0] += 1; }
            _ => {}
        }
    }
    let mut guards = HashMap::new();
    for block in &f.blocks {
        let Some(Exit::Branch { condition, yes, .. }) = block.exit else { continue };
        if yes.0 == 0 || predecessors[yes.0] != 1 { continue; }
        let Some(Op::Binary { op: nested::Binary::Less, left, right, .. }) = definitions[condition.0] else { continue };
        let Some(Op::Len { source: vector, .. }) = definitions[right.0] else { continue };
        if f.kinds[left.0] != ValueShape::U64 || !matches!(f.kinds[vector.0], ValueShape::Vector(_) | ValueShape::Binary) {
            continue;
        }
        for op in &f.blocks[yes.0].operations {
            if let Op::Index { dest, source, index } = op {
                if source == vector && index == left { guards.insert(*dest, *right); }
            }
        }
    }
    guards
}

/// The owned operand an update or copy consumes to build its result.
pub fn updated_source(op: &Op) -> Option<Reg> {
    match op {
        Op::WithIndex { source, .. }
        | Op::WithField { source, .. }
        | Op::MapPut { source, .. }
        | Op::MapRemove { source, .. }
        | Op::BinaryPush { source, .. }
        | Op::VecFrom { source, .. }
        | Op::VecPush { source, .. }
        | Op::VecInsert { source, .. }
        | Op::VecReserve { source, .. }
        | Op::VecClear { source, .. }
        | Op::VecExtend { source, .. }
        | Op::VecTruncate { source, .. }
        | Op::VecReverse { source, .. }
        | Op::VecSwap { source, .. }
        | Op::VecPop { source, .. }
        | Op::VecRemove { source, .. }
        | Op::Clone { source, .. }
        | Op::VecClone { source, .. }
        | Op::TextClone { source, .. } => Some(*source),
        Op::TextConcat { left, .. } | Op::BinaryConcat { left, .. } => Some(*left),
        _ => None,
    }
}

fn native_update_source(function: &Function, op: &Op, reuse_heap_updates: bool) -> Option<Reg> {
    match op {
        Op::VecPush { source, .. } => Some(*source),
        Op::VecInsert { source, .. } if reuse_heap_updates => Some(*source),
        Op::WithIndex { source, .. }
            if reuse_heap_updates && matches!(function.kinds[source.0], ValueShape::Vector(_)) =>
        {
            Some(*source)
        }
        Op::TextConcat { left, .. }
            if reuse_heap_updates && function.kinds[left.0] == ValueShape::HeapText =>
        {
            Some(*left)
        }
        Op::BinaryPush { source, .. } | Op::BinaryConcat { left: source, .. } if reuse_heap_updates => Some(*source),
        Op::MapPut { source, .. } | Op::MapRemove { source, .. } if reuse_heap_updates => Some(*source),
        _ => None,
    }
}

#[derive(Clone, Copy)]
pub enum Transfer {
    Copy,
    Move,
}
#[derive(Clone, Copy)]
pub struct Phi {
    pub dest: Reg,
    pub source: Reg,
    pub transfer: Transfer,
}

pub struct PhiEdge {
    pub assignments: Vec<Phi>,
    pub requires_staging: bool,
}

#[derive(Default)]
pub struct VectorPlan {
    phis: HashMap<(usize, usize), PhiEdge>,
    pushes: HashSet<(usize, usize)>,
    updates: HashSet<(usize, usize)>,
    retire: HashMap<(usize, usize), Vec<Reg>>,
}

impl VectorPlan {
    pub fn phi_edge(&self, block: usize, predecessor: usize) -> Option<&PhiEdge> {
        self.phis.get(&(block, predecessor))
    }

    pub fn moves_push_source(&self, block: usize, operation: usize) -> bool {
        self.pushes.contains(&(block, operation))
    }

    /// The operation's `updated_source` is dead afterwards and is not
    /// another operand of the same operation, so it may be taken instead of copied.
    pub fn moves_update_source(&self, block: usize, operation: usize) -> bool {
        self.updates.contains(&(block, operation))
    }

    pub fn build(function: &Function, retained: Option<&HashMap<usize, Vec<Reg>>>) -> Option<Self> {
        Self::analyze(function, retained, false, false)
    }

    pub fn for_native(function: &Function, reuse_heap_updates: bool) -> Option<Self> {
        Self::analyze(function, None, true, reuse_heap_updates)
    }

    pub fn dead_slots_for_native_update(&self, block: usize, operation: usize) -> Option<&[Reg]> {
        self.retire.get(&(block, operation)).map(Vec::as_slice)
    }

    fn analyze(
        function: &Function,
        retained: Option<&HashMap<usize, Vec<Reg>>>,
        native: bool,
        reuse_heap_updates: bool,
    ) -> Option<Self> {
        let tracked = function
            .kinds
            .iter()
            .map(|kind| {
                if native {
                    matches!(kind, ValueShape::Vector(_))
                        || (reuse_heap_updates
                            && matches!(kind, ValueShape::HeapText | ValueShape::Binary | ValueShape::Map(_)))
                } else {
                    !kind.is_copy_value()
                }
            })
            .collect::<Vec<_>>();
        if !tracked.iter().any(|tracked| *tracked) {
            return None;
        }
        let is_tracked = |reg: Reg| tracked[reg.0];
        let count = function.blocks.len();
        let mut blocks = (0..count).map(|_| BlockUses::default()).collect::<Vec<_>>();
        let mut incoming = vec![Vec::new(); count];
        for (index, block) in function.blocks.iter().enumerate() {
            let BlockUses {
                defs,
                uses,
                successors,
                exit,
                ..
            } = &mut blocks[index];
            for op in &block.operations {
                if let Op::Phi { dest, sources } = op {
                    for (predecessor, source) in sources {
                        incoming[index].push((predecessor.0, *dest, *source));
                    }
                } else {
                    uses.extend(
                        operand_iter(op).filter(|reg| is_tracked(*reg) && !defs.contains(reg)),
                    );
                }
                defs.extend(nested::defined_register_iter(op).filter(|reg| is_tracked(*reg)));
            }
            match block.exit.as_ref().expect("verified terminator") {
                Exit::Jump(target) => successors.push(target.0),
                Exit::Branch { yes, no, .. } => successors.extend([yes.0, no.0]),
                Exit::Return(reg) if is_tracked(*reg) => {
                    exit.insert(*reg);
                }
                Exit::ReturnCaptured { reply, values } => exit.extend(
                    reply
                        .iter()
                        .chain(values)
                        .copied()
                        .filter(|reg| is_tracked(*reg)),
                ),
                _ => {}
            }
            if let Some(returned) = retained.and_then(|sites| sites.get(&index)) {
                exit.extend(returned.iter().copied().filter(|reg| is_tracked(*reg)));
            }
            uses.extend(exit.iter().copied().filter(|reg| !defs.contains(reg)));
        }
        let mut plan = Self::default();
        let buffer_slots = if native {
            function
                .kinds
                .iter()
                .enumerate()
                .map(|(index, _)| Reg(index))
                .filter(|reg| is_tracked(*reg))
                .collect()
        } else {
            Vec::new()
        };
        for (block, entries) in incoming.into_iter().enumerate() {
            for (from, dest, source) in entries {
                plan.phis
                    .entry((block, from))
                    .or_insert_with(|| PhiEdge {
                        assignments: Vec::new(),
                        requires_staging: true,
                    })
                    .assignments
                    .push(Phi {
                        dest,
                        source,
                        transfer: Transfer::Copy,
                    });
            }
        }
        // Solve live-in/live-out using the actual Phi operands on each edge.
        // Very large graphs can use the conservative copy path.
        let mut live_in = vec![HashSet::new(); count];
        let mut live_out = live_in.clone();
        let mut work = 0usize;
        loop {
            let mut changed = false;
            for (index, block) in blocks.iter().enumerate().rev() {
                let mut out = HashSet::new();
                for &successor in &block.successors {
                    out.extend(live_in[successor].iter().copied());
                    out.extend(
                        plan.phi_edge(successor, index)
                            .into_iter()
                            .flat_map(|edge| &edge.assignments)
                            .map(|phi| phi.source)
                            .filter(|reg| is_tracked(*reg)),
                    );
                }
                let mut entry = block.uses.clone();
                entry.extend(out.iter().copied().filter(|reg| !block.defs.contains(reg)));
                work = work.saturating_add(1 + entry.len() + out.len());
                if work > 4_194_304 {
                    return Some(plan);
                }
                changed |= entry != live_in[index];
                live_in[index] = entry;
                live_out[index] = out;
            }
            if !changed {
                break;
            }
        }
        for (index, block) in function.blocks.iter().enumerate() {
            let live = &mut live_out[index];
            live.extend(&blocks[index].exit);
            for (operation, op) in block.operations.iter().enumerate().rev() {
                if matches!(op, Op::Phi { .. }) {
                    break;
                }
                for reg in nested::defined_register_iter(op) {
                    live.remove(&reg);
                }
                if native {
                    if let Some(source) = native_update_source(function, op, reuse_heap_updates) {
                        let operands = operand_iter(op).collect::<Vec<_>>();
                        if !live.contains(&source)
                            && operands.iter().filter(|reg| **reg == source).count() == 1
                        {
                            work = work.saturating_add(buffer_slots.len());
                            if work <= 4_194_304 {
                                let shape = &function.kinds[source.0];
                                let dead = buffer_slots
                                    .iter()
                                    .copied()
                                    .filter(|slot| {
                                        let slot_shape = &function.kinds[slot.0];
                                        (slot_shape == shape
                                            || (matches!(op, Op::VecPush { .. })
                                                && matches!(slot_shape, ValueShape::Vector(_))))
                                            && !operands.contains(slot)
                                            && !live.contains(slot)
                                    })
                                    .collect();
                                plan.retire.insert((index, operation), dead);
                            }
                        }
                    }
                } else {
                    if let Op::VecPush { source, value, .. } = op {
                        if source != value && !live.contains(source) {
                            plan.pushes.insert((index, operation));
                        }
                    }
                    if let Some(source) = updated_source(op) {
                        if is_tracked(source)
                            && !live.contains(&source)
                            && operand_iter(op).filter(|reg| *reg == source).count() == 1
                        {
                            plan.updates.insert((index, operation));
                        }
                    }
                }
                live.extend(operand_iter(op).filter(|reg| is_tracked(*reg)));
            }
        }
        for ((block, _), edge) in &mut plan.phis {
            let group = &mut edge.assignments;
            // A register overwritten by a Phi contributes its old value to
            // the parallel group only. Self-edges must keep the original.
            let overwritten: HashSet<_> = group
                .iter()
                .filter(|phi| phi.source != phi.dest)
                .map(|phi| phi.dest)
                .collect();
            edge.requires_staging = group
                .iter()
                .any(|phi| phi.source != phi.dest && overwritten.contains(&phi.source));
            let mut readers = HashMap::new();
            for phi in group.iter() {
                *readers.entry(phi.source).or_insert(0usize) += 1;
            }
            for phi in group {
                if is_tracked(phi.source)
                    && phi.source != phi.dest
                    && readers[&phi.source] == 1
                    && (!live_out[*block].contains(&phi.source)
                        || overwritten.contains(&phi.source))
                {
                    phi.transfer = Transfer::Move;
                }
            }
        }
        Some(plan)
    }
}

#[derive(Default)]
struct BlockUses {
    defs: HashSet<Reg>,
    uses: HashSet<Reg>,
    exit: HashSet<Reg>,
    successors: Vec<usize>,
}
