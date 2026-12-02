//! Function, CFG, safepoint, call, and C-ABI trampoline lowering for Cranelift JIT.

use std::collections::HashMap;

use cranelift_codegen::ir::condcodes::IntCC;
use cranelift_codegen::ir::{
    types, AbiParam, Block, FuncRef, InstBuilder, MemFlags, Signature, Value as ClifVal,
};
use cranelift_codegen::isa::CallConv;
use cranelift_codegen::Context;
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext, Variable};
use cranelift_jit::JITModule;
use cranelift_module::{FuncId, Linkage, Module};
use ucellc_mir::nested::{Block as MirBlock, Exit, Function, Op, Reg};
use ucellc_mir::sum_layout::ValueShape;
use ucellc_mir::vector_liveness::VectorPlan;

use super::fuel_register::{self, Counter, MeteredImport};
use super::heap_cells::{classify_heap_intrinsic, HeapIntrinsic};
use super::ops::{lower_clone_value, lower_op, pack_slot_to_i64, unpack_slot_from_i64};
use super::{
    intern_clone_shape, needs_deep_clone, print_builtin_kind, ShapeLayout, FAULT_DEPTH,
    FAULT_TRAP, OFF_ARG_SLOTS, OFF_FAULT, OFF_STACK_FLOOR, OFF_PEAK_DEPTH, OFF_RET_SLOTS,
    OFF_VEC_TMP,
};

pub(super) struct RuntimeHelperIds {
    pub safepoint: FuncId,
    grow_stack: FuncId,
    pub codec: FuncId,
    pub value_codec: FuncId,
    pub frem_f32: FuncId,
    pub frem_f64: FuncId,
    pub print: FuncId,
    pub wide_op: FuncId,
    pub binary_new: FuncId,
    pub binary_clone: FuncId,
    pub binary_push: FuncId,
    pub binary_push_pair: FuncId,
    pub binary_concat: FuncId,
    pub binary_eq: FuncId,
    pub binary_slice: FuncId,
    pub vec_new: FuncId,
    pub vec_clone: FuncId,
    pub vec_len: FuncId,
    pub vec_cap: FuncId,
    pub vec_push1: FuncId,
    pub vec_push_tmp: FuncId,
    pub vec_push_tmp_len: FuncId,
    pub vec_set1: FuncId,
    pub vec_set_tmp: FuncId,
    pub vec_insert1: FuncId,
    pub vec_insert_tmp: FuncId,
    pub vec_eq: FuncId,
    pub vec_slice: FuncId,
    pub vec_from: FuncId,
    pub vec_clear: FuncId,
    pub vec_reserve: FuncId,
    pub vec_extend: FuncId,
    pub vec_truncate: FuncId,
    pub vec_reverse: FuncId,
    pub vec_swap: FuncId,
    pub vec_pop: FuncId,
    pub vec_remove: FuncId,
    pub map_new: FuncId,
    pub map_string_key: FuncId,
    pub map_clone: FuncId,
    pub map_len: FuncId,
    pub map_at: FuncId,
    pub map_put1: FuncId,
    pub map_get1: FuncId,
    pub map_remove1: FuncId,
    pub map_put_tmp: FuncId,
    pub map_get_tmp: FuncId,
    pub map_remove_tmp: FuncId,
    pub map_eq: FuncId,
    pub text_clone: FuncId,
    pub text_len: FuncId,
    pub text_eq: FuncId,
    pub text_concat: FuncId,
    pub text_append_word: FuncId,
    pub text_slice: FuncId,
    pub text_splice: FuncId,
    pub text_truncate: FuncId,
    pub text_query: FuncId,
    pub heap_pack: FuncId,
    pub host_heap: FuncId,
    pub host_call: FuncId,
    pub heap_unpack: FuncId,
    pub deep_clone: FuncId,
}

#[allow(dead_code)]
pub(super) struct RuntimeHelperRefs {
    pub safepoint: MeteredImport,
    pub codec: MeteredImport,
    pub value_codec: MeteredImport,
    pub frem_f32: FuncRef,
    pub frem_f64: FuncRef,
    pub print: FuncRef,
    pub wide_op: FuncRef,
    pub binary_new: FuncRef,
    pub binary_clone: FuncRef,
    pub binary_push: FuncRef,
    pub binary_push_pair: FuncRef,
    pub binary_concat: FuncRef,
    pub binary_eq: FuncRef,
    pub binary_slice: FuncRef,
    pub vec_new: FuncRef,
    pub vec_clone: FuncRef,
    pub vec_len: FuncRef,
    pub vec_cap: FuncRef,
    pub vec_push1: FuncRef,
    pub vec_push_tmp: FuncRef,
    pub vec_push_tmp_len: FuncRef,
    pub vec_set1: FuncRef,
    pub vec_set_tmp: FuncRef,
    pub vec_insert1: FuncRef,
    pub vec_insert_tmp: FuncRef,
    pub vec_eq: FuncRef,
    pub vec_slice: FuncRef,
    pub vec_from: FuncRef,
    pub vec_clear: FuncRef,
    pub vec_reserve: FuncRef,
    pub vec_extend: FuncRef,
    pub vec_truncate: FuncRef,
    pub vec_reverse: FuncRef,
    pub vec_swap: FuncRef,
    pub vec_pop: FuncRef,
    pub vec_remove: FuncRef,
    pub map_new: FuncRef,
    pub map_string_key: FuncRef,
    pub map_clone: FuncRef,
    pub map_len: FuncRef,
    pub map_at: MeteredImport,
    pub map_put1: FuncRef,
    pub map_get1: FuncRef,
    pub map_remove1: FuncRef,
    pub map_put_tmp: FuncRef,
    pub map_get_tmp: FuncRef,
    pub map_remove_tmp: FuncRef,
    pub map_eq: FuncRef,
    pub text_clone: FuncRef,
    pub text_len: FuncRef,
    pub text_eq: FuncRef,
    pub text_concat: FuncRef,
    pub text_append_word: FuncRef,
    pub text_slice: FuncRef,
    pub text_splice: FuncRef,
    pub text_truncate: FuncRef,
    pub text_query: FuncRef,
    pub heap_pack: FuncRef,
    pub host_heap: MeteredImport,
    pub host_call: MeteredImport,
    pub heap_unpack: FuncRef,
    pub deep_clone: FuncRef,
}

