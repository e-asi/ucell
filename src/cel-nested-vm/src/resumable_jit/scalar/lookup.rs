//! Word map primitives. Lookups can keep an Option in the window. Writes
//! consume the map only after probing and preflighting the entire update.
use super::*;

// A moved map can be absent at window entry and initialized by a preceding
// write. Read its current length at the MIR operation, including after a Phi.
pub(super) extern "C" fn current_len(slot: &Option<Value>) -> u64 {
    let Some(Value::Map(map)) = slot else { return u64::MAX };
    #[cfg(test)]
    test_counters::MAP_LENGTHS.set(test_counters::MAP_LENGTHS.get() + 1);
    map.len() as u64
}

pub(super) enum Write {
    Put { key: Reg, value: Reg, limit: usize },
    Remove { key: Reg, result: Reg, option_view: Option<u8> },
}

impl Write {
    pub(super) fn apply(&self, w: &mut Window, regs: &mut [Option<Value>], costs: &mut [usize], source: Reg, dest: Reg, fuel: u64) -> u64 {
        let (key_reg, value_reg) = match *self {
            Self::Put { key, value, .. } => (key, Some(value)),
            Self::Remove { key, .. } => (key, None),
        };
        let Some(Value::U64(key)) = regs[key_reg.0] else { return u64::MAX };
        let new_value = match value_reg {
            Some(r) => match regs[r.0] {
                Some(Value::U64(v)) => Some(Value::U64(v)),
                Some(Value::Bool(v)) => Some(Value::Bool(v)),
                _ => return u64::MAX,
            },
            None => None,
        };
        let bytes = costs[source.0] + costs[key_reg.0] + value_reg.map_or(0, |r| costs[r.0]);
        let cost = 1 + bytes as u64 / 64;
        if cost > fuel || bytes > w.live_bytes { return u64::MAX; }
        let Some(Value::Map(map)) = &mut regs[source.0] else { return u64::MAX };
        let key = Value::U64(key);
        let work = map.update_work(&key, new_value.is_some());
        if work.allocates || work.rebuild { return u64::MAX; }
        let (position, slot) = (work.position, work.slot);
        let mut live = w.live_bytes;
        let mut result_bytes = 0;
        match *self {
            Self::Put { limit, .. } if position.is_none() && map.len() >= limit => return u64::MAX,
            Self::Remove { result, .. } => {
                if !matches!(work.value, None | Some(Value::U64(_) | Value::Bool(_))) { return u64::MAX; }
                result_bytes = (1 + usize::from(position.is_some())) * size_of::<Value>();
                live = live - costs[result.0] + result_bytes;
            }
            _ => {}
        }
        if !w.fits_live(live) || (w.bulk == 0 && leaf::commit_controlled(w, cost) == 0) { return u64::MAX; }
        if let Some(v) = new_value {
            map.put_probed(key, v, position, slot);
            #[cfg(test)]
            if position.is_some() { test_counters::MAP_OVERWRITES.set(test_counters::MAP_OVERWRITES.get()+1); }
            else { test_counters::MAP_INSERTS.set(test_counters::MAP_INSERTS.get()+1); }
        } else if let Self::Remove { result, option_view, .. } = *self {
            let removed = map.remove_probed(position, slot);
            if let Some(view) = option_view.filter(|&i| w.views_present & (1 << i) != 0) {
                let sum = match removed {
                    Some(Value::U64(bits)) => WordSum { tag: 1, bits },
                    Some(Value::Bool(flag)) => WordSum { tag: 1, bits: u64::from(flag) },
                    None => WordSum { tag: 0, bits: 0 },
                    _ => unreachable!("validated removal"),
                };
                unsafe { (*w.views.add(usize::from(view))).sum = sum };
                w.dirty_sums |= 1 << view;
                #[cfg(test)]
                test_counters::REMOVE_OPTIONS.set(test_counters::REMOVE_OPTIONS.get() + 1);
            } else {
                // An earlier validation may have observed an empty result slot.
                if let Some(view) = option_view { w.invalidated_views |= 1 << view; }
                match (removed, &mut regs[result.0]) {
                    (Some(value), Some(Value::Some(previous))) => **previous = value,
                    (Some(value), out) => *out = Some(Value::Some(Box::new(value))),
                    (None, out) => *out = Some(Value::None),
                }
            }
            costs[result.0] = result_bytes;
            #[cfg(test)]
            test_counters::MAP_REMOVES.set(test_counters::MAP_REMOVES.get()+1);
        }
        regs[dest.0] = regs[source.0].take();
        costs[dest.0] = std::mem::take(&mut costs[source.0]);
        w.update_live(live, bytes);
        cost
    }
}

