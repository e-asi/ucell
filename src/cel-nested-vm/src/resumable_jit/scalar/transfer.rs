use super::*;
use celc_mir::vector_liveness::{Transfer as Ownership, VectorPlan};

/// Metadata embedded by address in the code. Its owning Vec or HashMap is
/// frozen before code generation and kept alive by the compiled Kernel.
pub(super) struct Transfer {
    pub(super) source: Reg,
    pub(super) dest: Reg,
    view_mask: u64,
    action: Action,
}
enum Action {
    Phi {
        base: u64,
        dynamic: bool,
        result: bool,
    },
    Push(Reg),
    PushRecord(Reg, usize),
    Pop {
        result: Reg,
        option_view: Option<u8>,
    },
    Map(lookup::Write),
    Byte(Reg),
    Insert {
        index: Reg,
        value: Reg,
    },
    Replace {
        index: Reg,
        value: Reg,
        reduction: crate::jit_fuel::Reduction,
    },
}

pub(super) enum Change {
    Move,
    Push(Reg),
    Byte(u8),
    Insert(usize, Reg),
    Replace(usize, Reg),
}
impl Change {
    pub(super) fn operand(&self) -> Option<Reg> {
        match *self {
            Self::Push(r) | Self::Replace(_, r) | Self::Insert(_, r) => Some(r),
            _ => None,
        }
    }
    pub(super) fn apply(self, container: &mut Value, value: Option<Value>) {
        match (self, container) {
            (Self::Move, _) => (),
            (Self::Push(_), Value::Vector { elements, .. }) => elements.push(value.unwrap()),
            (Self::Insert(i, _), Value::Vector { elements, .. }) => {
                elements.insert(i, value.unwrap())
            }
            (Self::Byte(b), Value::Bytes(bytes)) => bytes.push(b),
            (
                Self::Replace(i, _),
                Value::Vector { elements, .. },
            ) => elements.make_mut()[i] = value.unwrap(),
            (
                Self::Replace(i, _),
                Value::Array(elements) | Value::Slice(elements),
            ) => elements[i] = value.unwrap(),
            _ => unreachable!("checked collection transfer"),
        }
    }
}
impl Transfer {
    pub(super) fn change(&self, regs: &[Option<Value>]) -> Option<Change> {
        let container = regs[self.source.0].as_ref()?;
        let number = |r: Reg| match regs[r.0].as_ref()? {
            Value::U64(n) => usize::try_from(*n).ok(),
            Value::I64(n) => usize::try_from(*n).ok(),
            _ => None,
        };
        match (&self.action, container) {
            (Action::Phi { .. }, _) => Some(Change::Move),
            (Action::Push(r) | Action::PushRecord(r, _), Value::Vector { elements, capacity })
                if elements.is_unique() && elements.len() < *capacity && elements.len() < elements.capacity() =>
            {
                Some(Change::Push(*r))
            }
            (Action::Insert { index, value }, Value::Vector { elements, capacity })
                if elements.is_unique() && elements.len() < *capacity && elements.len() < elements.capacity() =>
            {
                let i = number(*index)?;
                (i <= elements.len()).then_some(Change::Insert(i, *value))
            }
            (Action::Byte(r), Value::Bytes(bytes))
                if bytes.len() < bytes.capacity()
                    && bytes.len() < celc_mir::sum_layout::max_heap_bytes() =>
            {
                Some(Change::Byte(u8::try_from(number(*r)?).ok()?))
            }
            (
                Action::Replace { index, value, .. },
                Value::Vector { elements, .. },
            ) if elements.is_unique() => {
                let i = number(*index)?;
                if i >= elements.len() {
                    return None;
                }
                Some(Change::Replace(i, *value))
            }
            (
                Action::Replace { index, value, .. },
                Value::Array(elements) | Value::Slice(elements),
            ) => {
                let i = number(*index)?;
                if i >= elements.len() {
                    return None;
                }
                Some(Change::Replace(i, *value))
            }
            _ => None,
        }
    }

