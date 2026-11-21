//! Physical scalar slots for verified ordinary MIR. Owned registers keep
//! their original slots. Coalescing changes neither SSA nor its logical cost.
use std::collections::HashSet;

use super::eval_scalars::ScalarKind;
use ucellc_mir::nested::{defined_register_iter, operand_iter, Exit, Function, Op, Reg};

const MAX_WORK: usize = 1 << 20;

#[derive(Default)]
pub(super) struct ScalarRegisters {
    slots: Box<[Reg]>,
}

impl ScalarRegisters {
    pub fn get(&self, reg: Reg) -> Reg {
        self.slots.get(reg.0).copied().unwrap_or(reg)
    }

    pub fn build(function: &Function) -> Self {
        // Session outputs live in a side table. Their caller uses the
        // original slots, so the coalescer only sees ordinary functions.
        Self::try_build(function).unwrap_or_default()
    }

    fn try_build(function: &Function) -> Option<Self> {
        let scalar = |reg: Reg| ScalarKind::of(&function.kinds[reg.0]).is_some();
        if !function.blocks.iter().any(|block| matches!(block.operations.first(), Some(Op::Phi { .. }))) {
            return None;
        }

        let mut work = 0;
        let mut blocks: Vec<BlockLiveness> = (0..function.blocks.len())
            .map(|_| BlockLiveness::default())
            .collect();
        for (index, block) in function.blocks.iter().enumerate() {
            let live = &mut blocks[index];
            for op in &block.operations {
                if !matches!(op, Op::Phi { .. }) {
                    for reg in operand_iter(op).filter(|reg| scalar(*reg)) {
                        if !live.defs.contains(&reg) {
                            live.uses.insert(reg);
                        }
                    }
                }
                live.defs.extend(defined_register_iter(op).filter(|reg| scalar(*reg)));
            }
            match block.exit.as_ref()? {
                Exit::Return(reg) if scalar(*reg) => {
                    live.exit_use = Some(*reg);
                }
                Exit::Branch { condition, yes, no } => {
                    live.exit_use = Some(*condition);
                    live.successors = [Some(yes.0), Some(no.0)];
                }
                Exit::Jump(target) => live.successors[0] = Some(target.0),
                Exit::ReturnCaptured { .. } => return None,
                _ => {}
            }
            if let Some(reg) = live.exit_use {
                if !live.defs.contains(&reg) {
                    live.uses.insert(reg);
                }
            }
        }
        let mut candidates = Vec::new();
        for (index, block) in function.blocks.iter().enumerate() {
            let mut edges = std::collections::HashMap::<usize, Vec<(Reg, Reg)>>::new();
            for op in &block.operations {
                let Op::Phi { dest, sources } = op else { break };
                if scalar(*dest) {
                    for (from, src) in sources {
                        spend(&mut work, 1)?;
                        if src != dest {
                            candidates.push((*src, *dest));
                        }
                        edges.entry(from.0).or_default().push((*src, *dest));
                    }
                }
            }
            for (from, assignments) in edges {
                blocks[from].phi_uses.extend(assignments.iter().map(|(src, _)| *src));
                blocks[index].incoming.push(assignments);
            }
        }
        if candidates.is_empty() {
            return None;
        }

        let mut live_in = vec![HashSet::new(); blocks.len()];
        let mut live_out = live_in.clone();
        loop {
            let mut changed = false;
            for (index, block) in blocks.iter().enumerate().rev() {
                let mut out = block.phi_uses.clone();
                for successor in block.successors.into_iter().flatten() {
                    spend(&mut work, live_in[successor].len())?;
                    out.extend(live_in[successor].iter().copied());
                }
                spend(&mut work, 1 + block.uses.len() + out.len())?;
                let mut input = block.uses.clone();
                input.extend(out.iter().copied().filter(|reg| !block.defs.contains(reg)));
                changed |= input != live_in[index];
                live_in[index] = input;
                live_out[index] = out;
            }
            if !changed {
                break;
            }
        }

        let mut graph = vec![HashSet::new(); function.kinds.len()];
        // Parameter initialization writes every supplied parameter, even a
        // dead one. Assign it a distinct slot from the other parameters.
        let params = function.parameters.iter().copied().filter(|reg| scalar(*reg));
        for (a, b) in params.clone().enumerate() {
            for other in params.clone().skip(a + 1) {
                interfere(&mut graph, &mut work, b, other)?;
            }
        }
        for (index, block) in function.blocks.iter().enumerate() {
            let live = &mut live_out[index];
            live.extend(blocks[index].exit_use);
            for op in block.operations.iter().rev() {
                if matches!(op, Op::Phi { .. }) {
                    break;
                }
                for def in defined_register_iter(op).filter(|reg| scalar(*reg)) {
                    for &other in live.iter() {
                        interfere(&mut graph, &mut work, def, other)?;
                    }
                    live.remove(&def);
                }
                live.extend(operand_iter(op).filter(|reg| scalar(*reg)));
            }
            for op in &block.operations {
                let Op::Phi { dest, .. } = op else { break };
                if scalar(*dest) {
                    for &other in live.iter() {
                        interfere(&mut graph, &mut work, *dest, other)?;
                    }
                }
            }
            // Prevent introducing new parallel-copy cycles. The generic
            // ownership path already stages cycles in the original SSA.
            for edge in &blocks[index].incoming {
                for (position, &(_, dest)) in edge.iter().enumerate() {
                    for &(other_src, other_dest) in &edge[position + 1..] {
                        interfere(&mut graph, &mut work, dest, other_dest)?;
                        interfere(&mut graph, &mut work, dest, other_src)?;
                    }
                    for &(other_src, _) in &edge[..position] {
                        interfere(&mut graph, &mut work, dest, other_src)?;
                    }
                }
            }
        }

        let mut classes = Classes::new(graph.len());
        for (src, dest) in candidates {
            classes.try_merge(src, dest, &graph, &mut work)?;
        }
        let slots = (0..graph.len()).map(|reg| Reg(classes.root(reg))).collect::<Box<[_]>>();
        slots.iter().enumerate().any(|(index, reg)| index != reg.0)
            .then_some(Self { slots })
    }
}

