//! JIT bridges for the shared, bounded standard value primitives.
use std::mem::size_of;
use std::sync::OnceLock;

use ucellc_mir::nested::{value_intrinsic_signature, Signature};
use ucellc_mir::sum_layout::{Value, ValueShape};
use ucellc_parser::value_builtins::{ValueBuiltin, NAMES};

use super::{
    decode_entry_value, encode_entry_value, jit_safepoint, map::JitMap, text, JitContext,
    FAULT_CODEC, FAULT_FUEL, FAULT_INVALID_VALUE, FAULT_MEMORY,
};
use crate::eval::{value_call_budget, Error};

const OPS: [ValueBuiltin; 19] = [
    ValueBuiltin::TextEncodeUtf8,
    ValueBuiltin::TextDecodeUtf8,
    ValueBuiltin::BinaryHexEncode,
    ValueBuiltin::BinaryHexDecode,
    ValueBuiltin::JsonParse,
    ValueBuiltin::BinaryBase64Encode,
    ValueBuiltin::BinaryBase64Decode,
    ValueBuiltin::BinaryBase64UrlEncode,
    ValueBuiltin::BinaryBase64UrlDecode,
    ValueBuiltin::TextTrim,
    ValueBuiltin::TextLowerAscii,
    ValueBuiltin::TextUpperAscii,
    ValueBuiltin::HttpEncodeChunked,
    ValueBuiltin::ZlibCompress,
    ValueBuiltin::ZlibUncompress,
    ValueBuiltin::ZlibGzip,
    ValueBuiltin::ZlibGunzip,
    ValueBuiltin::ZlibZip,
    ValueBuiltin::ZlibUnzip,
];

pub(super) enum Codec {
    Unary(u32),
    Value(ValueBuiltin),
    HostHeap(u32),
}

pub(super) fn operation(name: &str) -> Option<Codec> {
    let builtin = ValueBuiltin::from_name(name)?;
    Some(match OPS.iter().position(|&op| op == builtin) {
        Some(index) => Codec::Unary(index as u32),
        None => Codec::Value(builtin),
    })
}

pub(super) fn preflight(ctx: &mut JitContext, op: Option<ValueBuiltin>, bytes: usize, work: u64) -> Result<(), u8> {
    let (work, temporary) = value_call_budget(bytes, work).map_err(|error| match error {
        Error::FuelExceeded => FAULT_FUEL as u8,
        _ => FAULT_MEMORY as u8,
    })?;
    ctx.slice_fuel = ctx
        .slice_fuel
        .saturating_sub(i64::try_from(work).unwrap_or(i64::MAX));
    let status = jit_safepoint(ctx);
    if status != 0 {
        return Err(status);
    }
    let expanded = if op == Some(ValueBuiltin::TermDecodeTokens) {
        ucellc_mir::codecs::expanded_token_scratch(bytes)
    } else { 0 };
    let peak = ctx.heap_bytes.saturating_add(temporary).saturating_add(expanded);
    if peak > ctx.max_memory_bytes {
        return Err(FAULT_MEMORY as u8);
    }
    ctx.peak_heap_bytes = ctx.peak_heap_bytes.max(peak);
    Ok(())
}

pub(super) extern "C" fn jit_codec(ctx: *mut JitContext, id: u32, handle: u64) -> u8 {
    let ctx = unsafe { &mut *ctx };
    let Some(&op) = OPS.get(id as usize) else {
        return FAULT_INVALID_VALUE as u8;
    };
    static SIGNATURES: OnceLock<[Signature; OPS.len()]> = OnceLock::new();
    let signatures = SIGNATURES.get_or_init(|| {
        OPS.map(|op| {
            value_intrinsic_signature(NAMES[op as usize]).expect("registered codec signature")
        })
    });
    let signature = &signatures[id as usize];
    let input_shape = &signature.parameters[0];
    let sizes = match input_shape {
        ValueShape::Binary => ctx
            .binaries
            .get(handle as usize)
            .map(|b| (b.len(), b.capacity())),
        ValueShape::Text | ValueShape::HeapText => {
            text::resolve_string(ctx, handle).map(|s| (s.len(), s.capacity()))
        }
        _ => None,
    };
    let Some((len, capacity)) = sizes else {
        return FAULT_INVALID_VALUE as u8;
    };
    if let Err(status) = preflight(ctx, Some(op), size_of::<Value>() + capacity, 1 + len as u64) {
        return status;
    }

    let result_shape = signature.result.as_ref().expect("codec result");
    let value = match input_shape {
        ValueShape::Binary => {
            ucellc_mir::codecs::execute_binary_codec(op, &ctx.binaries[handle as usize])
        }
        _ => ucellc_mir::codecs::execute_text_codec(op, text::resolve_str(ctx, handle).unwrap()),
    }
    .and_then(|value| {
        result_shape.validate_value(&value).map_err(|e| e.0)?;
        Ok(value)
    });
    let Ok(value) = value.map_err(|message| ctx.codec_error = Some(message)) else {
        return FAULT_CODEC as u8;
    };
    // Unary codec signatures return a buffer, Result<buffer, String>, or
    // Result<Json, String> where Json is a single text field.
    let (slot, payload) = match value {
        Value::Ok(value) => {
            ctx.ret_slots[0] = 0;
            (1, *value)
        }
        Value::Err(value) => {
            ctx.ret_slots[0] = 1;
            (1, *value)
        }
        value => (0, value),
    };
    let buffer = match payload {
        Value::Record(mut fields) if fields.len() == 1 => fields.pop().unwrap(),
        value => value,
    };
    ctx.ret_slots[slot] = match buffer {
        Value::Bytes(bytes) => {
            if !super::map::check_mem(ctx, bytes.capacity()) {
                return FAULT_MEMORY as u8;
            }
            let Some(id) = super::binary::push_buffer(ctx, bytes) else {
                return FAULT_MEMORY as u8;
            };
            id
        }
        Value::Text(text) => {
            if !super::map::check_mem(ctx, text.capacity()) {
                return FAULT_MEMORY as u8;
            }
            let id = ctx.texts.len();
            ctx.texts.push(text);
            id as u64
        }
        _ => return FAULT_INVALID_VALUE as u8,
    };
    jit_safepoint(ctx)
}