    pub(super) fn update(source: Reg, dest: Reg, op: &Op, f: &Function, reduction: crate::jit_fuel::Reduction) -> Self {
        let action = match *op {
            Op::VecPush { value, .. } => {
                record::flat_width(&f.kinds[value.0]).map_or(Action::Push(value), |n| Action::PushRecord(value, n))
            }
            Op::VecPop { dest: result, .. } => Action::Pop { result, option_view: None },
            Op::MapPut { key, value, .. } => Action::Map(lookup::Write::Put { key, value, limit: f.kinds[source.0].sequence_capacity().expect("verified map shape") }),
            Op::MapRemove { key, dest, .. } => Action::Map(lookup::Write::Remove { key, result: dest, option_view: None }),
            Op::VecInsert { index, value, .. } => Action::Insert { index, value },
            Op::BinaryPush { value, .. } => Action::Byte(value),
            Op::WithIndex { index, value, .. } => Action::Replace {
                index,
                value,
                reduction,
            },
            _ => unreachable!(),
        };
        Self {
            source,
            dest,
            action,
            view_mask: 0,
        }
    }
    pub(super) fn pushes_record(&self) -> Option<Reg> {
        if let Action::PushRecord(reg, _) = self.action {
            Some(reg)
        } else {
            None
        }
    }
    pub(super) fn inserts(&self) -> bool {
        matches!(self.action, Action::Insert { .. })
    }
    pub(super) fn pops(&self) -> bool {
        matches!(self.action, Action::Pop { .. })
    }
    fn writes_vector(&self) -> bool {
        self.pushes_record().is_some() || self.inserts() || self.pops()
    }
    pub(super) fn writes_map(&self) -> bool { matches!(self.action, Action::Map(_)) }
    pub(super) fn plan_views(&mut self, views: &[ViewSpec]) {
        let removed = match &mut self.action {
            Action::Map(lookup::Write::Remove { result, option_view, .. })
            | Action::Pop { result, option_view } => {
                *option_view = views.iter().position(|v| v.reg == *result && matches!(v.kind, ViewKind::WordOption(_)))
                    .map(|i| u8::try_from(i).expect("at most 64 window views"));
                Some(*result)
            }
            _ => None,
        };
        self.view_mask = views.iter().enumerate().filter(|(_, v)| v.reg == self.source || v.reg == self.dest || (Some(v.reg) == removed && !matches!(v.kind, ViewKind::WordOption(_))))
            .fold(0, |mask, (i, _)| mask | (1u64 << i));
    }
    pub(super) fn allowed(&self, views: &[ViewSpec]) -> bool {
        !views
            .iter()
            .any(|v| v.reg == self.source || v.reg == self.dest)
    }

    pub(super) fn emit(
        &self,
        b: &mut FunctionBuilder,
        met: &Meter,
        ctx: &EmitCtx,
        pc: Option<usize>,
    ) {
        let site = b.ins().iconst(ctx.ptr, self as *const Self as usize as i64);
        let callback = b
            .ins()
            .iconst(ctx.ptr, transfer as *const () as usize as i64);
        let q = b.use_var(met.quantum);
        let fuel = b.use_var(met.fuel);
        let changes_live = self.pushes_record().is_some() || self.writes_map() || self.pops();
        if changes_live {
            let touched = b.use_var(met.touched);
            set(b, met.state, touched, std::mem::offset_of!(Window, touched));
        }
        let call = b
            .ins()
            .call_indirect(ctx.transfer_sig, callback, &[met.state, site, q, fuel]);
        let cost = b.inst_results(call)[0];
        debit_or_retry(b, met, pc, q, fuel, cost);
        if changes_live {
            let touched = at(b, met.state, types::I32, std::mem::offset_of!(Window, touched));
            b.def_var(met.touched, touched);
        }
        if self.writes_vector() && self.view_mask != 0 {
            // Only an outstanding view into a moved register requires publication.
            let present = at(b, met.state, types::I64, std::mem::offset_of!(Window, views_present));
            let borrowed = b.ins().band_imm(present, self.view_mask as i64);
            let publish = b.create_block();
            let next = b.create_block();
            b.ins().brif(borrowed, publish, &[], next, &[]);
            b.switch_to_block(publish);
            met.position(b, Some(pc.unwrap() + 1));
            let rebase = b.ins().iconst(types::I32, i64::from(REBASE));
            b.ins().jump(met.done, &[rebase]);
            b.switch_to_block(next);
        }
    }
}

