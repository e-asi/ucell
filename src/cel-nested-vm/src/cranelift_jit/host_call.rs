//! Typed calls from machine code to registered NIFs and structural pattern matching.
use super::{codecs, decode_entry_value, encode_entry_value, JitContext, ShapeLayout,
    ValueShape, FAULT_CODEC, FAULT_HOST_CALL, FAULT_INVALID_VALUE, FAULT_MEMORY};
use crate::{Fault, nif::{self, Argument}};
use std::collections::HashMap;
use std::{ops::Range, sync::Arc};
use celc_mir::const_table::{ConstTable, FastBuildHasher, Storage as ConstStorage};
use celc_mir::{heap_codec, nested::{Function, Reg}};

/// Pre-encoded flat word-slot table for Copy-typed constant lookup tables.
/// Eliminates per-call `Value::clone()`, validation, and `Vec` allocation.
enum FlatKeys {
    Dense { min: i64, indices: Vec<u32> },
    SparseInt(HashMap<i64, u32, FastBuildHasher>),
}

struct FlatConstTable {
    signed_key: bool,
    width: usize,
    slots: Vec<u64>,
    keys: FlatKeys,
    default_offset: Option<u32>,
}

impl FlatConstTable {
    fn encode_copy_value(shape: &ValueShape, value: &super::Value, out: &mut Vec<u64>) -> Option<()> {
        match (shape, value) {
            (ValueShape::I64, super::Value::I64(n)) => out.push(*n as u64),
            (ValueShape::U64, super::Value::U64(n)) => out.push(*n),
            (ValueShape::Narrow(k), super::Value::I64(n)) if k.signed() => out.push(*n as u64),
            (ValueShape::Narrow(_), super::Value::U64(n)) => out.push(*n),
            (ValueShape::Bool, super::Value::Bool(b)) => out.push(u64::from(*b)),
            (ValueShape::Char, super::Value::Char(c)) => out.push(u64::from(*c)),
            (ValueShape::Atom, super::Value::Atom(id)) => out.push(id.raw()),
            (ValueShape::Float(super::FloatKind::F32), super::Value::Float(celc_mir::sum_layout::FloatValue::F32(bits))) => {
                out.push(u64::from(*bits));
            }
            (ValueShape::Float(super::FloatKind::F64), super::Value::Float(celc_mir::sum_layout::FloatValue::F64(bits))) => {
                out.push(*bits);
            }
            (ValueShape::Struct { fields, .. }, super::Value::Record(values)) if fields.len() == values.len() => {
                for ((_, fshape), fval) in fields.iter().zip(values) {
                    Self::encode_copy_value(fshape, fval, out)?;
                }
            }
            (ValueShape::Option(inner), super::Value::None) => {
                let inner_w = ShapeLayout::of(inner)?.slots.len();
                out.push(0);
                out.resize(out.len() + inner_w, 0);
            }
            (ValueShape::Option(inner), super::Value::Some(payload)) => {
                out.push(1);
                Self::encode_copy_value(inner, payload, out)?;
            }
            (ValueShape::Result(ok, err), super::Value::Ok(payload)) => {
                let total = ShapeLayout::of(shape)?.slots.len();
                let start = out.len();
                out.push(0);
                Self::encode_copy_value(ok, payload, out)?;
                let _ = err;
                if out.len() < start + total {
                    out.resize(start + total, 0);
                }
            }
            (ValueShape::Result(ok, err), super::Value::Err(payload)) => {
                let total = ShapeLayout::of(shape)?.slots.len();
                let start = out.len();
                out.push(1);
                Self::encode_copy_value(err, payload, out)?;
                let _ = ok;
                if out.len() < start + total {
                    out.resize(start + total, 0);
                }
            }
            (ValueShape::Enum { variants, .. }, super::Value::Variant { tag, payload }) => {
                let total = ShapeLayout::of(shape)?.slots.len();
                let start = out.len();
                out.push(u64::from(*tag));
                if let Some(p) = payload {
                    let pshape = variants.get(*tag as usize)?.1.as_ref()?;
                    Self::encode_copy_value(pshape, p, out)?;
                }
                if out.len() < start + total {
                    out.resize(start + total, 0);
                }
            }
            _ => return None,
        }
        Some(())
    }