/// Bound reads and temporary allocation before materializing codec arguments.
/// Every child is counted even if handles repeat. Aggregate elements occupy
/// consecutive slots in the vector arena.
pub(super) fn measure(ctx: &JitContext, shape: &ValueShape, slots: &[u64]) -> Option<(usize, u64)> {
    let slot = slots.first().copied().unwrap_or(0); // Empty structs use zero slots.
    let mut bytes = size_of::<Value>();
    let mut work = 1u64;
    let mut add = |size: usize, cost: u64| {
        bytes = bytes.saturating_add(size);
        work = work.saturating_add(cost);
    };
    match shape {
        ValueShape::Binary => {
            let buffer = ctx.binaries.get(slot as usize)?;
            add(buffer.capacity(), buffer.len() as u64);
        }
        ValueShape::Text | ValueShape::HeapText => {
            let buffer = text::resolve_string(ctx, slot)?;
            add(buffer.capacity(), buffer.len() as u64);
        }
        ValueShape::Struct { .. } if super::is_heap_carrier(shape) => {
            let value = ctx.host_cells.get(slot as usize)?;
            let size = crate::eval::logical_value_bytes(value).ok()?;
            add(size, size as u64);
        }
        ValueShape::Struct { fields, .. } => {
            let mut rest = slots;
            for (_, field) in fields {
                let width = match field {
                    ValueShape::Wide(_) => 2,
                    ValueShape::Struct { .. } | ValueShape::Result(_, _) | ValueShape::Option(_)
                        | ValueShape::Enum { .. } => super::ShapeLayout::of(field)?.slots.len(),
                    _ => 1,
                };
                let (child, next) = rest.split_at_checked(width)?;
                let (size, cost) = measure(ctx, field, child)?;
                add(size, cost);
                rest = next;
            }
        }
        ValueShape::Vector(elem) | ValueShape::Array(elem, _) | ValueShape::Slice(elem) => {
            let vector = ctx.vecs.get(slot as usize)?;
            add(
                vector
                    .capacity
                    .saturating_sub(vector.len())
                    .saturating_mul(size_of::<Value>()),
                0,
            );
            if crate::eval::fixed_scalar(elem) {
                add(vector.len().saturating_mul(size_of::<Value>()), vector.len() as u64);
            } else {
                for child in vector.data.chunks_exact(vector.elem_slots) {
                    let (size, cost) = measure(ctx, elem, child)?;
                    add(size, cost);
                }
            }
        }
        ValueShape::Map(_) => {
            let (key, value) = shape.map_parts().ok()?;
            let entries = ctx.maps.get(slot as usize)?;
            let mut entry = |keys: &[u64], values: &[u64]| -> Option<()> {
                if *key == ValueShape::HeapText {
                    let text = ctx.map_strings.get_index(*keys.first()? as usize)?;
                    add(size_of::<Value>() + text.len(), 1 + text.len() as u64);
                } else {
                    let (size, cost) = measure(ctx, key, keys)?;
                    add(size, cost);
                }
                let (size, cost) = measure(ctx, value, values)?;
                add(size, cost);
                Some(())
            };
            match entries {
                JitMap::Scalar { entries, .. } => for (k, v) in entries.iter() {
                    entry(std::slice::from_ref(k), std::slice::from_ref(v))?;
                },
                JitMap::Multi { entries, .. } => for (k, v) in entries.iter() { entry(k, v)?; },
            }
        }
        ValueShape::Option(inner) => match slot {
            0 => {},
            1 => { let (size, cost) = measure(ctx, inner, slots.get(1..)?)?; add(size, cost); }
            _ => return None,
        },
        ValueShape::Enum { variants, .. } => {
            if let Some(payload) = &variants.get(slot as usize)?.1 {
                let (size, cost) = measure(ctx, payload, slots.get(1..)?)?;
                add(size, cost);
            }
        }
        ValueShape::Result(ok, err) => {
            let payload = match slot { 0 => ok, 1 => err, _ => return None };
            let (size, cost) = measure(ctx, payload, slots.get(1..)?)?;
            add(size, cost);
        }
        ValueShape::U64 | ValueShape::I64 | ValueShape::Narrow(_) | ValueShape::Wide(_)
            | ValueShape::Float(_) | ValueShape::Bool | ValueShape::Char => {}
        ValueShape::Atom => {
            let name = super::lookup_atom(slot)?;
            add(name.len(), name.len() as u64);
        }
    }
    Some((bytes, work))
}