#[derive(Default)]
struct BlockLiveness {
    uses: HashSet<Reg>,
    defs: HashSet<Reg>,
    successors: [Option<usize>; 2],
    exit_use: Option<Reg>,
    phi_uses: HashSet<Reg>,
    incoming: Vec<Vec<(Reg, Reg)>>,
}

fn spend(work: &mut usize, amount: usize) -> Option<()> {
    *work += amount;
    (*work <= MAX_WORK).then_some(())
}

fn interfere(graph: &mut [HashSet<Reg>], work: &mut usize, a: Reg, b: Reg) -> Option<()> {
    spend(work, 1)?;
    if a != b {
        graph[a.0].insert(b);
        graph[b.0].insert(a);
    }
    Some(())
}

struct Classes {
    parent: Vec<usize>,
    members: Vec<Vec<usize>>,
}

impl Classes {
    fn new(count: usize) -> Self {
        Self { parent: (0..count).collect(), members: (0..count).map(|index| vec![index]).collect() }
    }

    fn root(&self, mut index: usize) -> usize {
        while self.parent[index] != index {
            index = self.parent[index];
        }
        index
    }

    fn try_merge(
        &mut self,
        a: Reg,
        b: Reg,
        graph: &[HashSet<Reg>],
        work: &mut usize,
    ) -> Option<()> {
        let (mut a, mut b) = (self.root(a.0), self.root(b.0));
        if a == b {
            return Some(());
        }
        if self.members[a].len() > self.members[b].len() {
            std::mem::swap(&mut a, &mut b);
        }
        for &member in &self.members[a] {
            spend(work, 1 + graph[member].len())?;
            if graph[member].iter().any(|reg| self.root(reg.0) == b) {
                return Some(());
            }
        }
        self.parent[a] = b;
        let members = std::mem::take(&mut self.members[a]);
        self.members[b].extend(members);
        Some(())
    }
}
