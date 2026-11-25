//! Function, CFG, safepoint, call, and C-ABI trampoline lowering for Cranelift JIT.

use std::collections::HashMap;

use cranelift_codegen::ir::condcodes::IntCC;
use cranelift_codegen::ir::{
    types, AbiParam, Block, FuncRef, InstBuilder, MemFlags, Signature, Value as ClifVal,
};
use cranelift_codegen::isa::CallConv;
use cranelift_codegen::Context;
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext};
use cranelift_jit::JITModule;
use cranelift_module::{FuncId, Linkage, Module};
use ucellc_mir::nested::{Block as MirBlock, Exit, Function, Op, Reg};
use ucellc_mir::sum_layout::ValueShape;
use ucellc_mir::vector_liveness::VectorPlan;

use super::heap_cells::{classify_heap_intrinsic, HeapIntrinsic};
use super::ops::{lower_op, pack_slot_to_i64, unpack_slot_from_i64};
use super::{
    intern_clone_shape, needs_deep_clone, print_builtin_kind, ShapeLayout, FAULT_DEPTH,
    FAULT_TRAP, OFF_ARG_SLOTS, OFF_FAULT, OFF_MAX_DEPTH, OFF_PEAK_DEPTH, OFF_RET_SLOTS,
    OFF_SLICE_FUEL, OFF_VEC_TMP,
};

pub(super) struct RuntimeHelperIds {
    pub safepoint: FuncId,
    pub codec: FuncId,
    pub frem_f32: FuncId,
    pub frem_f64: FuncId,
    pub print: FuncId,
    pub wide_op: FuncId,
    pub binary_new: FuncId,
    pub binary_clone: FuncId,
    pub binary_push: FuncId,
    pub binary_concat: FuncId,
    pub binary_len: FuncId,
    pub binary_index: FuncId,
    pub binary_eq: FuncId,
    pub binary_slice: FuncId,
    pub vec_new: FuncId,
    pub vec_clone: FuncId,
    pub vec_len: FuncId,
    pub vec_cap: FuncId,
    pub vec_push1: FuncId,
    pub vec_push_tmp: FuncId,
    pub vec_get1: FuncId,
    pub vec_get_tmp: FuncId,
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
    pub text_slice: FuncId,
    pub text_splice: FuncId,
    pub text_truncate: FuncId,
    pub text_query: FuncId,
    pub heap_pack: FuncId,
    pub heap_unpack: FuncId,
    pub deep_clone: FuncId,
}