pub(super) fn debit_or_retry(
    b: &mut FunctionBuilder,
    met: &Meter,
    pc: Option<usize>,
    q: V,
    fuel: V,
    cost: V,
) {
    let failed = b.ins().icmp_imm(IntCC::Equal, cost, -1);
    let retry = b.create_block();
    let done = b.create_block();
    b.ins().brif(failed, retry, &[], done, &[]);
    b.switch_to_block(retry);
    met.position(b, pc);
    let ready = b.ins().iconst(types::I32, i64::from(READY));
    b.ins().jump(met.done, &[ready]);
    b.switch_to_block(done);
    let rem = b.ins().isub(fuel, cost);
    let used = b.ins().ireduce(types::I32, cost);
    let spent = b.ins().umin(q, used);
    let left = b.ins().isub(q, spent);
    b.def_var(met.fuel, rem);
    b.def_var(met.quantum, left);
}

pub(super) fn phi_moves(
    f: &Function,
    block: usize,
    plan: &LoopBlock,
    vectors: &VectorPlan,
    views: &[ViewSpec],
    moved_by_write: &[bool],
) -> Vec<(usize, Transfer)> {
    let Some(Op::Phi { sources, .. }) = f.blocks[block].operations.first() else {
        return Vec::new();
    };
    sources
        .iter()
        .filter_map(|&(pred, _)| {
            let edge = vectors.phi_edge(block, pred.0)?;
            let mut containers = edge.assignments.iter().filter(|p| {
                p.dest != p.source && Payload::from_shape(&f.kinds[p.dest.0]).is_none()
            });
            let phi = containers.next()?;
            if containers.next().is_some() || !matches!(phi.transfer, Ownership::Move) {
                return None;
            }
            let op = f.blocks[block].operations[..plan.phis]
                .iter()
                .find(|op| matches!(op, Op::Phi {dest,..} if *dest == phi.dest))?;
            let mut transfer = Transfer {
                source: phi.source,
                dest: phi.dest,
                view_mask: 0,
                action: Action::Phi {
                    base: plan.entry_cost.base,
                    dynamic: !crate::jit_fuel::fixed_instruction(f, op)
                        && !crate::jit_fuel::scalar_sequence(&f.kinds[phi.dest.0]),
                    result: matches!(f.kinds[phi.dest.0], ValueShape::Result(..)),
                },
            };
            transfer.plan_views(views);
            // Admit the edge returning a written container to the loop header
            // when its read views are inactive. Leave unrelated read loops alone.
            if transfer.view_mask != 0 && !(moved_by_write[phi.source.0] || moved_by_write[phi.dest.0]) {
                return None;
            }
            Some((pred.0, transfer))
        })
        .collect()
}

