use super::*;

#[cfg(test)]
#[test]
fn merged_views_check_field_types_and_storage() {
    let views = [
        ViewKind::RecordFields,
        ViewKind::FlatRecord { width: 2, capacity: 2 },
        ViewKind::RecordTarget(2),
    ];
    let mut cache = ViewCache {
        layout: views.map(|kind| ViewSpec { reg: Reg(0), kind }).into(),
        masks: vec![7].into(),
        views_checked: 0,
        views_present: 0,
        sequence_proofs: Vec::new(),
    };
    let full = vec![(0, Payload::Bool), (1, Payload::Unsigned)].into_boxed_slice();
    let checks = [vec![(1, Payload::Unsigned)].into_boxed_slice(), full.clone(), full];
    let mut validate = |fields| validate_views_mask(&mut cache, &checks, &[Some(Value::Record(fields))], 7).unwrap();
    assert_eq!(validate(vec![Value::Bool(false), Value::U64(3)]), 7);
    assert_eq!(validate(vec![Value::I64(1), Value::U64(3)]), 1);
    assert_eq!(validate(vec![Value::Bool(false), Value::I64(3)]), 0);
    assert_eq!(validate(vec![Value::Bool(false)]), 0);
    let mut spare = Vec::with_capacity(8);
    spare.extend([Value::Bool(false), Value::U64(3)]);
    assert_eq!(validate(spare), 1);
}

pub(super) fn flat_width(shape: &ValueShape) -> Option<usize> {
    let ValueShape::Struct { fields, .. } = shape else {
        return None;
    };
    (!crate::cranelift_jit::contains_carrier(shape)
        && fields.len() < 8
        && fields.iter().all(|(_, s)| Payload::from_shape(s).is_some()))
    .then_some(fields.len())
}

pub(super) fn view(
    shape: &ValueShape,
    reg: Reg,
    projected: bool,
    capacity: Option<usize>,
) -> ViewSpec {
    let ValueShape::Struct { fields, .. } = shape else {
        unreachable!()
    };
    let kind = if projected {
        ViewKind::RecordTarget(fields.len())
    } else {
        ViewKind::FlatRecord {
            width: fields.len(),
            capacity: capacity.unwrap_or(fields.len()),
        }
    };
    ViewSpec { reg, kind }
}

/// The destination owns exactly these initialized scalar variants. Reuse its
/// allocation and preserve its address for every subsequent Field or leaf call.
pub(super) fn construct(
    b: &mut FunctionBuilder,
    ctx: &EmitCtx,
    met: &Meter,
    dest: Reg,
    fields: &[Reg],
    slot: &impl Fn(Reg) -> Slot,
) {
    let i = ctx
        .specs
        .iter()
        .position(|v| v.reg == dest && matches!(v.kind, ViewKind::FlatRecord { .. }))
        .unwrap();
    let target = at(b, ctx.views, ctx.ptr, i * size_of::<ReadView>());
    for (i, &reg) in fields.iter().enumerate() {
        let source = slot(reg);
        let bits = word(b, ctx.words, source);
        let field = Slot {
            offset: (i * size_of::<Value>() + source.kind.value_offset()) as i32,
            ..source
        };
        store(b, target, field, bits);
    }
    let old = at(
        b,
        met.state,
        types::I64,
        std::mem::offset_of!(Window, input_peak),
    );
    let bytes = b
        .ins()
        .iconst(types::I64, (fields.len() * size_of::<Value>()) as i64);
    let peak = b.ins().umax(old, bytes);
    set(b, met.state, peak, std::mem::offset_of!(Window, input_peak));
    #[cfg(test)]
    {
        extern "C" fn hit() {
            test_counters::RECORD_BUILDS.set(test_counters::RECORD_BUILDS.get() + 1);
        }
        count_hit(b, ctx, hit);
    }
}