#[allow(dead_code)]
pub(super) struct RuntimeHelperRefs {
    pub safepoint: FuncRef,
    pub codec: FuncRef,
    pub frem_f32: FuncRef,
    pub frem_f64: FuncRef,
    pub print: FuncRef,
    pub wide_op: FuncRef,
    pub binary_new: FuncRef,
    pub binary_clone: FuncRef,
    pub binary_push: FuncRef,
    pub binary_concat: FuncRef,
    pub binary_len: FuncRef,
    pub binary_index: FuncRef,
    pub binary_eq: FuncRef,
    pub binary_slice: FuncRef,
    pub vec_new: FuncRef,
    pub vec_clone: FuncRef,
    pub vec_len: FuncRef,
    pub vec_cap: FuncRef,
    pub vec_push1: FuncRef,
    pub vec_push_tmp: FuncRef,
    pub vec_get1: FuncRef,
    pub vec_get_tmp: FuncRef,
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
    pub text_slice: FuncRef,
    pub text_splice: FuncRef,
    pub text_truncate: FuncRef,
    pub text_query: FuncRef,
    pub heap_pack: FuncRef,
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
            binary_concat: decl(
                module,
                "ucell_jit_binary_concat",
                &[ptr_ty, types::I64, types::I64],
                &[types::I64],
            )?,
            binary_len: decl(module, "ucell_jit_binary_len", &[ptr_ty, types::I64], &[types::I64])?,
            binary_index: decl(
                module,
                "ucell_jit_binary_index",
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
            vec_get1: decl(
                module,
                "ucell_jit_vec_get1",
                &[ptr_ty, types::I64, types::I64, types::I8],
                &[types::I64],
            )?,
            vec_get_tmp: decl(
                module,
                "ucell_jit_vec_get_tmp",
                &[ptr_ty, types::I64, types::I64, types::I8],
                &[],
            )?,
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
                &[ptr_ty, types::I64, types::I8],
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
                &[ptr_ty, types::I8, types::I8],
                &[types::I64],
            )?,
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
        })
    }

    fn declare_in_func(&self, module: &mut JITModule, func: &mut cranelift_codegen::ir::Function) -> RuntimeHelperRefs {
        RuntimeHelperRefs {
            safepoint: module.declare_func_in_func(self.safepoint, func),
            frem_f32: module.declare_func_in_func(self.frem_f32, func),
            frem_f64: module.declare_func_in_func(self.frem_f64, func),
            print: module.declare_func_in_func(self.print, func),
            wide_op: module.declare_func_in_func(self.wide_op, func),
            binary_new: module.declare_func_in_func(self.binary_new, func),
            binary_clone: module.declare_func_in_func(self.binary_clone, func),
            binary_push: module.declare_func_in_func(self.binary_push, func),
            binary_concat: module.declare_func_in_func(self.binary_concat, func),
            binary_len: module.declare_func_in_func(self.binary_len, func),
            binary_index: module.declare_func_in_func(self.binary_index, func),
            binary_eq: module.declare_func_in_func(self.binary_eq, func),
            binary_slice: module.declare_func_in_func(self.binary_slice, func),
            vec_new: module.declare_func_in_func(self.vec_new, func),
            vec_clone: module.declare_func_in_func(self.vec_clone, func),
            vec_len: module.declare_func_in_func(self.vec_len, func),
            vec_cap: module.declare_func_in_func(self.vec_cap, func),
            vec_push1: module.declare_func_in_func(self.vec_push1, func),
            vec_push_tmp: module.declare_func_in_func(self.vec_push_tmp, func),
            vec_get1: module.declare_func_in_func(self.vec_get1, func),
            vec_get_tmp: module.declare_func_in_func(self.vec_get_tmp, func),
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
            text_slice: module.declare_func_in_func(self.text_slice, func),
            text_splice: module.declare_func_in_func(self.text_splice, func),
            text_truncate: module.declare_func_in_func(self.text_truncate, func),
            text_query: module.declare_func_in_func(self.text_query, func),
            heap_pack: module.declare_func_in_func(self.heap_pack, func),
            heap_unpack: module.declare_func_in_func(self.heap_unpack, func),
            deep_clone: module.declare_func_in_func(self.deep_clone, func),
            codec: module.declare_func_in_func(self.codec, func),
        }
    }
}

fn uses_fast_single_ret(func: &Function) -> bool {
    func.signature
        .result
        .as_ref()
        .and_then(ShapeLayout::of)
        .is_some_and(|l| l.slots.len() == 1 && l.slots[0] == types::I64)
}

