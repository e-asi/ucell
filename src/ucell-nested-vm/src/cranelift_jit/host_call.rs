//! Typed calls from machine code to registered NIFs and structural pattern matching.
use super::{codecs, decode_entry_value, encode_entry_value, JitContext, ShapeLayout,
    ValueShape, FAULT_CODEC, FAULT_HOST_CALL, FAULT_INVALID_VALUE, FAULT_MEMORY};
use crate::{Fault, nif::{self, Argument}};
use std::{ops::Range, sync::Arc};
use ucellc_mir::{heap_codec, nested::{Function, Reg}};

enum Target {
    Nif { module: String, function: String },
    Pattern(Arc<heap_codec::Prepared>),
}

pub(super) struct Call {
    target: Target,
    arguments: Vec<(ValueShape, Range<usize>)>,
    result: Option<ValueShape>,
}

// NIF argument and reply shapes are determined independently at each call site.
pub(super) type Calls = Vec<Call>;

pub(super) fn recognizes(name: &str) -> bool {
    crate::nif::parse_nif_callee(name).is_some()
        || (heap_codec::is_builtin(name) && super::heap_cells::classify_heap_intrinsic(name).is_none())
}

pub(super) fn intern(calls: &mut Calls, name: &str, function: &Function,
    args: &[Reg], dest: Option<Reg>) -> Result<u32, String> {
    let target = if let Some((module, function)) = crate::nif::parse_nif_callee(name) {
        Target::Nif { module: module.to_owned(), function: function.to_owned() }
    } else {
        Target::Pattern(heap_codec::prepared(name)?)
    };
    let mut offset = 0usize;
    let arguments = args.iter().map(|arg| {
        let shape = &function.kinds[arg.0];
        let width = ShapeLayout::of(shape).ok_or("unsupported host argument")?.slots.len();
        let start = offset;
        offset = offset.checked_add(width).ok_or("host argument width overflow")?;
        Ok((shape.clone(), start..offset))
    }).collect::<Result<Vec<_>, String>>()?;
    let result = dest.map(|r|function.kinds[r.0].clone());
    let index = u32::try_from(calls.len()).map_err(|_| "too many host calls")?;
    calls.push(Call { target, arguments, result });
    Ok(index)
}

fn nif_argument<'a>(ctx: &'a JitContext, shape: &ValueShape, range: Range<usize>) -> Result<Argument<'a>, Fault> {
    let invalid = || Fault::InvalidPlan("invalid NIF argument".into());
    let word = *ctx.arg_slots.get(range).and_then(|slots|slots.first()).ok_or_else(invalid)?;
    Ok(match shape {
        ValueShape::I64 => Argument::I64(word as i64),
        ValueShape::U64 => Argument::U64(word),
        ValueShape::Narrow(kind) if kind.signed() => Argument::I64(word as i64),
        ValueShape::Narrow(_) => Argument::U64(word),
        ValueShape::Float(super::FloatKind::F64) => Argument::F64(word),
        ValueShape::Bool => Argument::Bool(word != 0),
        ValueShape::Text | ValueShape::HeapText => Argument::String(super::text::resolve_str(ctx,word).ok_or_else(invalid)?),
        ValueShape::Binary => Argument::Binary(ctx.binaries.get(word as usize).ok_or_else(invalid)?),
        _ => return Err(Fault::InvalidPlan("unsupported NIF argument type".into())),
    })
}

fn execute(ctx: &mut JitContext, call: &Call) -> Result<(), u8> {
    let invalid = FAULT_INVALID_VALUE as u8;
    let mut bytes = 0usize;
    let mut work = 0u64;
    for (shape, range) in &call.arguments {
        let slots = ctx.arg_slots.get(range.clone()).ok_or(invalid)?;
        let (size, cost) = codecs::measure(ctx, shape, slots).ok_or(invalid)?;
        bytes = bytes.saturating_add(size);
        work = work.saturating_add(cost);
    }
    codecs::preflight(ctx, None, bytes, work)?;
    let result = match &call.target {
        Target::Nif { module, function } => {
            let args = call.arguments.iter().map(|(shape,range)|nif_argument(ctx,shape,range.clone()));
            let fixed = if call.result.is_some() {size_of::<super::Value>()} else {0};
            let limit = ctx.max_memory_bytes.saturating_sub(ctx.heap_bytes).saturating_sub(fixed);
            nif::invoke_bounded(module, function, args, limit).map_err(|fault|match fault {
                Fault::MemoryExceeded => FAULT_MEMORY as u8,
                Fault::InvalidPlan(message) => {ctx.codec_error=Some(message); FAULT_HOST_CALL as u8}
                _ => invalid,
            })?
        }
        Target::Pattern(op) => {
            let mut args = Vec::with_capacity(call.arguments.len());
            for (shape, range) in &call.arguments {
                let (value, _) = decode_entry_value(ctx, shape, &ctx.arg_slots[range.clone()]).ok_or(invalid)?;
                args.push(value);
            }
            let refs = args.iter().collect::<Vec<_>>();
            Some(op.execute(&refs).map_err(|msg| { ctx.codec_error = Some(msg); FAULT_CODEC as u8 })?)
        }
    };
    match (&call.result, result) {
        (None, None) => {},
        (Some(shape), Some(value)) => {
            shape.validate_value(&value).map_err(|e| { ctx.codec_error = Some(e.0); FAULT_CODEC as u8 })?;
            let bytes = crate::eval::typed_logical_bytes(&value, shape).map_err(|_| FAULT_MEMORY as u8)?;
            if bytes > ctx.max_memory_bytes.saturating_sub(ctx.heap_bytes) { return Err(FAULT_MEMORY as u8); }
            match value {
                super::Value::Text(text) => {
                    if !super::map::check_mem(ctx,text.capacity()) {return Err(FAULT_MEMORY as u8);}
                    ctx.ret_slots[0]=ctx.texts.len() as u64;
                    ctx.texts.push(text);
                }
                super::Value::Bytes(bytes) => {
                    if !super::map::check_mem(ctx,bytes.capacity()) {return Err(FAULT_MEMORY as u8);}
                    ctx.ret_slots[0]=super::binary::push_buffer(ctx,bytes).ok_or(FAULT_MEMORY as u8)?;
                }
                scalar_or_pattern => {
                    let mut slots = Vec::new();
                    let encoded = encode_entry_value(ctx,shape,&scalar_or_pattern,&mut slots);
                    if ctx.fault==FAULT_MEMORY || ctx.heap_bytes>ctx.max_memory_bytes {return Err(FAULT_MEMORY as u8);}
                    encoded.ok_or(invalid)?;
                    ctx.ret_slots.get_mut(..slots.len()).ok_or(invalid)?.copy_from_slice(&slots);
                }
            }
        }
        _ => { ctx.codec_error = Some("host result does not match its declaration".into()); return Err(FAULT_HOST_CALL as u8); }
    }
    let control = super::jit_safepoint(ctx);
    if control == 0 { Ok(()) } else { Err(control) }
}

pub(super) extern "C" fn invoke(raw: *mut JitContext, index: u32) -> u8 {
    let ctx = unsafe { &mut *raw };
    // The executing CompiledProgram pins the immutable call signatures.
    let calls = unsafe { &*ctx.host_calls };
    let Some(call) = calls.get(index as usize) else { return FAULT_INVALID_VALUE as u8 };
    execute(ctx, call).err().unwrap_or(0)
}
