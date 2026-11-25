//! JIT calls to the bounded UTF-8, hex and JSON codecs use the MIR implementation.
use std::mem::size_of;
use std::sync::OnceLock;

use ucellc_mir::nested::{value_intrinsic_signature, Signature};
use ucellc_mir::sum_layout::{Value, ValueShape};
use ucellc_parser::value_builtins::{ValueBuiltin, NAMES};

use super::{
    jit_safepoint, text, JitContext, FAULT_CODEC,
    FAULT_FUEL, FAULT_INVALID_VALUE, FAULT_MEMORY,
};
use crate::eval::{value_call_budget, Error};

const OPS: [ValueBuiltin; 5] = [
    ValueBuiltin::TextEncodeUtf8,
    ValueBuiltin::TextDecodeUtf8,
    ValueBuiltin::BinaryHexEncode,
    ValueBuiltin::BinaryHexDecode,
    ValueBuiltin::JsonParse,
];

pub(super) fn id(name: &str) -> Option<u32> {
    let builtin = ValueBuiltin::from_name(name)?;
    OPS.iter().position(|&op| op == builtin).map(|i| i as u32)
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
    let (work, temporary) = match value_call_budget(size_of::<Value>() + capacity, 1 + len as u64) {
        Ok(budget) => budget,
        Err(Error::FuelExceeded) => return FAULT_FUEL as u8,
        Err(_) => return FAULT_MEMORY as u8,
    };
    ctx.slice_fuel = ctx
        .slice_fuel
        .saturating_sub(i64::try_from(work).unwrap_or(i64::MAX));
    let status = jit_safepoint(ctx);
    if status != 0 {
        return status;
    }
    let peak = ctx.heap_bytes.saturating_add(temporary);
    if peak > ctx.max_memory_bytes {
        return FAULT_MEMORY as u8;
    }
    ctx.peak_heap_bytes = ctx.peak_heap_bytes.max(peak);

    let result_shape = signature.result.as_ref().expect("codec result");
    let value = match input_shape {
        ValueShape::Binary => ucellc_mir::codecs::execute_binary_codec(op, &ctx.binaries[handle as usize]),
        _ => ucellc_mir::codecs::execute_text_codec(op, text::resolve_str(ctx, handle).unwrap()),
    }.and_then(|value| {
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
    // These five signatures return a buffer, Result<buffer, String>, or
    // Result<Json, String> where Json is a single text field.
    let (slot, payload) = match value {
        Value::Ok(value) => { ctx.ret_slots[0] = 0; (1, *value) }
        Value::Err(value) => { ctx.ret_slots[0] = 1; (1, *value) }
        value => (0, value),
    };
    let buffer = match payload {
        Value::Record(mut fields) if fields.len() == 1 => fields.pop().unwrap(),
        value => value,
    };
    ctx.ret_slots[slot] = match buffer {
        Value::Bytes(bytes) => {
            if !super::map::check_mem(ctx, bytes.capacity()) { return FAULT_MEMORY as u8; }
            let Some(id) = super::binary::push_buffer(ctx, bytes) else { return FAULT_MEMORY as u8 };
            id
        }
        Value::Text(text) => {
            if !super::map::check_mem(ctx, text.capacity()) { return FAULT_MEMORY as u8; }
            let id = ctx.texts.len();
            ctx.texts.push(text);
            id as u64
        }
        _ => return FAULT_INVALID_VALUE as u8,
    };
    jit_safepoint(ctx)
}