impl RuntimeHelperIds {
    pub(super) fn declare(module: &mut JITModule, ptr_ty: types::Type) -> Result<Self, String> {
        let decl = |module: &mut JITModule,
                    name: &str,
                    params: &[types::Type],
                    rets: &[types::Type]|
         -> Result<FuncId, String> {
            let mut sig = module.make_signature();
            for &p in params {
                sig.params.push(AbiParam::new(p));
            }
            for &r in rets {
                sig.returns.push(AbiParam::new(r));
            }
            module
                .declare_function(name, Linkage::Import, &sig)
                .map_err(|e| format!("declare {name}: {e}"))
        };
        Ok(Self {
            safepoint: decl(module, "ucell_jit_safepoint", &[ptr_ty], &[types::I8])?,
            grow_stack: decl(module, "ucell_jit_grow_stack", &[ptr_ty, types::I64, ptr_ty], &[types::I32])?,
            frem_f32: decl(module, "ucell_jit_frem_f32", &[types::F32, types::F32], &[types::F32])?,
            frem_f64: decl(module, "ucell_jit_frem_f64", &[types::F64, types::F64], &[types::F64])?,
            print: decl(module, "ucell_jit_print", &[ptr_ty, types::I8, types::I64], &[])?,
            wide_op: decl(
                module,
                "ucell_jit_wide_op",
                &[ptr_ty, types::I32, types::I64, types::I64, types::I64, types::I64],
                &[types::I8],
            )?,
            binary_new: decl(module, "ucell_jit_binary_new", &[ptr_ty], &[types::I64])?,
            binary_clone: decl(module, "ucell_jit_binary_clone", &[ptr_ty, types::I64], &[types::I64])?,
            binary_push: decl(
                module,
                "ucell_jit_binary_push",
                &[ptr_ty, types::I64, types::I64, types::I8, types::I8],
                &[types::I64],
            )?,
            binary_push_pair: decl(module, "ucell_jit_binary_push_pair",
                &[ptr_ty, types::I64, types::I64, types::I64], &[])?,
            binary_concat: decl(
                module,
                "ucell_jit_binary_concat",
                &[ptr_ty, types::I64, types::I64, types::I8],
                &[types::I64],
            )?,
            binary_eq: decl(
                module,
                "ucell_jit_binary_eq",
                &[ptr_ty, types::I64, types::I64],
                &[types::I8],
            )?,
            binary_slice: decl(
                module,
                "ucell_jit_binary_slice",
                &[ptr_ty, types::I64, types::I64, types::I8, types::I64, types::I8],
                &[types::I64],
            )?,
            vec_new: decl(
                module,
                "ucell_jit_vec_new",
                &[ptr_ty, types::I32, types::I64, types::I64, types::I8],
                &[types::I64],
            )?,
            vec_clone: decl(module, "ucell_jit_vec_clone", &[ptr_ty, types::I64], &[types::I64])?,
            vec_len: decl(module, "ucell_jit_vec_len", &[ptr_ty, types::I64], &[types::I64])?,
            vec_cap: decl(module, "ucell_jit_vec_cap", &[ptr_ty, types::I64], &[types::I64])?,
            vec_push1: decl(
                module,
                "ucell_jit_vec_push1",
                &[ptr_ty, types::I64, types::I64, types::I8],
                &[types::I64],
            )?,
            vec_push_tmp: decl(
                module,
                "ucell_jit_vec_push_tmp",
                &[ptr_ty, types::I64, types::I8],
                &[types::I64],
            )?,
            vec_push_tmp_len: decl(module, "ucell_jit_vec_push_tmp_len", &[ptr_ty, types::I64], &[types::I64])?,
            vec_set1: decl(
                module,
                "ucell_jit_vec_set1",
                &[ptr_ty, types::I64, types::I64, types::I8, types::I64, types::I8],
                &[types::I64],
            )?,
            vec_set_tmp: decl(
                module,
                "ucell_jit_vec_set_tmp",
                &[ptr_ty, types::I64, types::I64, types::I8, types::I8],
                &[types::I64],
            )?,
            vec_insert1: decl(
                module,
                "ucell_jit_vec_insert1",
                &[ptr_ty, types::I64, types::I64, types::I8, types::I64, types::I8],
                &[types::I64],
            )?,
            vec_insert_tmp: decl(
                module,
                "ucell_jit_vec_insert_tmp",
                &[ptr_ty, types::I64, types::I64, types::I8, types::I8],
                &[types::I64],
            )?,
            vec_eq: decl(
                module,
                "ucell_jit_vec_eq",
                &[ptr_ty, types::I64, types::I64],
                &[types::I8],
            )?,
            vec_slice: decl(
                module,
                "ucell_jit_vec_slice",
                &[ptr_ty, types::I64, types::I64, types::I8, types::I64, types::I8, types::I32],
                &[types::I64],
            )?,
            vec_from: decl(
                module,
                "ucell_jit_vec_from",
                &[ptr_ty, types::I64, types::I64, types::I32],
                &[types::I64],
            )?,
            vec_clear: decl(
                module,
                "ucell_jit_vec_clear",
                &[ptr_ty, types::I64, types::I8, types::I8],
                &[types::I64],
            )?,
            vec_reserve: decl(
                module,
                "ucell_jit_vec_reserve",
                &[ptr_ty, types::I64, types::I64, types::I8, types::I8],
                &[types::I64],
            )?,
            vec_extend: decl(
                module,
                "ucell_jit_vec_extend",
                &[ptr_ty, types::I64, types::I64, types::I8, types::I32],
                &[types::I64],
            )?,
            vec_truncate: decl(
                module,
                "ucell_jit_vec_truncate",
                &[ptr_ty, types::I64, types::I64, types::I8, types::I8],
                &[types::I64],
            )?,
            vec_reverse: decl(
                module,
                "ucell_jit_vec_reverse",
                &[ptr_ty, types::I64, types::I8],
                &[types::I64],
            )?,
            vec_swap: decl(
                module,
                "ucell_jit_vec_swap",
                &[ptr_ty, types::I64, types::I64, types::I8, types::I64, types::I8, types::I8],
                &[types::I64],
            )?,
            vec_pop: decl(
                module,
                "ucell_jit_vec_pop",
                &[ptr_ty, types::I64, types::I8],
                &[types::I64],
            )?,
            vec_remove: decl(
                module,
                "ucell_jit_vec_remove",
                &[ptr_ty, types::I64, types::I64, types::I8, types::I8],
                &[types::I64],
            )?,
            map_string_key: decl(module, "ucell_jit_map_string_key", &[ptr_ty, types::I64, types::I8], &[types::I64])?,
            map_new: decl(
                module,
                "ucell_jit_map_new",
                &[ptr_ty, types::I32, types::I32, types::I64],
                &[types::I64],
            )?,
            map_clone: decl(module, "ucell_jit_map_clone", &[ptr_ty, types::I64], &[types::I64])?,
            map_len: decl(module, "ucell_jit_map_len", &[ptr_ty, types::I64], &[types::I64])?,
            map_at: decl(module, "ucell_jit_map_at", &[ptr_ty, types::I64, types::I64, types::I8], &[])?,
            map_put1: decl(
                module,
                "ucell_jit_map_put1",
                &[ptr_ty, types::I64, types::I64, types::I64, types::I8],
                &[types::I64],
            )?,
            map_get1: decl(
                module,
                "ucell_jit_map_get1",
                &[ptr_ty, types::I64, types::I64],
                &[types::I8],
            )?,
            map_remove1: decl(
                module,
                "ucell_jit_map_remove1",
                &[ptr_ty, types::I64, types::I64, types::I8],
                &[types::I64],
            )?,
            map_put_tmp: decl(
                module,
                "ucell_jit_map_put_tmp",
                &[ptr_ty, types::I64, types::I8],
                &[types::I64],
            )?,
            map_get_tmp: decl(
                module,
                "ucell_jit_map_get_tmp",
                &[ptr_ty, types::I64],
                &[types::I8],
            )?,
            map_remove_tmp: decl(
                module,
                "ucell_jit_map_remove_tmp",
                &[ptr_ty, types::I64, types::I8],
                &[types::I64],
            )?,
            map_eq: decl(
                module,
                "ucell_jit_map_eq",
                &[ptr_ty, types::I64, types::I64],
                &[types::I8],
            )?,
            text_clone: decl(module, "ucell_jit_text_clone", &[ptr_ty, types::I64], &[types::I64])?,
            text_len: decl(module, "ucell_jit_text_len", &[ptr_ty, types::I64], &[types::I64])?,
            text_eq: decl(
                module,
                "ucell_jit_text_eq",
                &[ptr_ty, types::I64, types::I64],
                &[types::I8],
            )?,
            text_append_word: decl(module, "ucell_jit_text_append_word",
                &[ptr_ty, types::I64, types::I64, types::I8], &[types::I64])?,
            text_concat: decl(
                module,
                "ucell_jit_text_concat",
                &[ptr_ty, types::I64, types::I64, types::I8, types::I8],
                &[types::I64],
            )?,
            text_slice: decl(
                module,
                "ucell_jit_text_slice",
                &[ptr_ty, types::I64, types::I64, types::I8, types::I64, types::I8],
                &[types::I64],
            )?,
            text_splice: decl(
                module,
                "ucell_jit_text_splice",
                &[ptr_ty, types::I64, types::I64, types::I8, types::I64, types::I8, types::I64],
                &[types::I64],
            )?,
            text_truncate: decl(
                module,
                "ucell_jit_text_truncate",
                &[ptr_ty, types::I64, types::I64, types::I8],
                &[types::I64],
            )?,
            text_query: decl(
                module,
                "ucell_jit_text_query",
                &[ptr_ty, types::I64, types::I64, types::I8],
                &[types::I8],
            )?,
            heap_pack: decl(
                module,
                "ucell_jit_heap_pack",
                &[ptr_ty, types::I32, types::I8],
                &[types::I64],
            )?,
            host_heap: decl(module, "ucell_jit_host_heap", &[ptr_ty, types::I32], &[types::I8])?,
            host_call: decl(module, "ucell_jit_host_call", &[ptr_ty, types::I32], &[types::I8])?,
            heap_unpack: decl(
                module,
                "ucell_jit_heap_unpack",
                &[ptr_ty, types::I64, types::I8, types::I32],
                &[types::I8],
            )?,
            deep_clone: decl(
                module,
                "ucell_jit_deep_clone",
                &[ptr_ty, types::I32],
                &[],
            )?,
            codec: decl(module, "ucell_jit_codec", &[ptr_ty, types::I32, types::I64], &[types::I8])?,
            value_codec: decl(module, "ucell_jit_value_codec", &[ptr_ty, types::I32], &[types::I8])?,
        })
    }

    fn declare_in_func(&self, module: &mut JITModule, func: &mut cranelift_codegen::ir::Function, fuel: Counter) -> RuntimeHelperRefs {
        RuntimeHelperRefs {
            safepoint: MeteredImport::new(module.declare_func_in_func(self.safepoint, func), fuel),
            frem_f32: module.declare_func_in_func(self.frem_f32, func),
            frem_f64: module.declare_func_in_func(self.frem_f64, func),
            print: module.declare_func_in_func(self.print, func),
            wide_op: module.declare_func_in_func(self.wide_op, func),
            binary_new: module.declare_func_in_func(self.binary_new, func),
            binary_clone: module.declare_func_in_func(self.binary_clone, func),
            binary_push: module.declare_func_in_func(self.binary_push, func),
            binary_push_pair: module.declare_func_in_func(self.binary_push_pair, func),
            binary_concat: module.declare_func_in_func(self.binary_concat, func),
            binary_eq: module.declare_func_in_func(self.binary_eq, func),
            binary_slice: module.declare_func_in_func(self.binary_slice, func),
            vec_new: module.declare_func_in_func(self.vec_new, func),
            vec_clone: module.declare_func_in_func(self.vec_clone, func),
            vec_len: module.declare_func_in_func(self.vec_len, func),
            vec_cap: module.declare_func_in_func(self.vec_cap, func),
            vec_push1: module.declare_func_in_func(self.vec_push1, func),
            vec_push_tmp: module.declare_func_in_func(self.vec_push_tmp, func),
            vec_push_tmp_len: module.declare_func_in_func(self.vec_push_tmp_len, func),
            vec_set1: module.declare_func_in_func(self.vec_set1, func),
            vec_set_tmp: module.declare_func_in_func(self.vec_set_tmp, func),
            vec_insert1: module.declare_func_in_func(self.vec_insert1, func),
            vec_insert_tmp: module.declare_func_in_func(self.vec_insert_tmp, func),
            vec_eq: module.declare_func_in_func(self.vec_eq, func),
            vec_slice: module.declare_func_in_func(self.vec_slice, func),
            vec_from: module.declare_func_in_func(self.vec_from, func),
            vec_clear: module.declare_func_in_func(self.vec_clear, func),
            vec_reserve: module.declare_func_in_func(self.vec_reserve, func),
            vec_extend: module.declare_func_in_func(self.vec_extend, func),
            vec_truncate: module.declare_func_in_func(self.vec_truncate, func),
            vec_reverse: module.declare_func_in_func(self.vec_reverse, func),
            vec_swap: module.declare_func_in_func(self.vec_swap, func),
            vec_pop: module.declare_func_in_func(self.vec_pop, func),
            vec_remove: module.declare_func_in_func(self.vec_remove, func),
            map_new: module.declare_func_in_func(self.map_new, func),
            map_string_key: module.declare_func_in_func(self.map_string_key, func),
            map_clone: module.declare_func_in_func(self.map_clone, func),
            map_len: module.declare_func_in_func(self.map_len, func),
            map_at: MeteredImport::new(module.declare_func_in_func(self.map_at, func), fuel),
            map_put1: module.declare_func_in_func(self.map_put1, func),
            map_get1: module.declare_func_in_func(self.map_get1, func),
            map_remove1: module.declare_func_in_func(self.map_remove1, func),
            map_put_tmp: module.declare_func_in_func(self.map_put_tmp, func),
            map_get_tmp: module.declare_func_in_func(self.map_get_tmp, func),
            map_remove_tmp: module.declare_func_in_func(self.map_remove_tmp, func),
            map_eq: module.declare_func_in_func(self.map_eq, func),
            text_clone: module.declare_func_in_func(self.text_clone, func),
            text_len: module.declare_func_in_func(self.text_len, func),
            text_eq: module.declare_func_in_func(self.text_eq, func),
            text_concat: module.declare_func_in_func(self.text_concat, func),
            text_append_word: module.declare_func_in_func(self.text_append_word, func),
            text_slice: module.declare_func_in_func(self.text_slice, func),
            text_splice: module.declare_func_in_func(self.text_splice, func),
            text_truncate: module.declare_func_in_func(self.text_truncate, func),
            text_query: module.declare_func_in_func(self.text_query, func),
            heap_pack: module.declare_func_in_func(self.heap_pack, func),
            host_heap: MeteredImport::new(module.declare_func_in_func(self.host_heap, func), fuel),
            host_call: MeteredImport::new(module.declare_func_in_func(self.host_call, func), fuel),
            heap_unpack: module.declare_func_in_func(self.heap_unpack, func),
            deep_clone: module.declare_func_in_func(self.deep_clone, func),
            codec: MeteredImport::new(module.declare_func_in_func(self.codec, func), fuel),
            value_codec: MeteredImport::new(module.declare_func_in_func(self.value_codec, func), fuel),
        }
    }
}

