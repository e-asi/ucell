//! Heap intrinsics for compiled entry points whose ABI carries VM heap values.
//! Slots in generated code index a private table of retained host values. Only
//! the values cross the entry boundary; an index is meaningful for one run.
use super::{
    FAULT_CODEC, FAULT_INVALID_VALUE, FAULT_MEMORY, JitContext, Value, ValueShape, codecs,
    decode_entry_value, encode_entry_value, jit_safepoint, map,
};
use crate::eval::{logical_value_bytes, typed_logical_bytes};
use indexmap::IndexMap;
use std::sync::Arc;
use ucellc_mir::heap_codec::{self, Prepared};

pub(super) type Operations = IndexMap<String, Arc<Prepared>>;

pub(super) fn intern(ops: &mut Operations, name: &str) -> Result<u32, String> {
    let index = match ops.get_index_of(name) {
        Some(index) => index,
        None => {
            ops.insert_full(name.to_owned(), heap_codec::prepared(name)?)
                .0
        }
    };
    u32::try_from(index).map_err(|_| "too many host heap operations".into())
}

pub(super) fn import(ctx: &mut JitContext, value: &Value) -> Option<u64> {
    let size = logical_value_bytes(value).ok()?;
    if !map::check_mem(ctx, size) {
        return None;
    }
    let retained = match value {
        Value::U64(raw) => heap_codec::OwnedHandle::try_retain(*raw)
            .map(Value::Owned).unwrap_or(Value::U64(*raw)),
        other => other.clone(),
    };
    Some(store(ctx, retained))
}

fn store(ctx: &mut JitContext, value: Value) -> u64 {
    let id = ctx.host_cells.len() as u64;
    ctx.host_cells.push(value);
    id
}

fn preflight(ctx: &mut JitContext, scratch: usize, work: u64) -> Result<(), u32> {
    let peak = ctx.heap_bytes.checked_add(scratch).ok_or(FAULT_MEMORY)?;
    if peak > ctx.max_memory_bytes {
        return Err(FAULT_MEMORY);
    }
    ctx.peak_heap_bytes = ctx.peak_heap_bytes.max(peak);
    ctx.slice_fuel = ctx
        .slice_fuel
        .saturating_sub(i64::try_from(work).unwrap_or(i64::MAX));
    let fault = jit_safepoint(ctx);
    if fault != 0 {
        return Err(u32::from(fault));
    }
    Ok(())
}

pub(super) fn check_result(ctx: &mut JitContext, shape: &ValueShape) -> Result<(), u32> {
    let (bytes, work) = codecs::measure(ctx, shape, &ctx.ret_slots).ok_or(FAULT_INVALID_VALUE)?;
    preflight(ctx, bytes, work)
}

fn write_payload(
    ctx: &mut JitContext,
    tag: u64,
    shape: &ValueShape,
    value: &Value,
) -> Result<(), u32> {
    let bytes = typed_logical_bytes(value, shape).map_err(|_| FAULT_MEMORY)?;
    preflight(ctx, bytes, 1 + bytes as u64 / 8)?;
    let mut result = vec![tag];
    let encoded = encode_entry_value(ctx, shape, value, &mut result);
    if ctx.fault == FAULT_MEMORY || ctx.heap_bytes > ctx.max_memory_bytes {
        return Err(FAULT_MEMORY);
    }
    encoded.ok_or(FAULT_INVALID_VALUE)?;
    ctx.ret_slots.fill(0);
    ctx.ret_slots
        .get_mut(..result.len())
        .ok_or(FAULT_INVALID_VALUE)?
        .copy_from_slice(&result);
    Ok(())
}

fn pack(ctx: &mut JitContext, op: &Prepared) -> Result<(), u32> {
    let shape = op.shape();
    let (bytes, work) = codecs::measure(ctx, shape, &ctx.arg_slots).ok_or(FAULT_INVALID_VALUE)?;
    // The decoded payload and the snapshot retained by the cell can coexist.
    preflight(ctx, bytes.saturating_mul(2), work)?;
    let (value, _) = decode_entry_value(ctx, shape, &ctx.arg_slots).ok_or(FAULT_INVALID_VALUE)?;
    let result = op.execute_lazy(&[&value]).map_err(|msg| {
        ctx.codec_error = Some(msg);
        FAULT_CODEC
    })?;
    match result {
        Value::Ok(field) => {
            let field_bytes = logical_value_bytes(&field).map_err(|_| FAULT_MEMORY)?;
            if !map::check_mem(ctx, bytes.saturating_add(field_bytes)) {
                return Err(FAULT_MEMORY);
            }
            let id = store(ctx, *field);
            ctx.ret_slots[0] = 0;
            ctx.ret_slots[1] = id;
            Ok(())
        }
        Value::Err(error) => write_payload(ctx, 1, &ValueShape::HeapText, &error),
        _ => Err(FAULT_INVALID_VALUE),
    }
}

fn unpack(ctx: &mut JitContext, op: &Prepared) -> Result<(), u32> {
    let field = ctx
        .host_cells
        .get(ctx.arg_slots[0] as usize)
        .ok_or(FAULT_INVALID_VALUE)?;
    if let Value::Bytes(bytes) = field {
        // Portable nodes from a wire/checkpoint are decoded by the same typed
        // intrinsic as MIR. Borrow the bytes instead of cloning the carrier.
        let len = bytes.len();
        preflight(ctx, len, len as u64)?;
        let result = op
            .execute(&[&ctx.host_cells[ctx.arg_slots[0] as usize]])
            .map_err(|msg| {
                ctx.codec_error = Some(msg);
                FAULT_CODEC
            })?;
        return match result {
            Value::Ok(payload) => write_payload(ctx, 0, op.shape(), &payload),
            Value::Err(error) => write_payload(ctx, 1, &ValueShape::HeapText, &error),
            _ => Err(FAULT_INVALID_VALUE),
        };
    }
    let handle = field.clone();
    match op.with_local_payload(&handle, |payload| {
        write_payload(ctx, 0, op.shape(), payload)
    }) {
        Ok(result) => result,
        Err(msg) => write_payload(ctx, 1, &ValueShape::HeapText, &Value::Text(msg)),
    }
}

pub(super) extern "C" fn jit_host_heap(raw: *mut JitContext, id: u32) -> u8 {
    let ctx = unsafe { &mut *raw };
    // CompiledProgram owns this immutable table for the entire trampoline call.
    let ops = unsafe { &*ctx.host_heap_ops };
    let Some((_, op)) = ops.get_index(id as usize) else {
        return FAULT_INVALID_VALUE as u8;
    };
    let result = match op.operation_code() {
        0 | 3 => pack(ctx, op),
        1 | 4 => unpack(ctx, op),
        _ => Err(FAULT_INVALID_VALUE),
    };
    result.err().unwrap_or(0) as u8
}
