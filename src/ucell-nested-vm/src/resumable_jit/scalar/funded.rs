//! Fully initialized scalar loops. A guard at each loop header covers the
//! longest forward path to the next header. Every taken block still debits its
//! own work and observes cancellation at its original boundaries.
use super::*;

fn targets(exit: &Exit) -> impl Iterator<Item = usize> {
    let edges = match exit {
        Exit::Jump(to) => [Some(to.0), None],
        Exit::Branch { yes, no, .. } => [Some(yes.0), Some(no.0)],
        _ => [None, None],
    };
    edges.into_iter().flatten()
}

struct Region {
    header: Vec<bool>,
    active: Vec<bool>,
    bound: Vec<i64>,
    carries: Vec<Charge>,
}
impl Region {
    fn plan(
        f: &Function,
        plans: &[Option<LoopBlock>],
        register_count: usize,
        reductions: Option<&[u64]>,
    ) -> Option<Self> {
        // Bound code duplication and the number of native values live at entry.
        if register_count > 64 || f.blocks.iter().map(|b| b.operations.len()).sum::<usize>() > 128 {
            return None;
        }
        let eligible = |i: usize| {
            plans[i]
                .as_ref()
                .is_some_and(|p| f.blocks[i].operations.len() - p.phis <= 32)
        };
        let mut header = vec![false; plans.len()];
        for (i, block) in f.blocks.iter().enumerate().filter(|(i, _)| eligible(*i)) {
            for j in targets(block.exit.as_ref().unwrap()) {
                if j <= i && eligible(j) {
                    header[j] = true;
                }
            }
        }
        if !header.iter().any(|&h| h) {
            return None;
        }
        let mut active = header.clone();
        for (i, block) in f.blocks.iter().enumerate() {
            if active[i] {
                for j in targets(block.exit.as_ref().unwrap()) {
                    if eligible(j) {
                        active[j] = true;
                    }
                }
            }
        }
        let mut bound = vec![0; plans.len()];
        for (i, block) in f
            .blocks
            .iter()
            .enumerate()
            .rev()
            .filter(|(i, _)| active[*i])
        {
            let phis = plans[i].as_ref().unwrap().phis;
            let tail = targets(block.exit.as_ref().unwrap())
                .filter(|&j| !header[j])
                .map(|j| bound[j])
                .max()
                .unwrap_or(0);
            bound[i] = (block.operations.len() - phis + 2) as i64 + tail;
        }
        // All predecessors since a header have smaller indices. Carry their common
        // pending charge without touching either native counter. Settle the
        // difference on the incoming edge. At headers and exits settle in full.
        let mut carries = vec![None::<Charge>; plans.len()];
        for (i, block) in f.blocks.iter().enumerate().filter(|(i, _)| active[*i]) {
            let cost = BatchCost {
                reduction: reductions.map(|r| r[i]),
            };
            let phis = plans[i].as_ref().unwrap().phis;
            let total = carries[i]
                .unwrap_or_default()
                .add(cost.total(&block.operations[phis..]));
            for j in targets(block.exit.as_ref().unwrap()).filter(|&j| active[j] && !header[j]) {
                carries[j] = Some(carries[j].map_or(total, |prior| prior.min(total)));
            }
        }
        Some(Self {
            header,
            active,
            bound,
            carries: carries.into_iter().map(Option::unwrap_or_default).collect(),
        })
    }
}