    fn try_from(table: &ConstTable) -> Option<Self> {
        if !table.result_shape.is_copy_value() && table.result_shape!=ValueShape::Atom {
            return None;
        }
        let signed_key = match &table.key_shape {
            ValueShape::I64 => true,
            ValueShape::U64 | ValueShape::Atom => false,
            ValueShape::Narrow(k) => k.signed(),
            _ => return None,
        };
        let width = ShapeLayout::of(&table.result_shape)?.slots.len();
        let mut slots = Vec::new();
        let default_offset = match &table.default {
            Some(val) => {
                let off = u32::try_from(slots.len()).ok()?;
                Self::encode_copy_value(&table.result_shape, val, &mut slots)?;
                Some(off)
            }
            None => None,
        };
        let keys = match &table.storage {
            ConstStorage::Dense { min, entries } => {
                let min64 = i64::try_from(*min).ok()?;
                let mut indices = vec![u32::MAX; entries.len()];
                for (i, item) in entries.iter().enumerate() {
                    if let Some(val) = item {
                        let off = u32::try_from(slots.len()).ok()?;
                        Self::encode_copy_value(&table.result_shape, val, &mut slots)?;
                        indices[i] = off;
                    }
                }
                FlatKeys::Dense { min: min64, indices }
            }
            ConstStorage::SparseInt(map) => {
                let mut flat_map = HashMap::with_capacity_and_hasher(map.len(), FastBuildHasher::default());
                for (&k, val) in map {
                    let k64 = if signed_key {
                        i64::try_from(k).ok()?
                    } else {
                        u64::try_from(k).ok()? as i64
                    };
                    let off = u32::try_from(slots.len()).ok()?;
                    Self::encode_copy_value(&table.result_shape, val, &mut slots)?;
                    flat_map.insert(k64, off);
                }
                FlatKeys::SparseInt(flat_map)
            }
            ConstStorage::Atoms(map) => {
                let mut flat_map=HashMap::with_capacity_and_hasher(map.len(),FastBuildHasher::default());
                for (&id,val) in map{
                    let off=u32::try_from(slots.len()).ok()?;
                    Self::encode_copy_value(&table.result_shape,val,&mut slots)?;
                    flat_map.insert(id.raw() as i64,off);
                }
                FlatKeys::SparseInt(flat_map)
            },
        };
        Some(Self { signed_key, width, slots, keys, default_offset })
    }

    #[inline(always)]
    fn lookup(&self, raw_word: u64) -> Option<&[u64]> {
        let key = raw_word as i64;
        let off = match &self.keys {
            FlatKeys::Dense { min, indices } => {
                let idx = if self.signed_key {
                    key.checked_sub(*min)
                } else {
                    raw_word.checked_sub(*min as u64).map(|d| d as i64)
                };
                match idx {
                    Some(i) if i >= 0 => {
                        let slot = indices.get(i as usize).copied().unwrap_or(u32::MAX);
                        if slot != u32::MAX { Some(slot) } else { self.default_offset }
                    }
                    _ => self.default_offset,
                }
            }
            FlatKeys::SparseInt(map) => map.get(&key).copied().or(self.default_offset),
        }?;
        let start = off as usize;
        Some(&self.slots[start..start + self.width])
    }
}