pub(super) fn slot_base(builder: &mut FunctionBuilder, ctx: ClifVal, field: i32) -> ClifVal {
    let ptr_ty = builder.func.dfg.value_type(ctx);
    builder.ins().load(ptr_ty, MemFlags::trusted(), ctx, field)
}

pub(super) fn load_slot(builder: &mut FunctionBuilder, ctx: ClifVal, field: i32, byte: i32) -> ClifVal {
    let base = slot_base(builder, ctx, field);
    builder.ins().load(types::I64, MemFlags::trusted(), base, byte)
}

pub(super) fn store_slot(builder: &mut FunctionBuilder, ctx: ClifVal, field: i32, byte: i32, value: ClifVal) {
    let base = slot_base(builder, ctx, field);
    builder.ins().store(MemFlags::trusted(), value, base, byte);
}

/// Materialize one aggregate with a single load of the scratch address.
/// No runtime call can replace the scratch view between these stores.
pub(super) fn store_slots(
    builder: &mut FunctionBuilder, ctx: ClifVal, field: i32, values: &[ClifVal], slot_types: &[types::Type],
) {
    debug_assert_eq!(values.len(), slot_types.len());
    let base = slot_base(builder, ctx, field);
    for (i, (&value, &ty)) in values.iter().zip(slot_types).enumerate() {
        let raw = pack_slot_to_i64(builder, value, ty);
        builder.ins().store(MemFlags::trusted(), raw, base, i as i32 * 8);
    }
}

// Keep the common scalar calling convention. Wider calls stage their
// flattened arguments in call-local scratch, read into SSA at callee entry.
const DIRECT_ARGUMENT_SLOTS: usize = 32;

fn direct_arguments(func: &Function) -> Result<bool, String> {
    Ok(super::slots::argument_width(func).ok_or("invalid parameter shape")? <= DIRECT_ARGUMENT_SLOTS)
}

// A call tree made only of scalar operations and calls to itself cannot grow
// the arena or reenter another guest tree. Previously visited depths therefore
// have exactly the same footprint for the lifetime of this invocation.
fn scalar_self_recursion(func: &Function) -> bool {
    if !func.kinds.iter().all(|s| matches!(s, ValueShape::U64 | ValueShape::I64 | ValueShape::Bool)) {
        return false;
    }
    let mut recursive = false;
    for op in func.blocks.iter().flat_map(|b| &b.operations) {
        match op {
            Op::Call { name, .. } | Op::CallUnit { name, .. } if name == &func.name => recursive = true,
            Op::Const { .. } | Op::Binary { .. } | Op::Equal { .. } | Op::Unary { .. } | Op::Phi { .. } => {}
            _ => return false,
        }
    }
    recursive
}