pub(super) fn emit(
    b: &mut FunctionBuilder,
    batches: &BatchEmitter,
    labels: &[Block],
    prev: Variable,
    current: Variable,
    stable: V,
    bulk: V,
) -> Result<Vec<Block>, String> {
    let f = batches.f;
    let plans = batches.plans;
    let file = batches.file;
    let met = batches.meter;
    let mut precise = labels.to_vec();
    let Some(Region {
        header,
        active,
        bound,
        carries,
    }) = Region::plan(f, plans, file.slots.len(), batches.reductions)
    else {
        return Ok(precise);
    };
    let hot: Vec<_> = plans
        .iter()
        .zip(&active)
        .map(|(plan, &enabled)| {
            enabled.then(|| {
                let entry = b.create_block();
                for _ in 0..plan.as_ref().unwrap().phis {
                    b.append_block_param(entry, types::I64);
                }
                entry
            })
        })
        .collect();
    let ingress = b.create_block();
    for i in (0..plans.len()).filter(|&i| header[i]) {
        precise[i] = b.create_block();
        b.switch_to_block(labels[i]);
        let funded = b.ins().band(stable, bulk);
        let q = b.use_var(met.quantum);
        let enough = b
            .ins()
            .icmp_imm(IntCC::UnsignedGreaterThanOrEqual, q, bound[i]);
        let enter = b.ins().band(funded, enough);
        b.ins().brif(enter, ingress, &[], precise[i], &[]);
    }
    b.switch_to_block(ingress);
    for (i, &slot) in file.slots.iter().enumerate() {
        if slot.literal.is_some() {
            continue;
        }
        let v = RegisterFile::variable(i);
        b.declare_var(v, types::I64);
        let value = word(b, file.base, slot);
        b.def_var(v, value);
    }
    let phi_values =
        |b: &mut FunctionBuilder, i: usize, from: Option<usize>| -> Result<Vec<V>, String> {
            let count = plans[i].as_ref().unwrap().phis;
            f.blocks[i].operations[..count]
                .iter()
                .map(|op| {
                    let Op::Phi { sources, .. } = op else {
                        unreachable!()
                    };
                    if let Some(id) = from {
                        let (_, reg) = sources
                            .iter()
                            .find(|(pred, _)| pred.0 == id)
                            .ok_or("missing funded Phi edge")?;
                        return Ok(file.read(b, *reg, &Cache::Loop));
                    }
                    let ((_, first), rest) = sources.split_first().ok_or("empty funded Phi")?;
                    let pred = b.use_var(prev);
                    let mut v = file.read(b, *first, &Cache::Loop);
                    for (p, reg) in rest {
                        let value = file.read(b, *reg, &Cache::Loop);
                        let take = b.ins().icmp_imm(IntCC::Equal, pred, p.0 as i64);
                        v = b.ins().select(take, value, v);
                    }
                    Ok(v)
                })
                .collect()
        };
    let entries: Vec<_> = (0..plans.len())
        .filter(|&i| header[i])
        .map(|i| (i, b.create_block()))
        .collect();
    let mut dispatch = Switch::new();
    for &(i, entry) in &entries {
        dispatch.set_entry(i as u128, entry);
    }
    let block = b.use_var(current);
    dispatch.emit(b, block, entries[0].1);
    for (i, entry) in entries {
        b.switch_to_block(entry);
        let args = phi_values(b, i, None)?;
        b.ins().jump(hot[i].unwrap(), &args);
    }
    for (i, block) in f.blocks.iter().enumerate().filter(|(i, _)| active[*i]) {
        let label = hot[i].unwrap();
        b.switch_to_block(label);
        let phis = b.block_params(label).to_vec();
        let cancelled = b
            .ins()
            .atomic_load(types::I8, MemFlags::trusted(), batches.cancel);
        let leave = if header[i] {
            let q = b.use_var(met.quantum);
            let short = b.ins().icmp_imm(IntCC::UnsignedLessThan, q, bound[i]);
            b.ins().bor(short, cancelled)
        } else {
            cancelled
        };
        let run = b.create_block();
        let carried = carries[i];
        if carried == Charge::default() {
            b.ins().brif(leave, precise[i], &[], run, &[]);
        } else {
            let interrupted = b.create_block();
            b.ins().brif(leave, interrupted, &[], run, &[]);
            b.switch_to_block(interrupted);
            b.set_cold_block(interrupted);
            carried.debit(b, met);
            b.ins().jump(precise[i], &[]);
        }
        b.switch_to_block(run);
        for (op, value) in block.operations.iter().zip(phis) {
            let Op::Phi { dest, .. } = op else {
                unreachable!()
            };
            file.write(b, *dest, value, &mut Cache::Loop);
        }
        let total = batches.emit(b, i, Cache::Loop, carried)?;
        let pred = b.ins().iconst(types::I32, i as i64);
        b.def_var(prev, pred);
        let edge = |b: &mut FunctionBuilder, j: usize| -> Result<_, String> {
            Ok(if let Some(label) = hot[j] {
                (label, phi_values(b, j, Some(i))?)
            } else {
                (labels[j], Vec::new())
            })
        };
        match block.exit.as_ref().unwrap() {
            Exit::Jump(to) => {
                let pos = b.ins().iconst(types::I32, to.0 as i64);
                b.def_var(current, pos);
                total.sub(carries[to.0]).debit(b, met);
                let (label, args) = edge(b, to.0)?;
                b.ins().jump(label, &args);
            }
            Exit::Branch { condition, yes, no } => {
                let test = file.read(b, *condition, &Cache::Loop);
                let y = b.ins().iconst(types::I32, yes.0 as i64);
                let n = b.ins().iconst(types::I32, no.0 as i64);
                let pos = b.ins().select(test, y, n);
                b.def_var(current, pos);
                let mut fixups = Vec::new();
                let mut branch_edge = |b: &mut FunctionBuilder, j| -> Result<_, String> {
                    let (target, args) = edge(b, j)?;
                    let pending = total.sub(carries[j]);
                    if pending == Charge::default() {
                        return Ok((target, args));
                    }
                    let adjust = b.create_block();
                    fixups.push((adjust, pending, target, args));
                    Ok((adjust, Vec::new()))
                };
                let (y, ya) = branch_edge(b, yes.0)?;
                let (n, na) = branch_edge(b, no.0)?;
                b.ins().brif(test, y, &ya, n, &na);
                for (adjust, pending, target, args) in fixups {
                    b.switch_to_block(adjust);
                    pending.debit(b, met);
                    b.ins().jump(target, &args);
                }
            }
            _ => unreachable!(),
        }
    }
    Ok(precise)
}