pub(super) fn supported(f: &Function, op: &Op) -> bool {
    matches!(op, Op::MapGet { source, dest, key }
        if matches!(f.kinds[source.0].map_parts(), Ok((ValueShape::U64, ValueShape::U64 | ValueShape::Bool)))
        && f.kinds[key.0] == ValueShape::U64 && aggregate::word_option(&f.kinds[dest.0]))
}

pub(super) fn emit(
    b: &mut FunctionBuilder,
    met: &Meter,
    ctx: &EmitCtx,
    source: Reg,
    key: V,
    dest: Reg,
    is_bool: bool,
    pc: usize,
) {
    let i = ctx
        .specs
        .iter()
        .position(|s| s.reg == dest && s.kind == ViewKind::WordOption(is_bool))
        .unwrap();
    let src = b.ins().iconst(types::I32, source.0 as i64);
    let dst = b.ins().iconst(types::I32, dest.0 as i64);
    let view = b.ins().iconst(types::I32, i as i64);
    let q = b.use_var(met.quantum);
    let remaining = b.use_var(met.fuel);
    let touched = b.use_var(met.touched);
    set(b, met.state, touched, std::mem::offset_of!(Window, touched));
    let helper: extern "C" fn(&mut Window, u32, u64, u32, u32, u32, u64) -> u64 =
        if is_bool { lookup::<true> } else { lookup::<false> };
    let callback = b.ins().iconst(ctx.ptr, helper as *const () as usize as i64);
    let call = b.ins().call_indirect(
        ctx.lookup_sig,
        callback,
        &[met.state, src, key, dst, view, q, remaining],
    );
    let cost = b.inst_results(call)[0];
    transfer::debit_or_retry(b, met, Some(pc), q, remaining, cost);
    let touched = at(
        b,
        met.state,
        types::I32,
        std::mem::offset_of!(Window, touched),
    );
    b.def_var(met.touched, touched);
}

extern "C" fn lookup<const IS_BOOL: bool>(
    w: &mut Window,
    source: u32,
    key: u64,
    dest: u32,
    view: u32,
    quantum: u32,
    fuel: u64,
) -> u64 {
    if quantum == 0
        || w.options
            .cancel
            .as_ref()
            .is_some_and(|flag| flag.load(std::sync::atomic::Ordering::Acquire))
    {
        return u64::MAX;
    }
    // A compiled site has verified register indices and an initialized Option
    // view. Check just the probed value, never scan the map to prove its type.
    let Some(Value::Map(map)) = (unsafe { &*w.registers.add(source as usize) }) else {
        return u64::MAX;
    };
    let costs = unsafe { std::slice::from_raw_parts_mut(w.costs, w.slots) };
    let bytes = costs[source as usize] + size_of::<Value>();
    let cost = 1 + bytes as u64 / 64;
    if cost > fuel {
        return u64::MAX;
    }
    let (tag, bits) = match map.get(&Value::U64(key)) {
        Some(Value::U64(bits)) if !IS_BOOL => (1, *bits),
        Some(Value::Bool(flag)) if IS_BOOL => (1, u64::from(*flag)),
        None => (0, 0),
        _ => return u64::MAX,
    };
    let old = costs[dest as usize];
    let new = (1 + tag as usize) * size_of::<Value>();
    let live = w.live_bytes - old + new;
    // A changed footprint requires a fresh proof for subsequent checkpoints.
    // Replay at the lookup if that conservative proof would cross the limit.
    if !w.fits_live(live) || (w.bulk == 0 && leaf::commit_controlled(w, cost) == 0) {
        return u64::MAX;
    }
    w.update_live(live, bytes);
    costs[dest as usize] = new;
    unsafe {
        (*w.views.add(view as usize)).sum = WordSum { tag, bits };
    }
    w.dirty_sums |= 1u64 << view;
    #[cfg(test)]
    test_counters::LOOKUPS.set(test_counters::LOOKUPS.get() + 1);
    cost
}