/// Execute a registered value primitive from generated machine code.
pub(super) extern "C" fn jit_value_codec(raw: *mut JitContext, id: u32) -> u8 {
    let ctx = unsafe { &mut *raw };
    static SIGNATURES: OnceLock<Vec<(ValueBuiltin, Signature)>> = OnceLock::new();
    let signatures = SIGNATURES.get_or_init(|| {
        NAMES
            .iter()
            .map(|name| {
                (
                    ValueBuiltin::from_name(name).expect("registered codec"),
                    value_intrinsic_signature(name).expect("registered codec signature"),
                )
            })
            .collect()
    });
    let Some((op, signature)) = signatures.get(id as usize) else {
        return FAULT_INVALID_VALUE as u8;
    };
    if signature.parameters.len() > ctx.arg_slots.len() {
        return FAULT_INVALID_VALUE as u8;
    }
    let mut bytes = 0usize;
    let mut work = 0u64;
    for (shape, &slot) in signature.parameters.iter().zip(ctx.arg_slots.iter()) {
        let Some((size, cost)) = measure(ctx, shape, std::slice::from_ref(&slot)) else {
            return FAULT_INVALID_VALUE as u8;
        };
        bytes = bytes.saturating_add(size);
        work = work.saturating_add(cost);
    }
    if let Err(status) = preflight(ctx, Some(*op), bytes, work) {
        return status;
    }

    if *op == ValueBuiltin::BinaryConcat {
        let left = &ctx.binaries[ctx.arg_slots[0] as usize];
        let right = &ctx.binaries[ctx.arg_slots[1] as usize];
        return match ucellc_mir::codecs::concat_binary(left, right) {
            Ok(bytes) => {
                if !super::map::check_mem(ctx, bytes.capacity()) {
                    return FAULT_MEMORY as u8;
                }
                let Some(handle) = super::binary::push_buffer(ctx, bytes) else {
                    return FAULT_MEMORY as u8;
                };
                ctx.ret_slots[0] = 0;
                ctx.ret_slots[1] = handle;
                jit_safepoint(ctx)
            }
            Err(message) => {
                ctx.codec_error = Some(message);
                FAULT_CODEC as u8
            }
        };
    }

    let computed = if matches!(op, ValueBuiltin::BinaryFind | ValueBuiltin::BinaryStartsWith | ValueBuiltin::BinaryEndsWith) {
        ucellc_mir::codecs::binary_match(*op, &ctx.binaries[ctx.arg_slots[0] as usize], &ctx.binaries[ctx.arg_slots[1] as usize])
    } else {
        let mut values = Vec::with_capacity(signature.parameters.len());
        for (shape, slot) in signature.parameters.iter().zip(ctx.arg_slots.iter()) {
            let Some((value, _)) = decode_entry_value(ctx, shape, std::slice::from_ref(slot)) else {
                return FAULT_INVALID_VALUE as u8;
            };
            values.push(value);
        }
        let values: Vec<_> = values.iter().collect();
        ucellc_mir::codecs::execute_builtin(*op, &values)
    };
    let result_shape = signature.result.as_ref().expect("codec result");
    let value = computed.and_then(|value| {
        result_shape.validate_value(&value).map_err(|e| e.0)?;
        Ok(value)
    });
    let value = match value {
        Ok(value) => value,
        Err(message) => {
            ctx.codec_error = Some(message);
            return FAULT_CODEC as u8;
        }
    };
    let mut result = Vec::new();
    let encoded = encode_entry_value(ctx, result_shape, &value, &mut result);
    if ctx.heap_bytes > ctx.max_memory_bytes || ctx.fault == FAULT_MEMORY {
        return FAULT_MEMORY as u8;
    }
    if encoded.is_none() {
        return FAULT_INVALID_VALUE as u8;
    }
    let Some(slots) = ctx.ret_slots.get_mut(..result.len()) else {
        ctx.fault = FAULT_INVALID_VALUE;
        return FAULT_INVALID_VALUE as u8;
    };
    slots.copy_from_slice(&result);
    jit_safepoint(ctx)
}
