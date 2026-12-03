use super::*;
use crate::jit_fuel::Reduction;
use crate::resumable_jit::Host;
use celc_mir::vector_liveness::VectorPlan;

pub(super) struct Update {
    pub(super) transfer: super::transfer::Transfer,
    op: Op,
    reduction: Reduction,
    fixed: bool,
}

impl Update {
    pub(super) fn native(&self, views: &[ViewSpec]) -> bool {
        if let Some(item) = self.transfer.pushes_record() {
            // A projected item points at a borrowed row until window exit;
            // the managed checkpoint will see its materialized value.
            !views
                .iter()
                .any(|v| v.reg == item && matches!(v.kind, ViewKind::RecordTarget(_)))
        } else {
            self.fixed && (self.transfer.writes_map() || self.transfer.inserts() || self.transfer.pops() || self.transfer.allowed(views))
        }
    }

    pub(super) fn prepare(
        f: &Function,
        vectors: Option<&VectorPlan>,
        block: usize,
        pc: usize,
        op: &Op,
    ) -> Option<Self> {
        let plan = vectors?;
        let (source, dest, fixed) = match *op {
            Op::MapPut { source, dest, key, .. } | Op::MapRemove { source, updated: dest, key, .. }
                if plan.moves_update_source(block, pc) && matches!(f.kinds[source.0].map_parts(), Ok((ValueShape::U64, ValueShape::U64 | ValueShape::Bool))) => {
                (source, dest, crate::eval::fixed_scalar(&f.kinds[key.0]))
            }
            Op::VecPush {
                source,
                dest,
                value,
            } if plan.moves_push_source(block, pc) || plan.moves_update_source(block, pc) => {
                (source, dest, crate::eval::fixed_scalar(&f.kinds[value.0]))
            }
            Op::VecPop {
                source,
                updated: dest,
                ..
            } if plan.moves_update_source(block, pc)
                && matches!(&f.kinds[source.0], ValueShape::Vector(elem) if crate::eval::fixed_scalar(elem)) =>
            {
                (source, dest, true)
            }
            Op::VecInsert {
                source,
                dest,
                value,
                ..
            } if plan.moves_update_source(block, pc)
                && Payload::from_shape(&f.kinds[value.0]).is_some() =>
            {
                (source, dest, crate::eval::fixed_scalar(&f.kinds[value.0]))
            }
            Op::WithIndex {
                source,
                dest,
                value,
                ..
            }
            | Op::BinaryPush {
                source,
                dest,
                value,
            } if plan.moves_update_source(block, pc) => {
                (source, dest, crate::eval::fixed_scalar(&f.kinds[value.0]))
            }
            _ => return None,
        };
        let reduction = Reduction::owned_update(f, op);
        Some(Self {
            fixed,
            transfer: super::transfer::Transfer::update(
                source,
                dest,
                op,
                f,
                reduction,
            ),
            op: op.clone(),
            reduction,
        })
    }
}

impl Kernel {
    pub(crate) fn needs_checkpoint(&self, pc: Cursor) -> bool {
        if pc.entered {
            return !self.updates.is_empty() && self.updates.contains_key(&(pc.block, pc.next_op));
        }
        self.blocks[pc.block]
            .as_ref()
            .and_then(|b| b.view_phi_preds.as_ref())
            .is_some_and(|preds| pc.predecessor.is_some_and(|p| !preds.contains(&p)))
    }

    pub(crate) fn try_checkpoint(
        &self,
        host: &mut impl Host,
        quantum: &mut u32,
    ) -> Result<bool, Fault> {
        let m = host.machine();
        if !m.cursor.entered {
            let Some(vectors) = m.vectors.clone() else {
                return Ok(false);
            };
            let Some(edge) = m
                .cursor
                .predecessor
                .and_then(|p| vectors.phi_edge(m.cursor.block, p))
            else {
                return Ok(false);
            };
            let cost = self.blocks[m.cursor.block].as_ref().unwrap().entry_cost;
            let spent = host.before(None, Some(cost))?;
            *quantum = quantum.saturating_sub(spent);
            host.machine().enter_phi_edge(edge)?;
            host.after()?;
            return Ok(true);
        }
        let update = &self.updates[&(m.cursor.block, m.cursor.next_op)];
        let Some(change) = update.transfer.change(&m.registers) else {
            return Ok(false);
        };
        // Updating a moved register can change both backing pointers and memory
        // accounting. All native view borrows end before this checkpoint.
        let spent = host.before(Some(&update.op), Some(update.reduction))?;
        *quantum = quantum.saturating_sub(spent);
        let m = host.machine();
        if let Op::VecPush {
            source,
            dest,
            value,
        } = update.op
        {
            m.push_vector(dest, source, value, true)?;
        } else {
            let value = change.operand().map(|r| m.read(r)).transpose()?;
            let mut container = m.take_return(update.transfer.source)?;
            change.apply(&mut container, value);
            m.store(update.transfer.dest, container)?;
        }
        m.cursor.next_op += 1;
        host.after()?;
        #[cfg(test)]
        test_counters::MANAGED_UPDATES.set(test_counters::MANAGED_UPDATES.get() + 1);
        Ok(true)
    }
}