extern "C" fn transfer(w: &mut Window, site: &Transfer, quantum: u32, remaining: u64) -> u64 {
    let fixed_move = matches!(site.action, Action::Phi { dynamic: false, .. }
        | Action::Replace { reduction: crate::jit_fuel::Reduction { extra: crate::jit_fuel::ExtraCost::InPlaceIndex, .. }, .. });
    if quantum == 0
        || (w.bulk == 0 && !fixed_move && !site.writes_vector() && !site.writes_map())
        || w.options
            .cancel
            .as_ref()
            .is_some_and(|c| c.load(std::sync::atomic::Ordering::Acquire))
    {
        return u64::MAX;
    }
    if !site.writes_vector() && w.views_present & site.view_mask != 0 { return u64::MAX; }
    let regs = unsafe { std::slice::from_raw_parts_mut(w.registers, w.slots) };
    let costs = unsafe { std::slice::from_raw_parts_mut(w.costs, w.slots) };
    if regs[site.dest.0].is_some() || regs[site.source.0].is_none() {
        return u64::MAX;
    }
    if let Action::Map(write) = &site.action {
        let cost = write.apply(w, regs, costs, site.source, site.dest, remaining);
        if cost != u64::MAX { w.invalidated_views |= site.view_mask; }
        return cost;
    }
    if let Action::Pop { result, option_view } = site.action {
        let bytes = costs[site.source.0];
        let cost = 1 + bytes as u64 / 64;
        if cost > remaining || bytes > w.live_bytes { return u64::MAX; }
        let Some(Value::Vector { elements, .. }) = &mut regs[site.source.0] else { return u64::MAX };
        if !elements.is_unique() { return u64::MAX; }
        let non_empty = !elements.is_empty();
        if let Some(last) = elements.last() {
            if !crate::is_scalar_value(last) { return u64::MAX; }
        }
        let result_bytes = (1 + usize::from(non_empty)) * size_of::<Value>();
        let live = w.live_bytes - costs[result.0] + result_bytes;
        if !w.fits_live(live) || (w.bulk == 0 && leaf::commit_controlled(w, cost) == 0) { return u64::MAX; }
        let popped = elements.pop();
        if let Some(view) = option_view.filter(|&i| w.views_present & (1 << i) != 0) {
            let sum = match popped {
                Some(Value::U64(bits)) => WordSum { tag: 1, bits },
                Some(Value::Bool(flag)) => WordSum { tag: 1, bits: u64::from(flag) },
                None => WordSum { tag: 0, bits: 0 },
                _ => {
                    if let Some(v) = popped { elements.push(v); }
                    return u64::MAX;
                }
            };
            unsafe { (*w.views.add(usize::from(view))).sum = sum };
            w.dirty_sums |= 1 << view;
        } else {
            if let Some(view) = option_view { w.invalidated_views |= 1 << view; }
            match (popped, &mut regs[result.0]) {
                (Some(value), Some(Value::Some(previous))) => **previous = value,
                (Some(value), out) => *out = Some(Value::Some(Box::new(value))),
                (None, out) => *out = Some(Value::None),
            }
        }
        costs[result.0] = result_bytes;
        regs[site.dest.0] = regs[site.source.0].take();
        costs[site.dest.0] = std::mem::take(&mut costs[site.source.0]);
        if !w.sequence_proofs.is_empty() {
            w.sequence_proofs[site.source.0] = None;
            w.sequence_proofs[site.dest.0] = None;
        }
        w.update_live(live, bytes);
        w.invalidated_views |= site.view_mask;
        #[cfg(test)]
        test_counters::UPDATES.set(test_counters::UPDATES.get() + 1);
        return cost;
    }
    if let Action::Phi { base, dynamic: false, .. } = site.action {
        if base > remaining { return u64::MAX; }
        if w.bulk == 0 && leaf::commit_controlled(w, base) == 0 { return u64::MAX; }
        regs[site.dest.0] = regs[site.source.0].take();
        if !w.sequence_proofs.is_empty() {
            w.sequence_proofs[site.dest.0] = w.sequence_proofs[site.source.0].take();
        }
        costs[site.dest.0] = std::mem::take(&mut costs[site.source.0]);
        w.input_peak = w.input_peak.max(w.live_bytes);
        w.invalidated_views |= site.view_mask;
        return base;
    }
    let bytes = match site.action {
        Action::Map(_) | Action::Pop { .. } => unreachable!(),
        Action::Phi { .. } => w.live_bytes,
        Action::Push(r) | Action::PushRecord(r, _) | Action::Byte(r) => {
            costs[site.source.0] + costs[r.0]
        }
        Action::Replace { index, value, .. } | Action::Insert { index, value } => {
            costs[site.source.0] + costs[index.0] + costs[value.0]
        }
    };
    let work = 1 + bytes as u64 / 64;
    let cost = match site.action {
        Action::Phi {
            base,
            dynamic,
            result,
        } => {
            base + if !dynamic {
                0
            } else if result {
                1 + costs[site.source.0] as u64 / 64
            } else {
                work
            }
        }
        Action::Replace { .. } if fixed_move => 1,
        _ => work,
    };
    if cost > remaining || bytes > w.live_bytes {
        return u64::MAX;
    }
    let Some(change) = site.change(regs) else {
        return u64::MAX;
    };
    let growth = if let Action::PushRecord(_, width) = site.action {
        // The planned compact view proves a fully initialized, flat record.
        // Its outer slot was already paid for in the vector allocation.
        width * size_of::<Value>()
    } else {
        0
    };
    let live = w.live_bytes + growth;
    if growth != 0 && !w.fits_live(live) { return u64::MAX; }
    let value = match change.operand() {
        Some(r) if site.pushes_record().is_some() => regs[r.0].clone(),
        Some(r) => match regs[r.0].as_ref().filter(|v| crate::is_scalar_value(v)) {
            Some(v) => Some(v.clone()),
            None => return u64::MAX,
        },
        None => None,
    };
    if w.bulk == 0 && leaf::commit_controlled(w, cost) == 0 {
        return u64::MAX;
    }
    let Some(slot) = regs.get_mut(site.source.0).and_then(Option::as_mut) else { return u64::MAX; };
    change.apply(slot, value);
    regs[site.dest.0] = regs[site.source.0].take();
    if !w.sequence_proofs.is_empty() {
        let proof = w.sequence_proofs[site.source.0].take();
        w.sequence_proofs[site.dest.0] = if matches!(site.action, Action::Phi { .. }) { proof } else { None };
    }
    costs[site.dest.0] = std::mem::take(&mut costs[site.source.0]) + growth;
    w.update_live(live, bytes);
    w.invalidated_views |= site.view_mask;
    #[cfg(test)]
    if !matches!(site.action, Action::Phi { .. }) {
        test_counters::UPDATES.set(test_counters::UPDATES.get() + 1);
        if site.inserts() {
            test_counters::INSERTS.set(test_counters::INSERTS.get() + 1);
        }
        if site.pushes_record().is_some() {
            test_counters::RECORD_PUSHES.set(test_counters::RECORD_PUSHES.get() + 1);
        }
    }
    cost
}

