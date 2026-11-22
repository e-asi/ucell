//! Edge plans for verified ordinary MIR. Original predecessors and logical
//! costs survive even when the interpreter skips physical dispatches.
use std::collections::{HashMap, HashSet};
use std::mem::size_of;

use ucellc_mir::{
    nested::{Exit, Function, Op, Reg},
    sum_layout::Value,
    vector_liveness::VectorPlan,
};

use super::eval::VECTOR_PHI_SLOT_BYTES;
use super::eval_registers::ScalarRegisters;
use super::eval_scalars::{RegisterSlot, ScalarKind};
use super::Cursor;

pub(super) const STAGED_SLOTS: usize = 8;
const MAX_EMPTY_JUMPS: u64 = 16;

pub(super) struct ScalarPhi {
    pub assignments: Vec<(Reg, Reg)>,
    pub count: usize,
    pub fuel: u64,
    pub scratch: usize,
    pub stages: bool,
}

impl ScalarPhi {
    pub fn apply(&self, slots: &mut [RegisterSlot]) {
        if self.stages {
            let mut previous = [RegisterSlot::default(); STAGED_SLOTS];
            for (slot, (source, _)) in previous.iter_mut().zip(&self.assignments) {
                *slot = slots[source.0];
            }
            for (slot, (_, target)) in previous.into_iter().zip(&self.assignments) {
                slots[target.0] = slot;
            }
        } else {
            for &(source, target) in &self.assignments {
                slots[target.0] = slots[source.0];
            }
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct EmptyJumps {
    pub cursor: Cursor,
    pub fuel: u64,
}

#[derive(Default)]
pub(super) struct Flow {
    phis: Vec<Vec<(usize, ScalarPhi)>>,
    jumps: Vec<Option<EmptyJumps>>,
}

impl Flow {
    pub fn build(
        function: &Function,
        prepare_scalar_phis: bool,
        vectors: Option<&VectorPlan>,
        registers: &ScalarRegisters,
    ) -> Self {
        let jumps = (0..function.blocks.len())
            .map(|start| {
                let mut block = start;
                let mut predecessor = None;
                let mut fuel = 0;
                for _ in 0..MAX_EMPTY_JUMPS {
                    let current = &function.blocks[block];
                    let Some(Exit::Jump(target)) = current.exit else {
                        break;
                    };
                    if !current.operations.is_empty() {
                        break;
                    }
                    predecessor = Some(block);
                    block = target.0;
                    // One logical step and one fuel unit each for entry and jump.
                    fuel += 2;
                }
                (fuel != 0).then_some(EmptyJumps {
                    cursor: Cursor {
                        block,
                        predecessor,
                        entered: false,
                        next_op: 0,
                    },
                    fuel,
                })
            })
            .collect();
        let mut phis = Vec::new();
        if prepare_scalar_phis {
            for (block_index, block) in function.blocks.iter().enumerate() {
                let mut incoming = HashMap::<usize, Vec<(Reg, Reg)>>::new();
                let mut count = 0;
                for op in &block.operations {
                    let Op::Phi { dest, sources } = op else { break };
                    if vectors.is_none() && ScalarKind::of(&function.kinds[dest.0]).is_none() {
                        incoming.clear();
                        break;
                    }
                    count += 1;
                    for (from, source) in sources {
                        if source != dest {
                            incoming.entry(from.0).or_default().push((*source, *dest));
                        } else {
                            incoming.entry(from.0).or_default();
                        }
                    }
                }
                phis.push(
                    incoming
                        .into_iter()
                        .filter_map(|(from, assignments)| {
                            if assignments.iter().any(|&(_, target)| {
                                ScalarKind::of(&function.kinds[target.0]).is_none()
                            }) {
                                return None;
                            }
                            let (fuel, scratch) = if vectors
                                .and_then(|plan| plan.phi_edge(block_index, from))
                                .is_some()
                            {
                                // The ownership path charges only changed inputs
                                // but reserves scratch for the entire group.
                                (
                                    4 * assignments.len() as u64 + 1,
                                    4 * assignments.len() * size_of::<Value>()
                                        + count * VECTOR_PHI_SLOT_BYTES,
                                )
                            } else {
                                // Generic Phi entry charges every source.
                                (4 * count as u64 + 1, 5 * count * size_of::<Value>())
                            };
                            let assignments = assignments.into_iter()
                                .map(|(source, target)| (registers.get(source), registers.get(target)))
                                .filter(|(source, target)| source != target)
                                .collect::<Vec<_>>();
                            let targets: HashSet<_> =
                                assignments.iter().map(|&(_, target)| target).collect();
                            let stages = assignments
                                .iter()
                                .any(|&(source, _)| targets.contains(&source));
                            if stages && assignments.len() > STAGED_SLOTS {
                                return None;
                            }
                            Some((
                                from,
                                ScalarPhi {
                                    assignments,
                                    count,
                                    stages,
                                    fuel,
                                    scratch,
                                },
                            ))
                        })
                        .collect(),
                );
            }
        }
        Self { phis, jumps }
    }

    pub fn scalar_phi(&self, block: usize, predecessor: usize) -> Option<&ScalarPhi> {
        self.phis
            .get(block)?
            .iter()
            .find(|(from, _)| *from == predecessor)
            .map(|(_, phi)| phi)
    }

    pub fn empty_jumps(&self, block: usize) -> Option<EmptyJumps> {
        self.jumps.get(block).copied().flatten()
    }
}