/// Fixed-size record reads have no operand surcharge. Retain their full SSA
/// result so a later call, slice boundary or field read sees the same row.
pub(super) fn width(f: &Function, op: &Op) -> Option<usize> {
    let Op::Index {
        dest,
        source,
        index,
    } = *op
    else {
        return None;
    };
    let ValueShape::Vector(_) = f.kinds[source.0] else {
        return None;
    };
    let ValueShape::Struct { fields, .. } = &f.kinds[dest.0] else {
        return None;
    };
    (matches!(f.kinds[index.0], ValueShape::I64 | ValueShape::U64)
        && crate::jit_fuel::fixed_instruction(f, op)
        && fields
            .iter()
            .all(|(_, field)| Payload::from_shape(field).is_some()))
    .then_some(fields.len())
}

unsafe extern "C" fn row_fields(
    source: *const Value,
    target: *const Value,
    width: u64,
) -> *const Value {
    // The native bounds check selects a live source Value. The target view
    // proves an independent owned record with exactly width initialized slots.
    let Value::Record(fields) = (unsafe { &*source }) else {
        return std::ptr::null();
    };
    let dest = unsafe { std::slice::from_raw_parts(target, width as usize) };
    if fields.len() != dest.len()
        || !fields.iter().zip(&*dest).all(|(a, b)| {
            crate::is_scalar_value(a)
                && std::mem::discriminant(a) == std::mem::discriminant(b)
                && !matches!(
                    (a, b),
                    (
                        Value::Float(FloatValue::F32(_)),
                        Value::Float(FloatValue::F64(_))
                    ) | (
                        Value::Float(FloatValue::F64(_)),
                        Value::Float(FloatValue::F32(_))
                    )
                )
        })
    {
        return std::ptr::null();
    }
    #[cfg(test)]
    test_counters::ROWS.set(test_counters::ROWS.get() + 1);
    fields.as_ptr()
}

pub(super) fn emit(
    b: &mut FunctionBuilder,
    op: &Op,
    width: usize,
    ctx: &EmitCtx<'_>,
    read: impl Fn(&mut FunctionBuilder, Reg) -> V,
) -> Block {
    let Op::Index {
        source,
        dest,
        index,
    } = *op
    else {
        unreachable!()
    };
    let offset = |reg, kind| {
        let i = ctx
            .specs
            .iter()
            .position(|v| *v == ViewSpec { reg, kind })
            .unwrap();
        i * size_of::<ReadView>()
    };
    let source = offset(source, ViewKind::RecordSeq);
    let target = offset(dest, ViewKind::RecordTarget(width));
    let index = read(b, index);
    let len = at(
        b,
        ctx.views,
        types::I64,
        source + std::mem::offset_of!(BufferView, len),
    );
    let valid = b.ins().icmp(IntCC::UnsignedLessThan, index, len);
    let bounds_ok = b.create_block();
    let failed = b.create_block();
    b.ins().brif(valid, bounds_ok, &[], failed, &[]);
    b.switch_to_block(bounds_ok);
    let data = at(
        b,
        ctx.views,
        ctx.ptr,
        source + std::mem::offset_of!(BufferView, ptr),
    );
    let delta = b.ins().imul_imm(index, size_of::<Value>() as i64);
    let row = b.ins().iadd(data, delta);
    let target_offset = target;
    let target = at(
        b,
        ctx.views,
        ctx.ptr,
        target + std::mem::offset_of!(BufferView, ptr),
    );
    let size = b.ins().iconst(types::I64, width as i64);
    let func = b
        .ins()
        .iconst(ctx.ptr, row_fields as *const () as usize as i64);
    let call = b
        .ins()
        .call_indirect(ctx.record_sig, func, &[row, target, size]);
    let copied = b.inst_results(call)[0];
    let done = b.create_block();
    b.ins().brif(copied, done, &[], failed, &[]);
    b.switch_to_block(done);
    set(
        b,
        ctx.views,
        copied,
        target_offset + std::mem::offset_of!(BufferView, ptr),
    );
    failed
}
