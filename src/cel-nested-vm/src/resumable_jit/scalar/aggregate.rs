//! Inline forward-only helpers over flat records and word-sized sum payloads.
//! Tags and payloads stay in the window until a continuation observes them.
use super::*;

pub(super) fn word_result(shape: &ValueShape) -> bool {
    matches!(shape, ValueShape::Result(ok, err) if **ok == ValueShape::U64 && **err == ValueShape::U64)
}

pub(super) fn word_option(shape: &ValueShape) -> bool {
    matches!(shape, ValueShape::Option(inner) if matches!(**inner, ValueShape::U64 | ValueShape::Bool))
}
pub(super) fn option_is_bool(shape: &ValueShape) -> bool {
    matches!(shape, ValueShape::Option(inner) if **inner == ValueShape::Bool)
}
pub(super) fn sum_view(shape: &ValueShape) -> Option<ViewKind> {
    if word_option(shape) {
        Some(ViewKind::WordOption(option_is_bool(shape)))
    } else if word_result(shape) {
        Some(ViewKind::WordResult)
    } else {
        None
    }
}
pub(super) fn tag(variant: SumVariant) -> i64 {
    i64::from(matches!(variant, SumVariant::Err | SumVariant::Some))
}

fn slots(shape: &ValueShape) -> Option<usize> {
    match shape {
        ValueShape::Struct { .. } => record::flat_width(shape).map(|width| 1 + width),
        shape if sum_view(shape).is_some() => Some(2),
        shape if Payload::from_shape(shape).is_some() => Some(1),
        _ => None,
    }
}

pub(super) fn supported(f: &Function) -> bool {
    let [param] = f.parameters.as_slice() else {
        return false;
    };
    let input = &f.kinds[param.0];
    celc_mir::nested::small_aggregate_leaf(f)
        && f.captures.is_empty()
        && (sum_view(input).is_some() || matches!(input, ValueShape::Struct { .. }))
        && f.signature
            .result
            .as_ref()
            .is_some_and(|s| word_result(s) || Payload::from_shape(s).is_some())
        && f.kinds.iter().all(|s| slots(s).is_some())
        && f.blocks.iter().flat_map(|b| &b.operations).all(|op| {
            crate::jit_fuel::fixed_instruction(f, op)
                && match op {
                    Op::Field { source, .. } => source == param && supported_op(f, op),
                    Op::Test { source, .. } | Op::Extract { source, .. } => {
                        sum_view(&f.kinds[source.0]).is_some()
                    }
                    Op::Make {
                        dest,
                        payload: Some(_),
                        ..
                    } => word_result(&f.kinds[dest.0]),
                    Op::Const { .. } | Op::Binary { .. } | Op::Unary { .. } | Op::Equal { .. } => {
                        supported_op(f, op)
                    }
                    _ => false,
                }
        })
        && f.blocks
            .iter()
            .any(|b| matches!(b.exit, Some(Exit::Return(_))))
}

pub(super) fn views(
    f: &Function,
    reg: Reg,
    dest: Reg,
    projected: Option<usize>,
    capacity: Option<usize>,
) -> Vec<ViewSpec> {
    let mut views = Vec::new();
    match &f.kinds[f.parameters[0].0] {
        shape @ ValueShape::Struct { .. } => {
            views.push(record::view(shape, reg, projected.is_some(), capacity))
        }
        shape => views.push(ViewSpec {
            reg,
            kind: sum_view(shape).unwrap(),
        }),
    }
    if word_result(f.signature.result.as_ref().unwrap()) {
        views.push(ViewSpec {
            reg: dest,
            kind: ViewKind::WordResult,
        });
    }
    views
}

fn view(ctx: &EmitCtx, reg: Reg, kind: ViewKind) -> usize {
    ctx.specs
        .iter()
        .position(|s| *s == ViewSpec { reg, kind })
        .unwrap()
}

