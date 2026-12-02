use super::*;

pub(super) extern "C" fn commit_controlled(window: &Window<'_>, cost: u64) -> u32 {
    let options = window.options;
    u32::from(
        crate::owned_async::control(options).is_ok()
            && options
                .shared
                .as_ref()
                .is_none_or(|ledger| ledger.try_charge(cost)),
    )
}

/// Keep the logical call pending until every check and every speculative SSA
/// operation succeeds. A side exit then reconstructs the real child frame.
pub(super) fn emit(
    b: &mut FunctionBuilder,
    leaf: &Function,
    args: &[Reg],
    extra: crate::jit_fuel::ExtraCost,
    met: &Meter,
    ctx: &EmitCtx<'_>,
    cancel: V,
    bulk: V,
    pc: usize,
    read: impl Fn(&mut FunctionBuilder, Reg) -> V,
) -> Result<V, String> {
    let body = &leaf.blocks[0];
    // Child registers are single-assignment scalar slots. The return checkpoint
    // observes the complete live set, with four times its size in scratch.
    let live = (args.len() + body.operations.len()) * size_of::<Value>();
    let peak = leaf.kinds.len() * (size_of::<Option<Value>>() + size_of::<usize>()) + 5 * live;
    // A scalar leaf of at most 20 instructions costs one entry reduction.
    let cost = 1 + if extra == crate::jit_fuel::ExtraCost::Operands {
        1 + (args.len() * size_of::<Value>() / 64) as i64
    } else {
        0
    };
    let cost = b.ins().iconst(types::I64, cost);
    let fallback = guard(b, met, cancel, cost, peak, pc);
    let mut values = vec![None; leaf.kinds.len()];
    let mut constants = vec![None; values.len()];
    for (param, arg) in leaf.parameters.iter().zip(args) {
        values[param.0] = Some(read(b, *arg));
    }
    for op in &body.operations {
        let (dest, bits, fault) = emit_word_op(
            b,
            leaf,
            op,
            fallback,
            ctx,
            |_, reg| values[reg.0].unwrap(),
            |reg| constants[reg.0],
        )?;
        values[dest.0] = Some(bits);
        if let Op::Const { value, .. } = op {
            constants[dest.0] = literal_bits(value);
        }
        if let Some(OpFault::Arithmetic(fault)) = fault {
            let next = b.create_block();
            b.ins().jump(next, &[]);
            b.switch_to_block(fault);
            b.ins().jump(fallback, &[]);
            b.switch_to_block(next);
        }
    }
    let Some(Exit::Return(reg)) = body.exit else {
        unreachable!()
    };
    let peak = b.ins().iconst(types::I64, peak as i64);
    commit(b, met, ctx, bulk, fallback, cost, peak);
    #[cfg(test)]
    {
        extern "C" fn hit() {
            test_counters::LEAVES.set(test_counters::LEAVES.get() + 1);
        }
        count_hit(b, ctx, hit);
    }
    Ok(values[reg.0].unwrap())
}

pub(super) fn guard(
    b: &mut FunctionBuilder,
    met: &Meter,
    cancel: V,
    cost: V,
    minimum_peak: usize,
    pc: usize,
) -> Block {
    let fallback = b.create_block();
    let enter = b.create_block();
    let room = at(
        b,
        met.state,
        types::I64,
        std::mem::offset_of!(Window, leaf_room),
    );
    let fits = b
        .ins()
        .icmp_imm(IntCC::UnsignedGreaterThanOrEqual, room, minimum_peak as i64);
    let q = b.use_var(met.quantum);
    // Returning with an exhausted slice is itself a scheduler handoff.
    let q64 = b.ins().uextend(types::I64, q);
    let credit = b.ins().icmp(IntCC::UnsignedGreaterThan, q64, cost);
    let allowed = b.ins().band(fits, credit);
    let fuel = b.use_var(met.fuel);
    let funded = b.ins().icmp(IntCC::UnsignedGreaterThanOrEqual, fuel, cost);
    let allowed = b.ins().band(allowed, funded);
    let cancelled = b.ins().atomic_load(types::I8, MemFlags::trusted(), cancel);
    let allowed = b.ins().band_not(allowed, cancelled);
    b.ins().brif(allowed, enter, &[], fallback, &[]);
    b.switch_to_block(fallback);
    met.position(b, Some(pc));
    let ready = b.ins().iconst(types::I32, i64::from(READY));
    b.ins().jump(met.done, &[ready]);
    b.switch_to_block(enter);
    fallback
}

pub(super) fn commit(
    b: &mut FunctionBuilder,
    met: &Meter,
    ctx: &EmitCtx,
    bulk: V,
    fallback: Block,
    cost: V,
    peak: V,
) {
    // Commit shared credit only after speculative arithmetic has succeeded.
    // On refusal replay the call with its real frame for precise diagnostics.
    let commit = b.create_block();
    let controlled = b.create_block();
    b.ins().brif(bulk, commit, &[], controlled, &[]);
    b.switch_to_block(controlled);
    let helper = b
        .ins()
        .iconst(ctx.ptr, commit_controlled as *const () as usize as i64);
    let call = b
        .ins()
        .call_indirect(ctx.leaf_sig, helper, &[met.state, cost]);
    let ok = b.inst_results(call)[0];
    b.ins().brif(ok, commit, &[], fallback, &[]);
    b.switch_to_block(commit);
    let q = b.use_var(met.quantum);
    let fuel = b.use_var(met.fuel);
    let cost32 = b.ins().ireduce(types::I32, cost);
    let q = b.ins().isub(q, cost32);
    let fuel = b.ins().isub(fuel, cost);
    b.def_var(met.quantum, q);
    b.def_var(met.fuel, fuel);
    let previous = at(
        b,
        met.state,
        types::I64,
        std::mem::offset_of!(Window, leaf_peak),
    );
    let peak = b.ins().umax(previous, peak);
    set(b, met.state, peak, std::mem::offset_of!(Window, leaf_peak));
}