enum Target {
    Nif { module: String, function: String },
    TablePoint { callee: &'static str },
    Pattern(Arc<heap_codec::Prepared>),
    ConstTable(Arc<ConstTable>),
    FlatConstTable(Arc<FlatConstTable>),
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
        || celc_async_mir::owned::table_point_callee(name).is_some()
        || celc_mir::const_table::is_const_table(name)
        || (heap_codec::is_builtin(name) && super::heap_cells::classify_heap_intrinsic(name).is_none())
}

pub(super) fn intern(calls: &mut Calls, name: &str, function: &Function,
    args: &[Reg], dest: Option<Reg>) -> Result<u32, String> {
    let target = if let Some((module, function)) = crate::nif::parse_nif_callee(name) {
        Target::Nif { module: module.to_owned(), function: function.to_owned() }
    } else if let Some(callee) = celc_async_mir::owned::table_point_callee(name) {
        Target::TablePoint { callee }
    } else if let Some(table) = function.const_table(name).cloned() {
        if let Some(flat) = table.jit_encoding(FlatConstTable::try_from) {
            Target::FlatConstTable(flat)
        } else {
            Target::ConstTable(table)
        }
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
        Target::TablePoint { callee } => {
            let Some(host) = ctx.table_point_host else {
                ctx.codec_error = Some(format!("table point host not attached for {callee}"));
                return Err(FAULT_HOST_CALL as u8);
            };
            let mut stack_args = [super::Value::None, super::Value::None, super::Value::None];
            let argc = call.arguments.len();
            let mut heap_args;
            let args_slice: &mut [super::Value] = if argc <= 3 {
                for (slot, (shape, range)) in stack_args[..argc].iter_mut().zip(&call.arguments) {
                    let (value, _) = decode_entry_value(ctx, shape, &ctx.arg_slots[range.clone()]).ok_or(invalid)?;
                    *slot = value;
                }
                &mut stack_args[..argc]
            } else {
                heap_args = Vec::with_capacity(argc);
                for (shape, range) in &call.arguments {
                    let (value, _) = decode_entry_value(ctx, shape, &ctx.arg_slots[range.clone()]).ok_or(invalid)?;
                    heap_args.push(value);
                }
                &mut heap_args[..]
            };
            match host.table_point(callee, args_slice, call.result.as_ref()) {
                Ok(Some(reply)) => Some(reply),
                Ok(None) => {
                    ctx.codec_error = Some(format!("table point {callee} deferred by host"));
                    return Err(FAULT_HOST_CALL as u8);
                }
                Err(Fault::MemoryExceeded) => return Err(FAULT_MEMORY as u8),
                Err(Fault::InvalidPlan(message)) | Err(Fault::InvalidValue(message)) => {
                    ctx.codec_error = Some(message);
                    return Err(FAULT_HOST_CALL as u8);
                }
                Err(_) => return Err(invalid),
            }
        }
        Target::ConstTable(table) => {
            let (shape, range) = call.arguments.first().ok_or(invalid)?;
            let word = *ctx.arg_slots.get(range.clone()).and_then(|s| s.first()).ok_or(invalid)?;
            let found = match shape {
                ValueShape::I64 => table.lookup_i128(i128::from(word as i64)),
                ValueShape::U64 => table.lookup_i128(i128::from(word)),
                ValueShape::Narrow(kind) if kind.signed() => table.lookup_i128(i128::from(word as i64)),
                ValueShape::Narrow(_) => table.lookup_i128(i128::from(word)),
                ValueShape::Atom => {
                    let atom = super::lookup_atom(word).ok_or(invalid)?;
                    table.lookup_atom_id(atom)
                }
                _ => return Err(invalid),
            };
            let Some(val) = found else {
                return Err(super::FAULT_TRAP as u8);
            };
            Some(val.clone())
        }
        Target::FlatConstTable(_) => unreachable!("handled in invoke fast path"),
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
                super::Value::U64(n) => { ctx.ret_slots[0] = n; }
                super::Value::I64(n) => { ctx.ret_slots[0] = n as u64; }
                super::Value::Bool(b) => { ctx.ret_slots[0] = u64::from(b); }
                super::Value::Text(text) => {
                    if !super::map::check_mem(ctx,text.capacity()) {return Err(FAULT_MEMORY as u8);}
                    ctx.ret_slots[0]=ctx.texts.len() as u64;
                    ctx.texts.push(text);
                }
                super::Value::Bytes(bytes) => {
                    if !super::map::check_mem(ctx,bytes.capacity()) {return Err(FAULT_MEMORY as u8);}
                    ctx.ret_slots[0]=super::binary::push_buffer(ctx,bytes.into_vec()).ok_or(FAULT_MEMORY as u8)?;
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
    if ctx.slice_fuel <= 0 {
        let control = super::jit_safepoint(ctx);
        if control != 0 { return Err(control); }
    }
    Ok(())
}

#[inline]
fn finish_result_u64(ctx: &mut JitContext, res: Result<u64, String>) -> u8 {
    match res {
        Ok(v) => {
            ctx.ret_slots[0] = 0;
            ctx.ret_slots[1] = v;
        }
        Err(msg) => {
            if !super::map::check_mem(ctx, msg.capacity()) {
                return FAULT_MEMORY as u8;
            }
            ctx.ret_slots[0] = 1;
            ctx.ret_slots[1] = ctx.texts.len() as u64;
            ctx.texts.push(msg);
        }
    }
    ctx.slice_fuel -= 2;
    if ctx.slice_fuel <= 0 {
        return super::jit_safepoint(ctx);
    }
    0
}

#[inline]
fn finish_result_opt_binary(ctx: &mut JitContext, res: Result<Option<Vec<u8>>, String>) -> u8 {
    match res {
        Ok(None) => {
            ctx.ret_slots[0] = 0;
            ctx.ret_slots[1] = 0;
            ctx.ret_slots[2] = 0;
        }
        Ok(Some(bytes)) => {
            let cap = bytes.capacity();
            if !super::map::check_mem(ctx, cap) {
                return FAULT_MEMORY as u8;
            }
            let Some(handle) = super::binary::push_buffer(ctx, bytes) else {
                return FAULT_MEMORY as u8;
            };
            ctx.ret_slots[0] = 0;
            ctx.ret_slots[1] = 1;
            ctx.ret_slots[2] = handle;
        }
        Err(msg) => {
            if !super::map::check_mem(ctx, msg.capacity()) {
                return FAULT_MEMORY as u8;
            }
            ctx.ret_slots[0] = 1;
            ctx.ret_slots[1] = ctx.texts.len() as u64;
            ctx.ret_slots[2] = 0;
            ctx.texts.push(msg);
        }
    }
    ctx.slice_fuel -= 2;
    if ctx.slice_fuel <= 0 {
        return super::jit_safepoint(ctx);
    }
    0
}

#[inline]
fn try_fast_table_point(ctx: &mut JitContext, callee: &str) -> Option<u8> {
    let host = ctx.table_point_host?;
    match callee {
        "std::time::monotonic_ns" => {
            ctx.ret_slots[0] = host.monotonic_raw("monotonic_ns")?;
            ctx.slice_fuel -= 1;
            return Some(if ctx.slice_fuel <= 0 { super::jit_safepoint(ctx) } else { 0 });
        }
        "std::time::monotonic_us" => {
            ctx.ret_slots[0] = host.monotonic_raw("monotonic_us")?;
            ctx.slice_fuel -= 1;
            return Some(if ctx.slice_fuel <= 0 { super::jit_safepoint(ctx) } else { 0 });
        }
        "std::time::monotonic_ms" => {
            ctx.ret_slots[0] = host.monotonic_raw("monotonic_ms")?;
            ctx.slice_fuel -= 1;
            return Some(if ctx.slice_fuel <= 0 { super::jit_safepoint(ctx) } else { 0 });
        }
        "std::process_dict::get" => {
            let key = ctx.binaries.get(ctx.arg_slots[0] as usize)?;
            let res = host.pdict_get_raw(key)?;
            return Some(finish_result_opt_binary(ctx, res));
        }
        "std::process_dict::put" => {
            let key = ctx.binaries.get(ctx.arg_slots[0] as usize)?;
            let val = ctx.binaries.get(ctx.arg_slots[1] as usize)?;
            let res = host.pdict_put_raw(key, val)?;
            return Some(finish_result_opt_binary(ctx, res));
        }
        "std::process_dict::erase" => {
            let key = ctx.binaries.get(ctx.arg_slots[0] as usize)?;
            let res = host.pdict_erase_raw(key)?;
            return Some(finish_result_opt_binary(ctx, res));
        }
        "std::process_dict::size" => {
            let res = host.pdict_size_raw()?;
            return Some(finish_result_u64(ctx, res));
        }
        "std::table::get" | "std::ordered_set_table::get" => {
            let ordered = callee.starts_with("std::ordered");
            let id = ctx.arg_slots[0];
            let key = ctx.binaries.get(ctx.arg_slots[1] as usize)?;
            let res = host.table_get_raw(ordered, id, key)?;
            return Some(finish_result_opt_binary(ctx, res));
        }
        "std::table::put"
        | "std::table::put_if_absent"
        | "std::ordered_set_table::put"
        | "std::ordered_set_table::put_if_absent" => {
            let ordered = callee.starts_with("std::ordered");
            let if_absent = callee.ends_with("if_absent");
            let id = ctx.arg_slots[0];
            let key = ctx.binaries.get(ctx.arg_slots[1] as usize)?;
            let val = ctx.binaries.get(ctx.arg_slots[2] as usize)?;
            let res = host.table_put_raw(ordered, id, key, val, if_absent)?.map(u64::from);
            return Some(finish_result_u64(ctx, res));
        }
        "std::table::remove" | "std::ordered_set_table::remove" => {
            let ordered = callee.starts_with("std::ordered");
            let id = ctx.arg_slots[0];
            let key = ctx.binaries.get(ctx.arg_slots[1] as usize)?;
            let res = host.table_remove_raw(ordered, id, key)?.map(u64::from);
            return Some(finish_result_u64(ctx, res));
        }
        "std::table::len" | "std::ordered_set_table::len" => {
            let ordered = callee.starts_with("std::ordered");
            let id = ctx.arg_slots[0];
            let res = host.table_len_raw(ordered, id)?;
            return Some(finish_result_u64(ctx, res));
        }
        "std::atomic::load_u64" => {
            let res = host.atomic_registry()?.atomic_u64(crate::concurrent::AtomicU64Op::Load, ctx.arg_slots[0], 0);
            return Some(finish_result_u64(ctx, res));
        }
        "std::atomic::store_u64" => {
            let res = host.atomic_registry()?.atomic_u64(crate::concurrent::AtomicU64Op::Store, ctx.arg_slots[0], ctx.arg_slots[1]);
            return Some(finish_result_u64(ctx, res));
        }
        "std::atomic::fetch_add_u64" => {
            let res = host.atomic_registry()?.atomic_u64(crate::concurrent::AtomicU64Op::FetchAdd, ctx.arg_slots[0], ctx.arg_slots[1]);
            return Some(finish_result_u64(ctx, res));
        }
        _ => None,
    }
}

pub(super) extern "C" fn invoke(raw: *mut JitContext, index: u32) -> u8 {
    let ctx = unsafe { &mut *raw };
    // The executing CompiledProgram pins the immutable call signatures.
    let calls = unsafe { &*ctx.host_calls };
    let Some(call) = calls.get(index as usize) else { return FAULT_INVALID_VALUE as u8 };
    // Zero-allocation fast path for pre-encoded Copy ConstTable lookups.
    if let Target::FlatConstTable(ref flat) = call.target {
        ctx.slice_fuel -= 1;
        if ctx.slice_fuel <= 0 {
            let control = super::jit_safepoint(ctx);
            if control != 0 {
                return control;
            }
        }
        let word = ctx.arg_slots[0];
        let Some(src) = flat.lookup(word) else {
            return super::FAULT_TRAP as u8;
        };
        ctx.ret_slots[..flat.width].copy_from_slice(src);
        return 0;
    }
    if let Target::TablePoint { callee } = call.target {
        if let Some(status) = try_fast_table_point(ctx, callee) {
            return status;
        }
    }
    execute(ctx, call).err().unwrap_or(0)
}