/// Index and map length reads that can reach a write need the current register.
/// A later read-only phase keeps its cached buffer or length.
pub(super) fn live_reads(f: &Function, writes: &[u128]) -> Vec<bool> {
    let mut changing = vec![false; f.kinds.len()];
    for (block, body) in f.blocks.iter().enumerate() {
        let mut reachable = None;
        for op in &body.operations {
            let (source, dest) = match *op {
                Op::Index { source, dest, .. } => (source, dest),
                Op::Len { source, dest } if matches!(f.kinds[source.0], ValueShape::Map(_)) => (source, dest),
                _ => continue,
            };
            if writes[source.0] == 0 { continue; }
            let blocks = reachable.get_or_insert_with(|| {
                // Plan::prepare limits kernels to 128 blocks.
                let mut seen = 0u128;
                let mut pending = 1u128 << block;
                while pending != 0 {
                    let next = pending.trailing_zeros() as usize;
                    seen |= 1 << next;
                    let edges = match f.blocks[next].exit {
                        Some(Exit::Jump(to)) => 1 << to.0,
                        Some(Exit::Branch { yes, no, .. }) => (1 << yes.0) | (1 << no.0),
                        _ => 0,
                    };
                    pending = (pending | edges) & !seen;
                }
                seen
            });
            changing[dest.0] = *blocks & writes[source.0] != 0;
        }
    }
    changing
}

/// A changing sequence cannot retain a whole-buffer type proof across writes.
/// Check just the indexed value before loading its scalar payload.
extern "C" fn element<const TYPE: u8>(slot: &Option<Value>, index: u64) -> *const Value {
    let elements: &[Value] = match slot {
        Some(Value::Vector { elements, .. }) => elements.as_slice(),
        Some(Value::Array(elements) | Value::Slice(elements)) => elements.as_slice(),
        _ => return std::ptr::null(),
    };
    let Some(value) = usize::try_from(index).ok().and_then(|i| elements.get(i)) else {
        return std::ptr::null();
    };
    if matches!(
        (TYPE, value),
        (0, Value::U64(_)) | (1, Value::I64(_)) | (2, Value::Bool(_))
    ) {
        value
    } else {
        std::ptr::null()
    }
}

pub(super) fn read_index(
    b: &mut FunctionBuilder,
    ctx: &EmitCtx,
    reg: Reg,
    index: V,
    payload: Payload,
) -> (V, Block) {
    let address = match payload {
        Payload::Unsigned => element::<0> as *const (),
        Payload::Signed => element::<1> as *const (),
        Payload::Bool => element::<2> as *const (),
        _ => unreachable!("unguarded element type"),
    };
    let func = b.ins().iconst(ctx.ptr, address as usize as i64);
    let slot = b
        .ins()
        .iadd_imm(ctx.words, (reg.0 * size_of::<Option<Value>>()) as i64);
    let call = b.ins().call_indirect(ctx.indexed_sig, func, &[slot, index]);
    let value = b.inst_results(call)[0];
    let valid = b.create_block();
    let failed = b.create_block();
    b.ins().brif(value, valid, &[], failed, &[]);
    b.switch_to_block(valid);
    #[cfg(test)]
    count_hit(b, ctx, test_record_index_hit);
    (
        payload.load(b, value, payload.value_offset() as i32),
        failed,
    )
}