fn call_function(builder: &mut FunctionBuilder, fuel: Counter, ctx: ClifVal, depth: ClifVal, callee: FuncRef,
    args: &[Reg], regs: &[Vec<ClifVal>]) -> cranelift_codegen::ir::Inst {
    let values = args.iter().flat_map(|arg| regs[arg.0].iter().copied());
    if args.iter().map(|arg| regs[arg.0].len()).sum::<usize>() <= DIRECT_ARGUMENT_SLOTS {
        let mut direct = vec![ctx, depth];
        direct.extend(values);
        fuel.guest_call(builder, callee, &direct)
    } else {
        let base = slot_base(builder, ctx, OFF_ARG_SLOTS);
        for (i, value) in values.enumerate() {
            let ty = builder.func.dfg.value_type(value);
            let raw = pack_slot_to_i64(builder, value, ty);
            builder.ins().store(MemFlags::trusted(), raw, base, i as i32 * 8);
        }
        fuel.guest_call(builder, callee, &[ctx, depth])
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ReturnAbi {
    Scratch,
    Word,
    ByteAndWord,
}

impl ReturnAbi {
    fn of(func: &Function) -> Self {
        let Some(layout) = func.signature.result.as_ref().and_then(ShapeLayout::of) else {
            return Self::Scratch;
        };
        match layout.slots.as_slice() {
            [types::I64] => Self::Word,
            [types::I8, types::I64] => Self::ByteAndWord,
            _ => Self::Scratch,
        }
    }
}

// The internal two-register ABI shares the first register between the guest's
// byte (low bits) and the VM fault code (high bits). Host helpers retain their
// ordinary i8 status. A guest Err/Some/enum tag is a successful VM return.
fn call_fault(builder: &mut FunctionBuilder, control: ClifVal) -> ClifVal {
    if builder.func.dfg.value_type(control) == types::I16 {
        let status = builder.ins().ushr_imm(control, 8);
        builder.ins().ireduce(types::I8, status)
    } else {
        control
    }
}

pub(super) fn internal_signature(module: &JITModule, func: &Function) -> Result<Signature, String> {
    let mut sig = Signature::new(CallConv::Fast);
    // (ctx_ptr, remaining depth, arg_slots...)
    sig.params.push(AbiParam::new(module.target_config().pointer_type()));
    sig.params.push(AbiParam::new(types::I64));
    if direct_arguments(func)? {
        for p in &func.signature.parameters {
            let layout = ShapeLayout::of(p).ok_or("unsupported parameter shape")?;
            for ty in layout.slots {
                sig.params.push(AbiParam::new(ty));
            }
        }
    }
    let abi = ReturnAbi::of(func);
    sig.returns.push(AbiParam::new(if abi == ReturnAbi::ByteAndWord { types::I16 } else { types::I8 }));
    if abi != ReturnAbi::Scratch {
        sig.returns.push(AbiParam::new(types::I64));
    }
    Ok(sig)
}

pub(super) fn compile_trampoline(
    module: &mut JITModule,
    ctx: &mut Context,
    func: &Function,
    internal_id: FuncId,
) -> Result<FuncId, String> {
    let ptr_ty = module.target_config().pointer_type();
    let mut sig = module.make_signature();
    sig.params.push(AbiParam::new(ptr_ty));
    sig.params.push(AbiParam::new(types::I64));
    sig.returns.push(AbiParam::new(types::I32));
    let tramp_id = module
        .declare_function(&format!("__ucell_jit_tramp_{}", func.name), Linkage::Local, &sig)
        .map_err(|e| format!("declare trampoline {}: {e}", func.name))?;

    module.clear_context(ctx);
    ctx.func.signature = sig;
    let internal_ref = module.declare_func_in_func(internal_id, &mut ctx.func);

    let mut fn_ctx = FunctionBuilderContext::new();
    let mut builder = FunctionBuilder::new(&mut ctx.func, &mut fn_ctx);
    let entry = builder.create_block();
    builder.append_block_params_for_function_params(entry);
    builder.switch_to_block(entry);
    builder.seal_block(entry);

    let ctx_ptr = builder.block_params(entry)[0];
    let init_rem = builder.block_params(entry)[1];
    let mut call_args = vec![ctx_ptr, init_rem];
    let mut slot_idx = 0i32;
    if direct_arguments(func)? {
        for p in &func.signature.parameters {
            let layout = ShapeLayout::of(p).ok_or("unsupported parameter shape")?;
            for ty in layout.slots {
                let raw = load_slot(&mut builder, ctx_ptr, OFF_ARG_SLOTS, slot_idx * 8);
                call_args.push(unpack_slot_from_i64(&mut builder, raw, ty));
                slot_idx += 1;
            }
        }
    }

    let saved = fuel_register::enter(&mut builder, ctx_ptr);
    let call = builder.ins().call(internal_ref, &call_args);
    fuel_register::leave(&mut builder, ctx_ptr, saved);
    let results: Vec<ClifVal> = builder.inst_results(call).to_vec();
    let status = call_fault(&mut builder, results[0]);
    match ReturnAbi::of(func) {
        ReturnAbi::ByteAndWord => {
            let byte = builder.ins().ireduce(types::I8, results[0]);
            store_slots(&mut builder, ctx_ptr, OFF_RET_SLOTS, &[byte, results[1]], &[types::I8, types::I64]);
        }
        ReturnAbi::Word => store_slot(&mut builder, ctx_ptr, OFF_RET_SLOTS, 0, results[1]),
        ReturnAbi::Scratch => {}
    }
    let status_i32 = builder.ins().uextend(types::I32, status);
    builder.ins().return_(&[status_i32]);
    builder.finalize();

    module
        .define_function(tramp_id, ctx)
        .map_err(|e| format!("define trampoline {}: {e}", func.name))?;
    module.clear_context(ctx);
    Ok(tramp_id)
}

fn guard_stack(builder: &mut FunctionBuilder, params: &[ClifVal], trampoline: FuncRef,
    grow: MeteredImport, abi: ReturnAbi, fault: Block) {
    let (ctx, remaining) = (params[0], params[1]);
    let floor = builder.ins().load(types::I64, MemFlags::trusted(), ctx, OFF_STACK_FLOOR);
    // The cold path handles both physical growth and zero guest depth.
    let boundary = builder.ins().icmp(IntCC::UnsignedLessThanOrEqual, remaining, floor);
    let grow_block = builder.create_block();
    let ready = builder.create_block();
    builder.set_cold_block(grow_block);
    builder.ins().brif(boundary, grow_block, &[], ready, &[]);
    builder.switch_to_block(grow_block);
    // Wide signatures already use argument scratch. Spill direct arguments
    // only on the cold edge, before any guest prologue or effect.
    for (slot, &value) in params[2..].iter().enumerate() {
        let ty = builder.func.dfg.value_type(value);
        let raw = pack_slot_to_i64(builder, value, ty);
        store_slot(builder, ctx, OFF_ARG_SLOTS, (slot * 8) as i32, raw);
    }
    let ptr = builder.func.dfg.value_type(ctx);
    let target = builder.ins().func_addr(ptr, trampoline);
    let call = grow.call(builder, &[ctx, remaining, target]);
    let status = builder.inst_results(call)[0];
    let status = builder.ins().ireduce(types::I8, status);
    let success = builder.create_block();
    builder.ins().brif(status, fault, &[status], success, &[]);
    builder.switch_to_block(success);
    grow.counter.write_abi(builder, ctx);
    match abi {
        ReturnAbi::Scratch => { builder.ins().return_(&[status]); }
        ReturnAbi::Word => {
            let word = load_slot(builder, ctx, OFF_RET_SLOTS, 0);
            builder.ins().return_(&[status, word]);
        }
        ReturnAbi::ByteAndWord => {
            let byte = load_slot(builder, ctx, OFF_RET_SLOTS, 0);
            let tag = builder.ins().ireduce(types::I16, byte);
            let word = load_slot(builder, ctx, OFF_RET_SLOTS, 8);
            builder.ins().return_(&[tag, word]);
        }
    }
    builder.switch_to_block(ready);
}

fn charge_block(builder: &mut FunctionBuilder, ctx_ptr: ClifVal, block_cost: u64, safepoint: MeteredImport, fault_block: Block) {
    let new_slice = safepoint.counter.subtract(builder, block_cost);
    let need_sp = builder.ins().icmp_imm(IntCC::SignedLessThan, new_slice, 0);
    let sp_block = builder.create_block();
    builder.set_cold_block(sp_block);
    let body_block = builder.create_block();
    builder.ins().brif(need_sp, sp_block, &[], body_block, &[]);

    builder.switch_to_block(sp_block);
    let sp_call = safepoint.call(builder, &[ctx_ptr]);
    let sp_status = builder.inst_results(sp_call)[0];
    let sp_failed = builder.ins().icmp_imm(IntCC::NotEqual, sp_status, 0);
    builder.ins().brif(sp_failed, fault_block, &[sp_status], body_block, &[]);

    builder.switch_to_block(body_block);
}

// peak_depth stores the minimum remaining budget. Zero remaining must also
// take the slow branch, so ordinary calls need only one depth comparison.
fn enter_frame(builder: &mut FunctionBuilder, ctx_ptr: ClifVal, remaining: ClifVal, fault: Block, guarded: bool) -> ClifVal {
    let minimum = builder.ins().load(types::I64, MemFlags::trusted(), ctx_ptr, OFF_PEAK_DEPTH);
    let at_peak = builder.ins().icmp(IntCC::UnsignedLessThanOrEqual, remaining, minimum);
    let update = builder.create_block();
    let ready = builder.create_block();
    builder.set_cold_block(update);
    let next = builder.ins().iadd_imm(remaining, -1);
    builder.ins().brif(at_peak, update, &[], ready, &[]);
    builder.switch_to_block(update);
    if !guarded {
        let exhausted = builder.ins().icmp_imm(IntCC::Equal, remaining, 0);
        super::ops::trap_if(builder, exhausted, fault, FAULT_DEPTH);
    }
    builder.ins().store(MemFlags::trusted(), next, ctx_ptr, OFF_PEAK_DEPTH);
    builder.ins().jump(ready, &[]);
    builder.switch_to_block(ready);
    next
}

fn record_memory_peak(builder: &mut FunctionBuilder, ctx: ClifVal, live: ClifVal) {
    let ty = builder.func.dfg.value_type(ctx);
    let peak = builder.ins().load(ty, MemFlags::trusted(), ctx, super::OFF_MEMORY_PEAK);
    let peak = builder.ins().umax(peak, live);
    builder.ins().store(MemFlags::trusted(), peak, ctx, super::OFF_MEMORY_PEAK);
}

fn start_scalar_tree(builder: &mut FunctionBuilder, ctx: ClifVal, remaining: ClifVal) {
    let ty = builder.func.dfg.value_type(ctx);
    let live = builder.ins().load(ty, MemFlags::trusted(), ctx, super::OFF_LIVE_BYTES);
    builder.ins().store(MemFlags::trusted(), remaining, ctx, super::OFF_SCALAR_NEXT_DEPTH);
    builder.ins().store(MemFlags::trusted(), live, ctx, super::OFF_SCALAR_PEAK_BYTES);
}

fn enter_scalar_recursion(builder: &mut FunctionBuilder, ctx: ClifVal, remaining: ClifVal, function: &Function, fault: Block, guarded: bool) -> ClifVal {
    let ty = builder.func.dfg.value_type(ctx);
    let bytes = super::logical_frame_bytes(function) as i64;
    let threshold = builder.ins().load(types::I64, MemFlags::trusted(), ctx, super::OFF_SCALAR_NEXT_DEPTH);
    let new_depth = builder.ins().icmp(IntCC::Equal, remaining, threshold);
    let next = builder.ins().iadd_imm(remaining, -1);
    let update = builder.create_block();
    let ready = builder.create_block();
    builder.set_cold_block(update);
    builder.ins().brif(new_depth, update, &[], ready, &[]);
    builder.switch_to_block(update);
    if !guarded {
        let exhausted = builder.ins().icmp_imm(IntCC::Equal, remaining, 0);
        super::ops::trap_if(builder, exhausted, fault, FAULT_DEPTH);
    }
    let minimum = builder.ins().load(types::I64, MemFlags::trusted(), ctx, OFF_PEAK_DEPTH);
    let minimum = builder.ins().umin(minimum, next);
    builder.ins().store(MemFlags::trusted(), minimum, ctx, OFF_PEAK_DEPTH);
    let parent = builder.ins().load(ty, MemFlags::trusted(), ctx, super::OFF_SCALAR_PEAK_BYTES);
    let limit = builder.ins().load(ty, MemFlags::trusted(), ctx, super::OFF_MEMORY_LIMIT);
    let available = builder.ins().isub(limit, parent);
    let exceeded = builder.ins().icmp_imm(IntCC::UnsignedLessThan, available, bytes);
    super::ops::trap_if(builder, exceeded, fault, super::FAULT_MEMORY);
    let total = builder.ins().iadd_imm(parent, bytes);
    builder.ins().store(MemFlags::trusted(), total, ctx, super::OFF_SCALAR_PEAK_BYTES);
    builder.ins().store(MemFlags::trusted(), next, ctx, super::OFF_SCALAR_NEXT_DEPTH);
    record_memory_peak(builder, ctx, total);
    builder.ins().jump(ready, &[]);
    builder.switch_to_block(ready);
    next
}

// The callee must fit beside every still-active parent and all arena storage.
// A statically allocation-free leaf only needs a peak sample.
fn reserve_frame(builder: &mut FunctionBuilder, ctx: ClifVal, fault: Block, function: &Function, keep_live: bool) {
    let bytes = super::logical_frame_bytes(function) as i64;
    if bytes == 0 { return; }
    let ty = builder.func.dfg.value_type(ctx);
    let live = builder.ins().load(ty, MemFlags::trusted(), ctx, super::OFF_LIVE_BYTES);
    let limit = builder.ins().load(ty, MemFlags::trusted(), ctx, super::OFF_MEMORY_LIMIT);
    let available = builder.ins().isub(limit, live);
    let exceeded = builder.ins().icmp_imm(IntCC::UnsignedLessThan, available, bytes);
    super::ops::trap_if(builder, exceeded, fault, super::FAULT_MEMORY);
    let total = builder.ins().iadd_imm(live, bytes);
    if keep_live {
        builder.ins().store(MemFlags::trusted(), total, ctx, super::OFF_LIVE_BYTES);
    } else {
        record_memory_peak(builder, ctx, total);
    }
}

fn release_frame(builder: &mut FunctionBuilder, ctx: ClifVal, function: &Function) {
    let bytes = super::logical_frame_bytes(function) as i64;
    if bytes == 0 { return; }
    let ty = builder.func.dfg.value_type(ctx);
    let live = builder.ins().load(ty, MemFlags::trusted(), ctx, super::OFF_LIVE_BYTES);
    record_memory_peak(builder, ctx, live);
    let parent = builder.ins().iadd_imm(live, -bytes);
    builder.ins().store(MemFlags::trusted(), parent, ctx, super::OFF_LIVE_BYTES);
}

pub(crate) fn inline_scalar_leaf(func: &Function) -> bool {
    let [block] = func.blocks.as_slice() else { return false };
    !func.recoverable && func.captures.is_empty()
        && block.operations.len() <= 20 && matches!(block.exit, Some(Exit::Return(_)))
        && func.kinds.iter().all(|s| matches!(s, ValueShape::U64 | ValueShape::I64 | ValueShape::Bool))
        && block.operations.iter().all(|op| matches!(op, Op::Const{..} | Op::Binary{..} | Op::Unary{..} | Op::Equal{..}))
}

const INLINE_BUDGET: usize = 128;

fn inline_leaf_cost(leaf: &Function) -> Option<usize> {
    (inline_scalar_leaf(leaf) || ucellc_mir::nested::small_aggregate_leaf(leaf))
        .then(|| leaf.blocks.iter().map(|b| 1 + b.operations.len()).sum())
}

// A successful inline admission remains valid while the caller's live bytes
// and depth are fixed. Only carry that information around a loop when every
// call must inline and every other operation is allocation-free.
fn can_cache_inline_frames(
    func: &Function,
    schedule: &crate::jit_fuel::Schedule,
    functions: &HashMap<&str, &Function>,
    callees: &HashMap<String, FuncRef>,
) -> bool {
    if callees.is_empty()
        || !crate::jit_fuel::ordinary(func)
        || !schedule.headers.iter().skip(1).any(|&is_loop| is_loop)
        || !func.kinds.iter().all(ValueShape::is_copy_value)
    {
        return false;
    }
    let mut budget = INLINE_BUDGET;
    for op in func.blocks.iter().flat_map(|block| &block.operations) {
        match op {
            Op::Call { name, .. } if callees.contains_key(name) => {
                let Some(cost) = functions.get(name.as_str()).and_then(|leaf| inline_leaf_cost(leaf)) else {
                    return false;
                };
                let Some(left) = budget.checked_sub(cost) else { return false; };
                budget = left;
            }
            Op::Const { .. } | Op::Phi { .. } | Op::Binary { .. } | Op::Unary { .. }
            | Op::Equal { .. } | Op::Record { .. } | Op::Field { .. } | Op::Make { .. }
            | Op::Test { .. } | Op::Extract { .. } => {}
            _ => return false,
        }
    }
    budget < INLINE_BUDGET
}

fn admit_inline_frame(
    builder: &mut FunctionBuilder,
    ctx: ClifVal,
    depth: ClifVal,
    fault: Block,
    leaf: &Function,
    previous: Option<usize>,
    cached: Option<Variable>,
) {
    let bytes = super::logical_frame_bytes(leaf);
    if previous.is_some_and(|admitted| bytes <= admitted) {
        return;
    }
    let ready = cached.map(|cached| {
        // Zero means no call has yet reported its depth or memory peak.
        let credit = builder.use_var(cached);
        let enough = builder.ins().icmp_imm(IntCC::UnsignedGreaterThanOrEqual, credit, bytes.max(1) as i64);
        let check = builder.create_block();
        let ready = builder.create_block();
        builder.set_cold_block(check);
        builder.ins().brif(enough, ready, &[], check, &[]);
        builder.switch_to_block(check);
        (cached, ready)
    });
    if previous.is_none() {
        enter_frame(builder, ctx, depth, fault, false);
    }
    reserve_frame(builder, ctx, fault, leaf, false);
    if let Some((cached, ready)) = ready {
        let credit = builder.ins().iconst(types::I64, bytes.max(1) as i64);
        builder.def_var(cached, credit);
        builder.ins().jump(ready, &[]);
        builder.switch_to_block(ready);
    }
}

fn emit_inline_leaf(builder: &mut FunctionBuilder, leaf: &Function, args: &[Reg],
    caller_regs: &[Vec<ClifVal>], caller_constants: &[Option<u64>], ctx: ClifVal, fault: Block,
    helpers: &RuntimeHelperRefs, texts: &mut Vec<String>, shapes: &mut Vec<ValueShape>,
) -> Result<Vec<ClifVal>, String> {
    let mut values = vec![Vec::new(); leaf.kinds.len()];
    let mut constants = vec![None; leaf.kinds.len()];
    for (param, arg) in leaf.parameters.iter().zip(args) {
        values[param.0] = caller_regs[arg.0].clone();
        constants[param.0] = caller_constants[arg.0];
    }
    let done = builder.create_block();
    let result = ShapeLayout::of(leaf.signature.result.as_ref().unwrap()).ok_or("unsupported inline result")?;
    for ty in result.slots { builder.append_block_param(done, ty); }
    let blocks: Vec<_> = (0..leaf.blocks.len()).map(|_| builder.create_block()).collect();
    let single = blocks.len() == 1;
    if !single { builder.ins().jump(blocks[0], &[]); }
    let schedule = crate::jit_fuel::Schedule::new(leaf, crate::jit_fuel::ordinary(leaf));
    for i in schedule.order {
        if !single { builder.switch_to_block(blocks[i]); }
        let body = &leaf.blocks[i];
        // Forward-only leaves have exactly one charge, at entry, just as
        // when compiled as a separately callable function.
        if i == 0 { charge_block(builder, ctx, schedule.costs[0], helpers.safepoint, fault); }
        for op in &body.operations {
            if let Op::Const { dest, value } = op {
                constants[dest.0] = match value {
                    ucellc_mir::sum_layout::Value::U64(n) => Some(*n),
                    ucellc_mir::sum_layout::Value::I64(n) => Some(*n as u64),
                    _ => None,
                };
            }
            lower_op(builder, leaf, op, &mut values, &constants, ctx, fault, helpers, false, texts, shapes, Default::default())?;
        }
        match body.exit {
            Some(Exit::Return(r)) if single => return Ok(values[r.0].clone()),
            Some(Exit::Return(r)) => { builder.ins().jump(done, &values[r.0]); }
            Some(Exit::Jump(t)) => { builder.ins().jump(blocks[t.0], &[]); }
            Some(Exit::Branch { condition, yes, no }) => {
                builder.ins().brif(values[condition.0][0], blocks[yes.0], &[], blocks[no.0], &[]);
            }
            Some(Exit::Trap) => {
                let code = builder.ins().iconst(types::I8, i64::from(FAULT_TRAP));
                builder.ins().jump(fault, &[code]);
            }
            _ => return Err("invalid inline leaf exit".into()),
        }
    }
    builder.switch_to_block(done);
    Ok(builder.block_params(done).to_vec())
}

pub(super) fn compile_function(
    module: &mut JITModule,
    ctx: &mut Context,
    func: &Function,
    func_id: FuncId,
    trampoline_id: FuncId,
    internal_ids: &HashMap<String, FuncId>,
    functions: &HashMap<&str, &Function>,
    helper_ids: &RuntimeHelperIds,
    const_texts: &mut Vec<String>,
    clone_shapes: &mut Vec<ValueShape>,
    mut host_heap_ops: Option<&mut super::host_heap::Operations>,
    host_calls: &mut super::host_call::Calls,
) -> Result<usize, String> {
    module.clear_context(ctx);
    ctx.func.signature = internal_signature(module, func)?;

    let recursive_frames = scalar_self_recursion(func);
    let schedule = crate::jit_fuel::Schedule::new(func, crate::jit_fuel::ordinary(func));
    let subtrees = if recursive_frames && module.target_config().pointer_type() == types::I64 {
        super::scalar_subtrees::Table::compile(module, &mut ctx.func, func, &schedule.costs)?
    } else { None };
    // Scalar recursion spends most of its time crossing guest call boundaries.
    // Keep ownership of the ABI register throughout this tree.
    let fuel = if recursive_frames && fuel_register::ENABLED { Counter::Pinned } else { Counter::Local };
    let helpers = helper_ids.declare_in_func(module, &mut ctx.func, fuel);
    let trampoline = module.declare_func_in_func(trampoline_id, &mut ctx.func);
    let grow = MeteredImport::new(module.declare_func_in_func(helper_ids.grow_stack, &mut ctx.func), fuel);
    let vector_plan = VectorPlan::build(func, None);
    let views = super::sequence_views::index_views(func, functions);
    let guarded_indices = ucellc_mir::vector_liveness::guarded_indices(func);
    let view_lengths: std::collections::HashSet<_> = views.values().copied().collect();
    let mut view_data = HashMap::new();
    let resets = ucellc_mir::vector_liveness::private_vec_resets(func).unwrap_or_default();
    let mut callee_refs: HashMap<String, FuncRef> = HashMap::new();
    let mut scalar_trees = std::collections::HashSet::new();
    for block in &func.blocks {
        for op in &block.operations {
            if let Op::Call { name, .. } | Op::CallUnit { name, .. } = op {
                if print_builtin_kind(name).is_some() || classify_heap_intrinsic(name).is_some()
                    || super::codecs::operation(name).is_some() || super::host_call::recognizes(name) {
                    continue;
                }
                if !callee_refs.contains_key(name) {
                    let cid = *internal_ids.get(name).ok_or_else(|| format!("missing callee {name}"))?;
                    callee_refs.insert(name.clone(), module.declare_func_in_func(cid, &mut ctx.func));
                    if name != &func.name && functions.get(name.as_str()).is_some_and(|f| scalar_self_recursion(f)) {
                        scalar_trees.insert(name.as_str());
                    }
                }
            }
        }
    }

    let result_slots: Vec<types::Type> = match &func.signature.result {
        Some(res) => ShapeLayout::of(res).ok_or("unsupported result shape")?.slots,
        None => Vec::new(),
    };

    let mut fn_ctx = FunctionBuilderContext::new();
    let mut builder = FunctionBuilder::new(&mut ctx.func, &mut fn_ctx);

    // 1. Entry prologue: check and update call depth.
    let prologue = builder.create_block();
    builder.append_block_params_for_function_params(prologue);
    let fault_block = builder.create_block();
    builder.set_cold_block(fault_block);
    builder.append_block_param(fault_block, types::I8);

    // Create Cranelift blocks for each MIR block and attach Phi block parameters.
    let mut mir_blocks: Vec<Block> = Vec::with_capacity(func.blocks.len());
    type BlockPhis = Vec<(Reg, Vec<(MirBlock, Reg)>)>;
    let mut block_phis: Vec<BlockPhis> = Vec::with_capacity(func.blocks.len());
    for block in &func.blocks {
        let cb = builder.create_block();
        let mut phis = Vec::new();
        for op in &block.operations {
            if let Op::Phi { dest, sources } = op {
                let layout = ShapeLayout::of(&func.kinds[dest.0]).ok_or("unsupported phi shape")?;
                for ty in layout.slots {
                    builder.append_block_param(cb, ty);
                }
                phis.push((*dest, sources.clone()));
            }
        }
        mir_blocks.push(cb);
        block_phis.push(phis);
    }

    // Bind function parameters into `regs`.
    let mut regs: Vec<Vec<ClifVal>> = vec![Vec::new(); func.kinds.len()];
    builder.switch_to_block(prologue);
    let params: Vec<ClifVal> = builder.block_params(prologue).to_vec();
    let ctx_ptr = params[0];
    fuel.begin_frame(&mut builder, ctx_ptr);
    let depth_rem = params[1];
    let return_abi = ReturnAbi::of(func);
    let guards_depth = !callee_refs.is_empty();
    if guards_depth {
        guard_stack(&mut builder, &params, trampoline, grow, return_abi, fault_block);
    }
    let direct = direct_arguments(func)?;
    let mut cursor = 0;
    for (&reg, shape) in func.parameters.iter().zip(&func.signature.parameters) {
        let layout = ShapeLayout::of(shape).ok_or("unsupported param shape")?;
        let width = layout.slots.len();
        regs[reg.0] = if direct {
            params[2 + cursor..2 + cursor + width].to_vec()
        } else {
            layout.slots.into_iter().enumerate().map(|(i, ty)| {
                let raw = load_slot(&mut builder, ctx_ptr, OFF_ARG_SLOTS, (cursor + i) as i32 * 8);
                unpack_slot_from_i64(&mut builder, raw, ty)
            }).collect()
        };
        cursor += width;
    }

    let keep_frame_live = !recursive_frames && !inline_scalar_leaf(func)
        && !ucellc_mir::nested::small_aggregate_leaf(func);
    let next_rem = if recursive_frames {
        enter_scalar_recursion(&mut builder, ctx_ptr, depth_rem, func, fault_block, guards_depth)
    } else {
        let next = enter_frame(&mut builder, ctx_ptr, depth_rem, fault_block, guards_depth);
        reserve_frame(&mut builder, ctx_ptr, fault_block, func, keep_frame_live);
        next
    };
    let cached_inline_frame = can_cache_inline_frames(func, &schedule, functions, &callee_refs).then(|| {
        let frame = Variable::from_u32(1);
        builder.declare_var(frame, types::I64);
        let empty = builder.ins().iconst(types::I64, 0);
        builder.def_var(frame, empty);
        frame
    });
    builder.ins().jump(mir_blocks[0], &[]);

    // Shared fault epilogue (depth is passed by register, so no restore store needed).
    builder.switch_to_block(fault_block);
    let fault_code = builder.block_params(fault_block)[0];
    fuel.write_abi(&mut builder, ctx_ptr);
    let fault_u32 = builder.ins().uextend(types::I32, fault_code);
    builder.ins().store(MemFlags::trusted(), fault_u32, ctx_ptr, OFF_FAULT);
    if return_abi != ReturnAbi::Scratch {
        let control = if return_abi == ReturnAbi::ByteAndWord {
            let status = builder.ins().uextend(types::I16, fault_code);
            builder.ins().ishl_imm(status, 8)
        } else { fault_code };
        let z = builder.ins().iconst(types::I64, 0);
        builder.ins().return_(&[control, z]);
    } else {
        builder.ins().return_(&[fault_code]);
    }

    // 2. Compute RPO and identify loop headers (targets of back-edges).
    let crate::jit_fuel::Schedule { order: rpo, headers: needs_safepoint, costs } = schedule;

    // Track known 64-bit integer constants for fast division/remainder/shift lowering.
    let mut const_ints: Vec<Option<u64>> = vec![None; func.kinds.len()];

    let mut inline_budget = INLINE_BUDGET;
    let recursive_base = ucellc_mir::nested::unsigned_identity_base(func)
        .and_then(|(arm, limit)| (!needs_safepoint[arm.0]).then_some(limit));
    let mut predecessors = vec![0; func.blocks.len()];
    for body in &func.blocks {
        match body.exit {
            Some(Exit::Jump(b)) => predecessors[b.0] += 1,
            Some(Exit::Branch { yes, no, .. }) => { predecessors[yes.0] += 1; predecessors[no.0] += 1; }
            _ => {}
        }
    }
    let safe_midpoint_ops = super::branches::checked_midpoint_ops(func, &predecessors);
    let copies = vector_plan.as_ref().map(|plan| super::phi::copy_edges(func, plan, &resets)).unwrap_or_default();

    let mut selected = vec![false; func.blocks.len()];
    for b_idx in rpo {
        if selected[b_idx] { continue; }
        let mir_block = &func.blocks[b_idx];
        let cb = mir_blocks[b_idx];
        builder.switch_to_block(cb);

        // Bind Phi results from this block's parameters.
        let cb_params: Vec<ClifVal> = builder.block_params(cb).to_vec();
        let mut phi_cursor = 0usize;
        for (dest, _) in &block_phis[b_idx] {
            let n = ShapeLayout::of(&func.kinds[dest.0]).ok_or("unsupported phi shape")?.slots.len();
            regs[dest.0] = cb_params[phi_cursor..phi_cursor + n].to_vec();
            phi_cursor += n;
        }

        // Inlined BEAM-style reduction counter check at function entry and loop headers.
        if b_idx == 0 && predecessors[0] == 0 {
            if let Some(table) = &subtrees {
                table.emit(&mut builder, ctx_ptr, regs[func.parameters[0].0][0], depth_rem, fuel);
            }
        }
        if module.target_config().pointer_type() == types::I64 {
            if let Some(scan) = super::reverse_scan::Scan::recognize(func, b_idx, &costs, &predecessors) {
                scan.emit(&mut builder, ctx_ptr, &mut regs, fuel);
            }
        }
        if costs[b_idx] != 0 {
            charge_block(&mut builder, ctx_ptr, costs[b_idx], helpers.safepoint, fault_block);
        }
        let mut pending_byte = None;
        let mut appended_len = None;
        let mut admitted_leaf_bytes = None;
        for (op_idx, op) in mir_block.operations.iter().enumerate() {
            // Only consecutive inlined allocation-free calls share admission.
            // Any other instruction or block boundary forgets the credit.
            let previous_leaf = admitted_leaf_bytes.take();
            if let (Some((vector, length)), Op::Len { dest, source }) = (appended_len.take(), op) {
                if *source == vector {
                    regs[dest.0] = vec![length];
                    continue;
                }
            }
            match op {
                Op::Phi { .. } => {}
                Op::Binary { dest, op, left, right } if safe_midpoint_ops.contains(dest) => {
                    let a = regs[left.0][0];
                    let b = regs[right.0][0];
                    let value = match op {
                        ucellc_mir::nested::Binary::Add => builder.ins().iadd(a, b),
                        ucellc_mir::nested::Binary::Subtract => builder.ins().isub(a, b),
                        _ => unreachable!("midpoint proof only admits addition and subtraction"),
                    };
                    regs[dest.0] = vec![value];
                }
                Op::VecPush { dest, source, value } if regs[value.0].len() > 1 &&
                    vector_plan.as_ref().is_some_and(|plan| plan.moves_update_source(b_idx, op_idx)) => {
                    let layout = ShapeLayout::of(&func.kinds[value.0]).ok_or("unsupported vec element")?;
                    let handle = regs[source.0][0];
                    store_slots(&mut builder, ctx_ptr, OFF_VEC_TMP, &regs[value.0], &layout.slots);
                    let call = builder.ins().call(helpers.vec_push_tmp_len, &[ctx_ptr, handle]);
                    appended_len = Some((*dest, builder.inst_results(call)[0]));
                    super::ops::check_ctx_fault(&mut builder, ctx_ptr, fault_block);
                    regs[dest.0] = vec![handle];
                }
                Op::BinaryPush { dest, source, value } if pending_byte.is_some() => {
                    let first = pending_byte.take().unwrap();
                    let handle = regs[source.0][0];
                    builder.ins().call(helpers.binary_push_pair, &[ctx_ptr, handle, first, regs[value.0][0]]);
                    super::ops::check_ctx_fault(&mut builder, ctx_ptr, fault_block);
                    regs[dest.0] = vec![handle];
                }
                Op::BinaryPush { dest, source, value } if vector_plan.as_ref().is_some_and(|plan|
                    plan.moves_update_source(b_idx, op_idx) &&
                    super::binary::pair_follows(func, &mir_block.operations, b_idx, op_idx, *dest, plan)) => {
                    pending_byte = Some(regs[value.0][0]);
                    regs[dest.0] = regs[source.0].clone();
                }
                Op::VecNew { dest, .. } if resets.contains_key(dest) => {
                    let old = regs[resets[dest].0][0];
                    let yes = builder.ins().iconst(types::I8, 1);
                    builder.ins().call(helpers.vec_clear, &[ctx_ptr, old, yes, yes]);
                    super::ops::check_ctx_fault(&mut builder, ctx_ptr, fault_block);
                    regs[dest.0] = vec![old];
                }
                Op::Call { name, args, .. } | Op::CallUnit { name, args } if super::host_call::recognizes(name) => {
                    let dest = match op { Op::Call { dest, .. } => Some(*dest), _ => None };
                    let id = super::host_call::intern(host_calls, name, func, args, dest)?;
                    let mut offset = 0;
                    for arg in args {
                        for &value in &regs[arg.0] {
                            let ty = builder.func.dfg.value_type(value);
                            let raw = pack_slot_to_i64(&mut builder, value, ty);
                            store_slot(&mut builder, ctx_ptr, OFF_ARG_SLOTS, offset, raw);
                            offset += 8;
                        }
                    }
                    let id = builder.ins().iconst(types::I32, i64::from(id));
                    let call = helpers.host_call.call(&mut builder, &[ctx_ptr, id]);
                    let status = builder.inst_results(call)[0];
                    let next = builder.create_block();
                    builder.ins().brif(status, fault_block, &[status], next, &[]);
                    builder.switch_to_block(next);
                    if let Some(dest) = dest {
                        let layout = ShapeLayout::of(&func.kinds[dest.0]).ok_or("unsupported host result")?;
                        regs[dest.0] = layout.slots.into_iter().enumerate().map(|(i, ty)| {
                            let raw = load_slot(&mut builder, ctx_ptr, OFF_RET_SLOTS, 8*i as i32);
                            unpack_slot_from_i64(&mut builder, raw, ty)
                        }).collect();
                    }
                }
                Op::Call { dest, name, args } => {
                    if let Some(limit) = recursive_base.filter(|_| name == &func.name) {
                        let arg = regs[args[0].0][0];
                        let stop = builder.ins().icmp_imm(IntCC::UnsignedLessThan, arg, limit as i64);
                        let base = builder.create_block();
                        let recurse = builder.create_block();
                        let done = builder.create_block();
                        builder.append_block_param(done, types::I64);
                        builder.ins().brif(stop, base, &[], recurse, &[]);
                        builder.switch_to_block(base);
                        if recursive_frames {
                            enter_scalar_recursion(&mut builder, ctx_ptr, next_rem, func, fault_block, false);
                        } else {
                            enter_frame(&mut builder, ctx_ptr, next_rem, fault_block, false);
                            reserve_frame(&mut builder, ctx_ptr, fault_block, func, false);
                        }
                        charge_block(&mut builder, ctx_ptr, costs[0], helpers.safepoint, fault_block);
                        builder.ins().jump(done, &[arg]);
                        builder.switch_to_block(recurse);
                        let call = fuel.guest_call(&mut builder, callee_refs[name], &[ctx_ptr, next_rem, arg]);
                        let status = builder.inst_results(call)[0];
                        let value = builder.inst_results(call)[1];
                        builder.ins().brif(status, fault_block, &[status], done, &[value]);
                        builder.switch_to_block(done);
                        regs[dest.0] = vec![builder.block_params(done)[0]];
                        continue;
                    }
                    if let Some(leaf) = functions.get(name.as_str()) {
                        if let Some(cost) = inline_leaf_cost(leaf).filter(|&cost| cost <= inline_budget) {
                            inline_budget -= cost;
                            admit_inline_frame(&mut builder, ctx_ptr, next_rem, fault_block, leaf,
                                previous_leaf, cached_inline_frame);
                            let bytes = super::logical_frame_bytes(leaf);
                            admitted_leaf_bytes = Some(bytes.max(previous_leaf.unwrap_or(0)));
                            regs[dest.0] = emit_inline_leaf(&mut builder, leaf, args, &regs, &const_ints,
                                ctx_ptr, fault_block, &helpers, const_texts, clone_shapes)?;
                            continue;
                        }
                    }
                    let heap_kind = classify_heap_intrinsic(name);
                    if let Some(kind) = heap_kind.filter(|_| host_heap_ops.is_none()) {
                        let dest_layout = ShapeLayout::of(&func.kinds[dest.0])
                            .ok_or("unsupported heap intrinsic dest shape")?;
                        match kind {
                            HeapIntrinsic::HeapPack | HeapIntrinsic::OwnedPack => {
                                let arg_reg = args[0];
                                let arg_layout = ShapeLayout::of(&func.kinds[arg_reg.0])
                                    .ok_or("unsupported heap pack arg shape")?;
                                store_slots(&mut builder, ctx_ptr, OFF_VEC_TMP, &regs[arg_reg.0], &arg_layout.slots);
                                let n_slots = builder
                                    .ins()
                                    .iconst(types::I32, arg_layout.slots.len() as i64);
                                let owned_flag = builder.ins().iconst(
                                    types::I8,
                                    i64::from(kind == HeapIntrinsic::OwnedPack),
                                );
                                let call = builder
                                    .ins()
                                    .call(helpers.heap_pack, &[ctx_ptr, n_slots, owned_flag]);
                                let handle = builder.inst_results(call)[0];
                                let fault = builder
                                    .ins()
                                    .load(types::I32, MemFlags::trusted(), ctx_ptr, OFF_FAULT);
                                let has_fault = builder.ins().icmp_imm(IntCC::NotEqual, fault, 0);
                                let cont = builder.create_block();
                                let fcode = builder.ins().ireduce(types::I8, fault);
                                builder.ins().brif(has_fault, fault_block, &[fcode], cont, &[]);
                                builder.switch_to_block(cont);
                                let mut res_vals = Vec::with_capacity(dest_layout.slots.len());
                                res_vals.push(builder.ins().iconst(types::I8, 0));
                                res_vals.push(handle);
                                while res_vals.len() < dest_layout.slots.len() {
                                    res_vals.push(builder.ins().iconst(types::I64, 0));
                                }
                                regs[dest.0] = res_vals;
                            }
                            HeapIntrinsic::HeapUnpack | HeapIntrinsic::OwnedUnpack => {
                                let handle = regs[args[0].0][0];
                                let owned_flag = builder.ins().iconst(
                                    types::I8,
                                    i64::from(kind == HeapIntrinsic::OwnedUnpack),
                                );
                                let clone_id = match &func.kinds[dest.0] {
                                    ValueShape::Result(ok, _) if needs_deep_clone(ok) => {
                                        intern_clone_shape(clone_shapes, ok)
                                    }
                                    _ => u32::MAX,
                                };
                                let clone_id_val =
                                    builder.ins().iconst(types::I32, i64::from(clone_id));
                                let call = builder.ins().call(
                                    helpers.heap_unpack,
                                    &[ctx_ptr, handle, owned_flag, clone_id_val],
                                );
                                let tag = builder.inst_results(call)[0];
                                // Invalid local handles are guest Err values. Only cloning a
                                // managed payload can additionally raise a VM fault here.
                                if clone_id != u32::MAX {
                                    super::ops::check_ctx_fault(&mut builder, ctx_ptr, fault_block);
                                }
                                let payload_slots = dest_layout.slots.len().saturating_sub(1);
                                let mut res_vals = Vec::with_capacity(dest_layout.slots.len());
                                res_vals.push(tag);
                                for i in 0..payload_slots {
                                    let raw = load_slot(&mut builder, ctx_ptr, OFF_VEC_TMP, (i as i32) * 8);
                                    res_vals.push(raw);
                                }
                                regs[dest.0] = res_vals;
                            }
                        }
                        continue;
                    }
                    let host_op = if let (Some(_), Some(ops)) = (heap_kind, host_heap_ops.as_deref_mut()) {
                        let id = super::host_heap::intern(ops, name)?;
                        Some(super::codecs::Codec::HostHeap(id))
                    } else {
                        super::codecs::operation(name)
                    };
                    let call = match host_op {
                        Some(super::codecs::Codec::HostHeap(id)) => {
                            let [arg] = args.as_slice() else { return Err("invalid heap intrinsic arity".into()) };
                            for (index, &value) in regs[arg.0].iter().enumerate() {
                                let ty = builder.func.dfg.value_type(value);
                                let raw = pack_slot_to_i64(&mut builder, value, ty);
                                store_slot(&mut builder, ctx_ptr, OFF_ARG_SLOTS, index as i32 * 8, raw);
                            }
                            let op = builder.ins().iconst(types::I32, i64::from(id));
                            helpers.host_heap.call(&mut builder, &[ctx_ptr, op])
                        }
                        Some(super::codecs::Codec::Unary(id)) => {
                            let [arg] = args.as_slice() else { return Err("invalid codec arity".into()) };
                            let op = builder.ins().iconst(types::I32, i64::from(id));
                            helpers.codec.call(&mut builder, &[ctx_ptr, op, regs[arg.0][0]])
                        }
                        Some(super::codecs::Codec::Value(op)) => {
                            for (index, arg) in args.iter().enumerate() {
                                let [value] = regs[arg.0].as_slice() else {
                                    return Err("unsupported value codec operand layout".into());
                                };
                                let ty = builder.func.dfg.value_type(*value);
                                let raw = pack_slot_to_i64(&mut builder, *value, ty);
                                store_slot(&mut builder, ctx_ptr, OFF_ARG_SLOTS, index as i32 * 8, raw);
                            }
                            let op = builder.ins().iconst(types::I32, i64::from(op as u32));
                            helpers.value_codec.call(&mut builder, &[ctx_ptr, op])
                        }
                        None => {
                            if scalar_trees.contains(name.as_str()) {
                                start_scalar_tree(&mut builder, ctx_ptr, next_rem);
                            }
                            call_function(&mut builder, fuel, ctx_ptr, next_rem, callee_refs[name], args, &regs)
                        }
                    };
                    let res: Vec<ClifVal> = builder.inst_results(call).to_vec();
                    let st = call_fault(&mut builder, res[0]);
                    let failed = builder.ins().icmp_imm(IntCC::NotEqual, st, 0);
                    let cont = builder.create_block();
                    builder.ins().brif(failed, fault_block, &[st], cont, &[]);
                    builder.switch_to_block(cont);
                    let dest_layout = ShapeLayout::of(&func.kinds[dest.0])
                        .ok_or("unsupported call dest shape")?;
                    if builder.func.dfg.value_type(res[0]) == types::I16 {
                        let byte = builder.ins().ireduce(types::I8, res[0]);
                        regs[dest.0] = vec![byte, res[1]];
                    } else if res.len() == 2 && dest_layout.slots.len() == 1 && dest_layout.slots[0] == types::I64 {
                        regs[dest.0] = vec![res[1]];
                    } else {
                        let mut out_vals = Vec::with_capacity(dest_layout.slots.len());
                        for (i, ty) in dest_layout.slots.into_iter().enumerate() {
                            let raw = load_slot(&mut builder, ctx_ptr, OFF_RET_SLOTS, (i as i32) * 8);
                            out_vals.push(unpack_slot_from_i64(&mut builder, raw, ty));
                        }
                        regs[dest.0] = out_vals;
                    }
                }
                Op::CallUnit { name, args } => {
                    if let Some(pkind) = print_builtin_kind(name) {
                        let arg_reg = args[0];
                        let arg_layout = ShapeLayout::of(&func.kinds[arg_reg.0])
                            .ok_or("unsupported print arg shape")?;
                        let packed = pack_slot_to_i64(&mut builder, regs[arg_reg.0][0], arg_layout.slots[0]);
                        let kv = builder.ins().iconst(types::I8, i64::from(pkind));
                        builder.ins().call(helpers.print, &[ctx_ptr, kv, packed]);
                        let fault = builder.ins().load(types::I32, MemFlags::trusted(), ctx_ptr, OFF_FAULT);
                        let has_fault = builder.ins().icmp_imm(IntCC::NotEqual, fault, 0);
                        let cont = builder.create_block();
                        let fcode = builder.ins().ireduce(types::I8, fault);
                        builder.ins().brif(has_fault, fault_block, &[fcode], cont, &[]);
                        builder.switch_to_block(cont);
                        continue;
                    }
                    let callee = callee_refs[name];
                    if scalar_trees.contains(name.as_str()) {
                        start_scalar_tree(&mut builder, ctx_ptr, next_rem);
                    }
                    let call = call_function(&mut builder, fuel, ctx_ptr, next_rem, callee, args, &regs);
                    let control = builder.inst_results(call)[0];
                    let st = call_fault(&mut builder, control);
                    let failed = builder.ins().icmp_imm(IntCC::NotEqual, st, 0);
                    let cont = builder.create_block();
                    builder.ins().brif(failed, fault_block, &[st], cont, &[]);
                    builder.switch_to_block(cont);
                }
                other => {
                    if let Op::Const { dest, value } = other {
                        match value {
                            ucellc_mir::sum_layout::Value::U64(v) => const_ints[dest.0] = Some(*v),
                            ucellc_mir::sum_layout::Value::I64(v) => const_ints[dest.0] = Some(*v as u64),
                            _ => {}
                        }
                    } else if let Op::Clone { dest, source } = other {
                        const_ints[dest.0] = const_ints[source.0];
                    }
                    let moved = vector_plan
                        .as_ref()
                        .is_some_and(|p| p.moves_update_source(b_idx, op_idx));
                    if let Op::TextConcat { dest, left, right } = other {
                        if let Some(Op::Const { dest: literal, value: ucellc_mir::sum_layout::Value::Text(s) }) =
                            op_idx.checked_sub(1).map(|i| &mir_block.operations[i]) {
                            if moved && right == literal && func.kinds[dest.0] == ValueShape::HeapText && s.len() <= 8 {
                                let mut bytes = [0; 8];
                                bytes[..s.len()].copy_from_slice(s.as_bytes());
                                let word = builder.ins().iconst(types::I64, i64::from_le_bytes(bytes));
                                let len = builder.ins().iconst(types::I8, s.len() as i64);
                                let call = builder.ins().call(helpers.text_append_word, &[ctx_ptr, regs[left.0][0], word, len]);
                                regs[dest.0] = vec![builder.inst_results(call)[0]];
                                super::ops::check_ctx_fault(&mut builder, ctx_ptr, fault_block);
                                continue;
                            }
                        }
                    }
                    let index_read = match other {
                        Op::Index { dest, .. } => super::ops::IndexRead {
                            view: views.get(dest).and_then(|len| view_data.get(len).map(|&data| (data, regs[len.0][0]))),
                            guarded: guarded_indices.contains_key(dest),
                        },
                        _ => Default::default(),
                    };
                    lower_op(
                        &mut builder,
                        func,
                        other,
                        &mut regs,
                        &const_ints,
                        ctx_ptr,
                        fault_block,
                        &helpers,
                        moved,
                        const_texts,
                        clone_shapes,
                        index_read,
                    )?;
                    if let Op::Len { dest, source } = other {
                        if view_lengths.contains(dest) {
                            let offset = if func.kinds[source.0] == ValueShape::Binary {
                                super::OFF_BINARY_HEADERS_PTR
                            } else { super::OFF_VEC_HEADERS_PTR };
                            let hdr = super::ops::sequence_header(&mut builder, ctx_ptr, regs[source.0][0], offset);
                            let pointer_type = builder.func.dfg.value_type(ctx_ptr);
                            let data = builder.ins().load(pointer_type, MemFlags::trusted(), hdr, 0);
                            view_data.insert(*dest, data);
                        }
                    }
                }
            }
        }

        let emit_phi_args = |builder: &mut FunctionBuilder,
                             target: usize,
                             regs: &[Vec<ClifVal>],
                             clone_shapes: &mut Vec<ValueShape>|
         -> Result<Vec<ClifVal>, String> {
            let mut out = Vec::new();
            let copy_dests = copies.get(&(b_idx, target));
            for (dest, sources) in &block_phis[target] {
                let src = sources
                    .iter()
                    .find(|(pred, _)| pred.0 == b_idx)
                    .map(|(_, r)| *r)
                    .ok_or_else(|| format!("missing phi source for pred {b_idx} -> {target}"))?;
                if copy_dests.is_some_and(|dests| dests.contains(dest)) {
                    let cloned = lower_clone_value(
                        builder,
                        &func.kinds[dest.0],
                        &regs[src.0],
                        ctx_ptr,
                        fault_block,
                        &helpers,
                        clone_shapes,
                    )?;
                    out.extend_from_slice(&cloned);
                } else {
                    out.extend_from_slice(&regs[src.0]);
                }
            }
            Ok(out)
        };

        match &mir_block.exit {
            Some(Exit::Jump(target)) => {
                let args = emit_phi_args(&mut builder, target.0, &regs, clone_shapes)?;
                builder.ins().jump(mir_blocks[target.0], &args);
            }
            Some(Exit::Branch { condition, yes, no }) => {
                let cond = regs[condition.0][0];
                let join_needs_copy = match (&func.blocks[yes.0].exit, &func.blocks[no.0].exit) {
                    (Some(Exit::Jump(j1)), Some(Exit::Jump(j2))) if j1 == j2 => {
                        copies.contains_key(&(yes.0, j1.0)) || copies.contains_key(&(no.0, j2.0))
                    }
                    _ => false,
                };
                if !join_needs_copy {
                    if let Some((join, args)) = super::branches::select_increment(func, *yes, *no, &predecessors,
                        &needs_safepoint, &safe_midpoint_ops, &mut builder, cond, &mut regs, fault_block) {
                        selected[yes.0] = true;
                        selected[no.0] = true;
                        builder.ins().jump(mir_blocks[join.0], &args);
                        continue;
                    }
                }
                let yes_copy = copies.contains_key(&(b_idx, yes.0));
                let no_copy = copies.contains_key(&(b_idx, no.0));
                let yes_edge = yes_copy.then(|| builder.create_block());
                let no_edge = no_copy.then(|| builder.create_block());
                let (yes_block, yes_args) = match yes_edge {
                    Some(edge) => (edge, Vec::new()),
                    None => (mir_blocks[yes.0], emit_phi_args(&mut builder, yes.0, &regs, clone_shapes)?),
                };
                let (no_block, no_args) = match no_edge {
                    Some(edge) => (edge, Vec::new()),
                    None => (mir_blocks[no.0], emit_phi_args(&mut builder, no.0, &regs, clone_shapes)?),
                };
                builder.ins().brif(cond, yes_block, &yes_args, no_block, &no_args);
                if let Some(edge) = yes_edge {
                    builder.switch_to_block(edge);
                    let args = emit_phi_args(&mut builder, yes.0, &regs, clone_shapes)?;
                    builder.ins().jump(mir_blocks[yes.0], &args);
                }
                if let Some(edge) = no_edge {
                    builder.switch_to_block(edge);
                    let args = emit_phi_args(&mut builder, no.0, &regs, clone_shapes)?;
                    builder.ins().jump(mir_blocks[no.0], &args);
                }
            }
            Some(Exit::Return(reg)) => {
                fuel.write_abi(&mut builder, ctx_ptr);
                if keep_frame_live { release_frame(&mut builder, ctx_ptr, func); }
                let ok = builder.ins().iconst(types::I8, 0);
                match return_abi {
                    ReturnAbi::Word => { builder.ins().return_(&[ok, regs[reg.0][0]]); }
                    ReturnAbi::ByteAndWord => {
                        let byte = builder.ins().uextend(types::I16, regs[reg.0][0]);
                        builder.ins().return_(&[byte, regs[reg.0][1]]);
                    }
                    ReturnAbi::Scratch => {
                        store_slots(&mut builder, ctx_ptr, OFF_RET_SLOTS, &regs[reg.0], &result_slots);
                        builder.ins().return_(&[ok]);
                    }
                }
            }
            Some(Exit::ReturnUnit) => {
                fuel.write_abi(&mut builder, ctx_ptr);
                if keep_frame_live { release_frame(&mut builder, ctx_ptr, func); }
                let ok = builder.ins().iconst(types::I8, 0);
                builder.ins().return_(&[ok]);
            }
            Some(Exit::Trap) => {
                let code = builder.ins().iconst(types::I8, i64::from(FAULT_TRAP));
                builder.ins().jump(fault_block, &[code]);
            }
            other => return Err(format!("unsupported exit in Cranelift JIT: {other:?}")),
        }
    }

    builder.seal_all_blocks();
    builder.finalize();

    // The JIT allocator normally uses the minimum function alignment (one
    // byte on x64). Respect the ISA's preferred alignment for hot callees
    // so compiling a smaller call graph doesn't arbitrarily shift them.
    ctx.compile(module.isa(), &mut Default::default())
        .map_err(|e| format!("compile {}: {e:?}", func.name))?;
    let code = ctx.compiled_code().expect("compiled function");
    // Cranelift reports spills and clobbered registers. Additional space can
    // be reserved for outgoing argument slots, the linkage area and alignment.
    let max_params = ctx.func.dfg.signatures.values().map(|sig| sig.params.len()).max().unwrap_or(0);
    let linkage = if cfg!(any(target_arch = "x86_64", target_arch = "aarch64")) { 64 } else { 256 };
    let frame_bytes = code.frame_size as usize + max_params * 8 + linkage;
    let alignment = code.buffer.alignment.max(module.isa().function_alignment().preferred);
    module.define_function_bytes(func_id, &ctx.func, alignment.into(), code.code_buffer(), code.buffer.relocs())
        .map_err(|e| format!("define {}: {e}", func.name))?;
    module.clear_context(ctx);
    Ok(frame_bytes)
}