pub(super) fn emit(
    b: &mut FunctionBuilder,
    f: &Function,
    arg: Reg,
    dest: Reg,
    extra: crate::jit_fuel::ExtraCost,
    met: &Meter,
    ctx: &EmitCtx,
    cancel: V,
    bulk: V,
    pc: usize,
) -> Result<Option<V>, String> {
    let param = f.parameters[0];
    let input = &f.kinds[param.0];
    let input_bytes = slots(input).unwrap() * size_of::<Value>();
    // Argument copies in a child are compact. The caller still owns its
    // original allocation, whose spare slots count at the call checkpoint.
    let caller_bytes = ctx
        .specs
        .iter()
        .find_map(|spec| match spec.kind {
            ViewKind::FlatRecord { capacity, .. } if spec.reg == arg => {
                Some((1 + capacity) * size_of::<Value>())
            }
            _ => None,
        })
        .unwrap_or(input_bytes);
    let schedule = crate::jit_fuel::Schedule::new(f, true);
    let input_size = if word_option(input) {
        let i = view(ctx, arg, ViewKind::WordOption(option_is_bool(input)));
        let some = at(
            b,
            ctx.views,
            types::I64,
            i * size_of::<ReadView>() + std::mem::offset_of!(WordSum, tag),
        );
        let slots = b.ins().iadd_imm(some, 1);
        b.ins().imul_imm(slots, size_of::<Value>() as i64)
    } else {
        b.ins().iconst(types::I64, input_bytes as i64)
    };
    let cost = if extra == crate::jit_fuel::ExtraCost::Operands && word_option(input) {
        let units = b.ins().ushr_imm(input_size, 6);
        b.ins().iadd_imm(units, 1 + schedule.costs[0] as i64)
    } else {
        let surcharge = if extra == crate::jit_fuel::ExtraCost::Operands {
            1 + caller_bytes / 64
        } else {
            0
        };
        b.ins()
            .iconst(types::I64, (schedule.costs[0] + surcharge as u64) as i64)
    };
    // Every definition is executed at most once. Near the memory limit,
    // replay with an actual child so the first failing checkpoint is exact.
    let storage = f.kinds.len() * (size_of::<Option<Value>>() + size_of::<usize>());
    let upper =
        storage + 5 * size_of::<Value>() * f.kinds.iter().map(|s| slots(s).unwrap()).sum::<usize>();
    let call_peak = storage + 4 * caller_bytes;
    let fallback = leaf::guard(b, met, cancel, cost, upper.max(call_peak), pc);
    let zero = b.ins().iconst(types::I64, 0);
    let mut values = vec![None; f.kinds.len()];
    let mut tags = vec![None; f.kinds.len()];
    let record = match input {
        ValueShape::Struct { fields, .. } => {
            let i = ctx
                .specs
                .iter()
                .position(|spec| {
                    spec.reg == arg
                        && matches!(spec.kind,
                ViewKind::RecordTarget(n) | ViewKind::FlatRecord { width: n, .. } if n == fields.len())
                })
                .unwrap();
            Some(at(b, ctx.views, ctx.ptr, i * size_of::<ReadView>()))
        }
        _ => {
            let offset = view(ctx, arg, sum_view(input).unwrap()) * size_of::<ReadView>();
            values[param.0] = Some(at(
                b,
                ctx.views,
                types::I64,
                offset + std::mem::offset_of!(WordSum, bits),
            ));
            tags[param.0] = Some(at(
                b,
                ctx.views,
                types::I64,
                offset + std::mem::offset_of!(WordSum, tag),
            ));
            None
        }
    };
    let blocks: Vec<_> = f
        .blocks
        .iter()
        .map(|_| {
            let block = b.create_block();
            b.append_block_param(block, types::I64);
            block
        })
        .collect();
    let returned = b.create_block();
    for _ in 0..3 {
        b.append_block_param(returned, types::I64);
    }
    b.ins().jump(blocks[0], &[input_size]);
    // RPO visits dominating definitions first. Verified SSA has no Phi in
    // these helpers. Only the executed path contributes to the memory peak.
    for i in schedule.order {
        b.switch_to_block(blocks[i]);
        let mut live = b.block_params(blocks[i])[0];
        let mut growth = 0;
        for op in &f.blocks[i].operations {
            let (dest, bits) = match *op {
                Op::Field { dest, index, .. } => {
                    let kind = Payload::from_shape(&f.kinds[dest.0]).unwrap();
                    (
                        dest,
                        kind.load(
                            b,
                            record.unwrap(),
                            (index * size_of::<Value>() + kind.value_offset()) as i32,
                        ),
                    )
                }
                Op::Make {
                    dest,
                    variant,
                    payload: Some(r),
                } => {
                    tags[dest.0] = Some(b.ins().iconst(types::I64, tag(variant)));
                    (dest, values[r.0].unwrap())
                }
                Op::Test {
                    dest,
                    source,
                    variant,
                }
                | Op::Extract {
                    dest,
                    source,
                    variant,
                } => {
                    let matched =
                        b.ins()
                            .icmp_imm(IntCC::Equal, tags[source.0].unwrap(), tag(variant));
                    if matches!(op, Op::Test { .. }) {
                        (dest, b.ins().uextend(types::I64, matched))
                    } else {
                        let next = b.create_block();
                        b.ins().brif(matched, next, &[], fallback, &[]);
                        b.switch_to_block(next);
                        (dest, values[source.0].unwrap())
                    }
                }
                _ => {
                    let (dest, bits, fault) = emit_word_op(
                        b,
                        f,
                        op,
                        fallback,
                        ctx,
                        |_, r| values[r.0].unwrap(),
                        |_| None,
                    )?;
                    if let Some(OpFault::Arithmetic(fault)) = fault {
                        let next = b.create_block();
                        b.ins().jump(next, &[]);
                        b.switch_to_block(fault);
                        b.ins().jump(fallback, &[]);
                        b.switch_to_block(next);
                    }
                    (dest, bits)
                }
            };
            values[dest.0] = Some(bits);
            growth += slots(&f.kinds[dest.0]).unwrap() * size_of::<Value>();
        }
        live = b.ins().iadd_imm(live, growth as i64);
        match f.blocks[i].exit.as_ref().unwrap() {
            Exit::Branch { condition, yes, no } => {
                b.ins().brif(
                    values[condition.0].unwrap(),
                    blocks[yes.0],
                    &[live],
                    blocks[no.0],
                    &[live],
                );
            }
            Exit::Jump(t) => {
                b.ins().jump(blocks[t.0], &[live]);
            }
            Exit::Return(r) => {
                b.ins().jump(
                    returned,
                    &[values[r.0].unwrap(), tags[r.0].unwrap_or(zero), live],
                );
            }
            Exit::Trap => {
                b.ins().jump(fallback, &[]);
            }
            _ => unreachable!(),
        }
    }
    b.switch_to_block(returned);
    let bits = b.block_params(returned)[0];
    let tag = b.block_params(returned)[1];
    let live = b.block_params(returned)[2];
    let scratch = b.ins().imul_imm(live, 5);
    let peak = b.ins().iadd_imm(scratch, storage as i64);
    let peak = if caller_bytes > input_bytes {
        let call = b.ins().iconst(types::I64, call_peak as i64);
        b.ins().umax(peak, call)
    } else {
        peak
    };
    leaf::commit(b, met, ctx, bulk, fallback, cost, peak);
    if word_result(f.signature.result.as_ref().unwrap()) {
        let i = view(ctx, dest, ViewKind::WordResult);
        let offset = i * size_of::<ReadView>();
        set(
            b,
            ctx.views,
            bits,
            offset + std::mem::offset_of!(WordSum, bits),
        );
        set(
            b,
            ctx.views,
            tag,
            offset + std::mem::offset_of!(WordSum, tag),
        );
        let dirty = at(
            b,
            met.state,
            types::I64,
            std::mem::offset_of!(Window, dirty_sums),
        );
        let dirty = b.ins().bor_imm(dirty, (1u64 << i) as i64);
        set(
            b,
            met.state,
            dirty,
            std::mem::offset_of!(Window, dirty_sums),
        );
        #[cfg(test)]
        {
            extern "C" fn hit() {
                test_counters::RESULT_PRODUCERS.set(test_counters::RESULT_PRODUCERS.get() + 1);
            }
            count_hit(b, ctx, hit);
        }
        Ok(None)
    } else {
        #[cfg(test)]
        {
            extern "C" fn hit() {
                test_counters::RESULT_CONSUMERS.set(test_counters::RESULT_CONSUMERS.get() + 1);
            }
            extern "C" fn option_hit() {
                test_counters::OPTION_LEAVES.set(test_counters::OPTION_LEAVES.get() + 1);
            }
            count_hit(b, ctx, if word_option(input) { option_hit } else { hit });
        }
        Ok(Some(bits))
    }
}