pub(super) fn internal_signature(module: &JITModule, func: &Function) -> Result<Signature, String> {
    let mut sig = Signature::new(CallConv::Fast);
    // (ctx_ptr, current_depth, arg_slots...)
    sig.params.push(AbiParam::new(module.target_config().pointer_type()));
    sig.params.push(AbiParam::new(types::I64));
    for p in &func.signature.parameters {
        let layout = ShapeLayout::of(p).ok_or("unsupported parameter shape")?;
        for ty in layout.slots {
            sig.params.push(AbiParam::new(ty));
        }
    }
    // Single-slot I64 results return directly in registers (status: I8, val: I64)
    // via `CallConv::Fast`; multi-slot structs/sums write into `ctx.ret_slots`.
    sig.returns.push(AbiParam::new(types::I8));
    if uses_fast_single_ret(func) {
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
    let init_rem = builder.ins().load(types::I64, MemFlags::trusted(), ctx_ptr, OFF_MAX_DEPTH);
    let mut call_args = vec![ctx_ptr, init_rem];
    let mut slot_idx = 0i32;
    for p in &func.signature.parameters {
        let layout = ShapeLayout::of(p).ok_or("unsupported parameter shape")?;
        for ty in layout.slots {
            let raw = builder.ins().load(types::I64, MemFlags::trusted(), ctx_ptr, OFF_ARG_SLOTS + slot_idx * 8);
            call_args.push(unpack_slot_from_i64(&mut builder, raw, ty));
            slot_idx += 1;
        }
    }

    let call = builder.ins().call(internal_ref, &call_args);
    let results: Vec<ClifVal> = builder.inst_results(call).to_vec();
    let status = results[0];
    if uses_fast_single_ret(func) {
        builder.ins().store(MemFlags::trusted(), results[1], ctx_ptr, OFF_RET_SLOTS);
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

fn compute_rpo(func: &Function) -> Vec<usize> {
    let mut visited = vec![false; func.blocks.len()];
    let mut postorder = Vec::with_capacity(func.blocks.len());
    fn dfs(idx: usize, func: &Function, visited: &mut [bool], out: &mut Vec<usize>) {
        if idx >= func.blocks.len() || visited[idx] {
            return;
        }
        visited[idx] = true;
        match &func.blocks[idx].exit {
            Some(Exit::Jump(t)) => dfs(t.0, func, visited, out),
            Some(Exit::Branch { yes, no, .. }) => {
                dfs(yes.0, func, visited, out);
                dfs(no.0, func, visited, out);
            }
            _ => {}
        }
        out.push(idx);
    }
    dfs(0, func, &mut visited, &mut postorder);
    postorder.reverse();
    postorder
}

pub(super) fn compile_function(
    module: &mut JITModule,
    ctx: &mut Context,
    func: &Function,
    func_id: FuncId,
    internal_ids: &HashMap<String, FuncId>,
    helper_ids: &RuntimeHelperIds,
    const_texts: &mut Vec<String>,
    clone_shapes: &mut Vec<ValueShape>,
) -> Result<(), String> {
    module.clear_context(ctx);
    ctx.func.signature = internal_signature(module, func)?;

    let helpers = helper_ids.declare_in_func(module, &mut ctx.func);
    let vector_plan = VectorPlan::build(func, None);
    let mut callee_refs: HashMap<String, FuncRef> = HashMap::new();
    for block in &func.blocks {
        for op in &block.operations {
            if let Op::Call { name, .. } | Op::CallUnit { name, .. } = op {
                if print_builtin_kind(name).is_some() || classify_heap_intrinsic(name).is_some()
                    || super::codecs::id(name).is_some() {
                    continue;
                }
                if !callee_refs.contains_key(name) {
                    let cid = *internal_ids.get(name).ok_or_else(|| format!("missing callee {name}"))?;
                    callee_refs.insert(name.clone(), module.declare_func_in_func(cid, &mut ctx.func));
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
    let depth_fail = builder.create_block();
    let fault_block = builder.create_block();
    builder.set_cold_block(depth_fail);
    builder.set_cold_block(fault_block);
    builder.append_block_param(fault_block, types::I8);

    // Create Cranelift blocks for each MIR block and attach Phi block parameters.
    let mut mir_blocks: Vec<Block> = Vec::with_capacity(func.blocks.len());
    let mut block_phis: Vec<Vec<(Reg, Vec<(MirBlock, Reg)>)>> = Vec::with_capacity(func.blocks.len());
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
    let depth_rem = params[1];
    let mut p_cursor = 2usize;
    for (&p_reg, p_shape) in func.parameters.iter().zip(&func.signature.parameters) {
        let n = ShapeLayout::of(p_shape).ok_or("unsupported param shape")?.slots.len();
        regs[p_reg.0] = params[p_cursor..p_cursor + n].to_vec();
        p_cursor += n;
    }

    let fast_ret = uses_fast_single_ret(func);
    let depth_over = builder.ins().icmp_imm(IntCC::Equal, depth_rem, 0);
    let enter_ok = builder.create_block();
    builder.ins().brif(depth_over, depth_fail, &[], enter_ok, &[]);

    builder.switch_to_block(depth_fail);
    let f_depth = builder.ins().iconst(types::I32, i64::from(FAULT_DEPTH));
    builder.ins().store(MemFlags::trusted(), f_depth, ctx_ptr, OFF_FAULT);
    let depth_status = builder.ins().iconst(types::I8, i64::from(FAULT_DEPTH));
    if fast_ret {
        let z = builder.ins().iconst(types::I64, 0);
        builder.ins().return_(&[depth_status, z]);
    } else {
        builder.ins().return_(&[depth_status]);
    }

    builder.switch_to_block(enter_ok);
    let next_rem = builder.ins().iadd_imm(depth_rem, -1);
    let min_rem = builder.ins().load(types::I64, MemFlags::trusted(), ctx_ptr, OFF_PEAK_DEPTH);
    let is_new_min = builder.ins().icmp(IntCC::UnsignedLessThan, next_rem, min_rem);
    let update_peak = builder.create_block();
    builder.set_cold_block(update_peak);
    builder.ins().brif(is_new_min, update_peak, &[], mir_blocks[0], &[]);
    builder.switch_to_block(update_peak);
    builder.ins().store(MemFlags::trusted(), next_rem, ctx_ptr, OFF_PEAK_DEPTH);
    builder.ins().jump(mir_blocks[0], &[]);

    // Shared fault epilogue (depth is passed by register, so no restore store needed).
    builder.switch_to_block(fault_block);
    let fault_code = builder.block_params(fault_block)[0];
    let fault_u32 = builder.ins().uextend(types::I32, fault_code);
    builder.ins().store(MemFlags::trusted(), fault_u32, ctx_ptr, OFF_FAULT);
    if fast_ret {
        let z = builder.ins().iconst(types::I64, 0);
        builder.ins().return_(&[fault_code, z]);
    } else {
        builder.ins().return_(&[fault_code]);
    }

    // 2. Compute RPO and identify loop headers (targets of back-edges).
    let rpo = compute_rpo(func);
    let mut rpo_pos = vec![usize::MAX; func.blocks.len()];
    for (pos, &b_idx) in rpo.iter().enumerate() {
        rpo_pos[b_idx] = pos;
    }
    let mut needs_safepoint = vec![false; func.blocks.len()];
    needs_safepoint[0] = true;
    for &b_idx in &rpo {
        let from_pos = rpo_pos[b_idx];
        match &func.blocks[b_idx].exit {
            Some(Exit::Jump(t)) if rpo_pos[t.0] <= from_pos => needs_safepoint[t.0] = true,
            Some(Exit::Branch { yes, no, .. }) => {
                if rpo_pos[yes.0] <= from_pos {
                    needs_safepoint[yes.0] = true;
                }
                if rpo_pos[no.0] <= from_pos {
                    needs_safepoint[no.0] = true;
                }
            }
            _ => {}
        }
    }

    // Track known 64-bit integer constants for fast division/remainder/shift lowering.
    let mut const_ints: Vec<Option<u64>> = vec![None; func.kinds.len()];

    for b_idx in rpo {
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
        if needs_safepoint[b_idx] {
            let non_phi = mir_block.operations.iter().filter(|o| !matches!(o, Op::Phi { .. })).count();
            let block_cost = (1 + non_phi + 1) as i64;
            let slice = builder.ins().load(types::I64, MemFlags::trusted(), ctx_ptr, OFF_SLICE_FUEL);
            let new_slice = builder.ins().iadd_imm(slice, -block_cost);
            builder.ins().store(MemFlags::trusted(), new_slice, ctx_ptr, OFF_SLICE_FUEL);
            let need_sp = builder.ins().icmp_imm(IntCC::SignedLessThan, new_slice, 0);
            let sp_block = builder.create_block();
            builder.set_cold_block(sp_block);
            let body_block = builder.create_block();
            builder.ins().brif(need_sp, sp_block, &[], body_block, &[]);

            builder.switch_to_block(sp_block);
            let sp_call = builder.ins().call(helpers.safepoint, &[ctx_ptr]);
            let sp_status = builder.inst_results(sp_call)[0];
            let sp_failed = builder.ins().icmp_imm(IntCC::NotEqual, sp_status, 0);
            builder.ins().brif(sp_failed, fault_block, &[sp_status], body_block, &[]);

            builder.switch_to_block(body_block);
        }
        for (op_idx, op) in mir_block.operations.iter().enumerate() {
            match op {
                Op::Phi { .. } => {}
                Op::Call { dest, name, args } => {
                    if let Some(kind) = classify_heap_intrinsic(name) {
                        let dest_layout = ShapeLayout::of(&func.kinds[dest.0])
                            .ok_or("unsupported heap intrinsic dest shape")?;
                        match kind {
                            HeapIntrinsic::HeapPack | HeapIntrinsic::OwnedPack => {
                                let arg_reg = args[0];
                                let arg_layout = ShapeLayout::of(&func.kinds[arg_reg.0])
                                    .ok_or("unsupported heap pack arg shape")?;
                                for (i, (&v, &ty)) in
                                    regs[arg_reg.0].iter().zip(arg_layout.slots.iter()).enumerate()
                                {
                                    let packed = pack_slot_to_i64(&mut builder, v, ty);
                                    builder.ins().store(
                                        MemFlags::trusted(),
                                        packed,
                                        ctx_ptr,
                                        OFF_VEC_TMP + (i as i32) * 8,
                                    );
                                }
                                let n_slots = builder
                                    .ins()
                                    .iconst(types::I8, arg_layout.slots.len() as i64);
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
                                let clone_id = if kind == HeapIntrinsic::HeapUnpack {
                                    match &func.kinds[dest.0] {
                                        ValueShape::Result(ok, _) if needs_deep_clone(ok) => {
                                            intern_clone_shape(clone_shapes, ok)
                                        }
                                        _ => u32::MAX,
                                    }
                                } else {
                                    u32::MAX
                                };
                                let clone_id_val =
                                    builder.ins().iconst(types::I32, i64::from(clone_id));
                                let call = builder.ins().call(
                                    helpers.heap_unpack,
                                    &[ctx_ptr, handle, owned_flag, clone_id_val],
                                );
                                let tag = builder.inst_results(call)[0];
                                let fault = builder.ins().load(
                                    types::I32,
                                    MemFlags::trusted(),
                                    ctx_ptr,
                                    OFF_FAULT,
                                );
                                let has_fault =
                                    builder.ins().icmp_imm(IntCC::NotEqual, fault, 0);
                                let cont = builder.create_block();
                                let fcode = builder.ins().ireduce(types::I8, fault);
                                builder.ins().brif(
                                    has_fault,
                                    fault_block,
                                    &[fcode],
                                    cont,
                                    &[],
                                );
                                builder.switch_to_block(cont);
                                let payload_slots = dest_layout.slots.len().saturating_sub(1);
                                let mut res_vals = Vec::with_capacity(dest_layout.slots.len());
                                res_vals.push(tag);
                                for i in 0..payload_slots {
                                    let raw = builder.ins().load(
                                        types::I64,
                                        MemFlags::trusted(),
                                        ctx_ptr,
                                        OFF_VEC_TMP + (i as i32) * 8,
                                    );
                                    res_vals.push(raw);
                                }
                                regs[dest.0] = res_vals;
                            }
                        }
                        continue;
                    }
                    let call = if let Some(id) = super::codecs::id(name) {
                        let [arg] = args.as_slice() else { return Err("invalid codec arity".into()) };
                        let op = builder.ins().iconst(types::I32, i64::from(id));
                        builder.ins().call(helpers.codec, &[ctx_ptr, op, regs[arg.0][0]])
                    } else {
                        let mut cargs = vec![ctx_ptr, next_rem];
                        for a in args {
                            cargs.extend_from_slice(&regs[a.0]);
                        }
                        builder.ins().call(callee_refs[name], &cargs)
                    };
                    let res: Vec<ClifVal> = builder.inst_results(call).to_vec();
                    let st = res[0];
                    let failed = builder.ins().icmp_imm(IntCC::NotEqual, st, 0);
                    let cont = builder.create_block();
                    builder.ins().brif(failed, fault_block, &[st], cont, &[]);
                    builder.switch_to_block(cont);
                    let dest_layout = ShapeLayout::of(&func.kinds[dest.0])
                        .ok_or("unsupported call dest shape")?;
                    if res.len() == 2 && dest_layout.slots.len() == 1 && dest_layout.slots[0] == types::I64 {
                        regs[dest.0] = vec![res[1]];
                    } else {
                        let mut out_vals = Vec::with_capacity(dest_layout.slots.len());
                        for (i, ty) in dest_layout.slots.into_iter().enumerate() {
                            let raw = builder.ins().load(
                                types::I64,
                                MemFlags::trusted(),
                                ctx_ptr,
                                OFF_RET_SLOTS + (i as i32) * 8,
                            );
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
                    let mut cargs = vec![ctx_ptr, next_rem];
                    for a in args {
                        cargs.extend_from_slice(&regs[a.0]);
                    }
                    let call = builder.ins().call(callee, &cargs);
                    let st = builder.inst_results(call)[0];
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
                    )?;
                }
            }
        }

        let phi_args_for = |target: usize| -> Result<Vec<ClifVal>, String> {
            let mut out = Vec::new();
            for (_, sources) in &block_phis[target] {
                let src = sources
                    .iter()
                    .find(|(pred, _)| pred.0 == b_idx)
                    .map(|(_, r)| *r)
                    .ok_or_else(|| format!("missing phi source for pred {b_idx} -> {target}"))?;
                out.extend_from_slice(&regs[src.0]);
            }
            Ok(out)
        };

        match &mir_block.exit {
            Some(Exit::Jump(target)) => {
                let args = phi_args_for(target.0)?;
                builder.ins().jump(mir_blocks[target.0], &args);
            }
            Some(Exit::Branch { condition, yes, no }) => {
                let cond = regs[condition.0][0];
                let yes_args = phi_args_for(yes.0)?;
                let no_args = phi_args_for(no.0)?;
                builder.ins().brif(cond, mir_blocks[yes.0], &yes_args, mir_blocks[no.0], &no_args);
            }
            Some(Exit::Return(reg)) => {
                let ok = builder.ins().iconst(types::I8, 0);
                if fast_ret {
                    builder.ins().return_(&[ok, regs[reg.0][0]]);
                } else {
                    for (i, (&val, &ty)) in regs[reg.0].iter().zip(result_slots.iter()).enumerate() {
                        let packed = pack_slot_to_i64(&mut builder, val, ty);
                        builder.ins().store(
                            MemFlags::trusted(),
                            packed,
                            ctx_ptr,
                            OFF_RET_SLOTS + (i as i32) * 8,
                        );
                    }
                    builder.ins().return_(&[ok]);
                }
            }
            Some(Exit::ReturnUnit) => {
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
    let alignment = code.buffer.alignment.max(module.isa().function_alignment().preferred);
    module.define_function_bytes(func_id, &ctx.func, alignment.into(), code.code_buffer(), code.buffer.relocs())
        .map_err(|e| format!("define {}: {e}", func.name))?;
    module.clear_context(ctx);
    Ok(())
}
