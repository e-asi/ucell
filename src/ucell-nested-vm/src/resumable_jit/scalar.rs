//! Resumable word-register loops for Actor frames. Initialized scalar slots
//! have a fixed memory cost. Each native instruction preserves the exact
//! continuation and metering boundary, including a yield in the middle of a loop.
use super::{CodeMemory, isa};
use crate::{
    Cursor, Fault, Machine,
    eval::Stats,
    owned_async::{Error, Options},
};
use cranelift_codegen::ir::condcodes::IntCC;
use cranelift_codegen::ir::{AbiParam, Block, InstBuilder, MemFlags, Type, Value as V, types};
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext, Switch, Variable};
use cranelift_jit::{JITBuilder, JITModule};
use cranelift_module::{Linkage, Module};
use ucellc_mir::nested::{Exit, Function, Op, Reg, Unary, defined_register_iter, operand_iter};
use ucellc_mir::sum_layout::{Value, ValueShape};

const INLINE_WORDS: usize = 65; // 64 register values and their initialization mask.
const READY: u32 = 0;
const ARITHMETIC: u32 = 1;
const CONTROL: u32 = 2;
type Entry = unsafe extern "C" fn(&mut Window<'_>, u32) -> u32;

#[repr(C)]
struct Window<'a> {
    words: *mut u64,
    remaining: u64,
    quantum: u32,
    block: u32,
    next_op: u32,
    prev: u32,
    entered: u32,
    touched: u32,
    checked: u32,
    boundary_work: u64,
    options: &'a Options,
    error: Option<Error>,
}
extern "C" fn check_policy(state: &mut Window<'_>, remaining: u64, work: u64) -> u32 {
    let result = (|| {
        crate::owned_async::control(state.options)?;
        if work > remaining {
            if let Some(shared) = &state.options.shared {
                shared.fail(Fault::FuelExceeded);
            }
            return Err(Error::FuelExceeded);
        }
        if let Some(shared) = &state.options.shared {
            shared.charge(work)?;
        }
        Ok(())
    })();
    if let Err(error) = result {
        state.error = Some(error);
        1
    } else {
        0
    }
}
struct LoopBlock {
    written: Vec<(usize, u64)>,
    phis: usize,
    entry: u32,
}
pub(crate) struct Kernel {
    _code: CodeMemory,
    blocks: Vec<Option<LoopBlock>>,
    registers: Vec<Reg>,
    entry: Entry,
}
// Published code and block descriptors are immutable. Every invocation has
// exclusive access to a private Window and its Actor's register file.
unsafe impl Send for Kernel {}
unsafe impl Sync for Kernel {}
fn pure(op: &Op) -> bool {
    matches!(
        op,
        Op::Const {
            value: Value::I64(_) | Value::U64(_) | Value::Bool(_),
            ..
        } | Op::Phi { .. }
            | Op::Binary { .. }
            | Op::Equal { .. }
            | Op::Unary { .. }
    )
}
fn index(r: Reg) -> i32 {
    (r.0 * std::mem::size_of::<u64>()) as i32
}
fn word(b: &mut FunctionBuilder, state: V, r: Reg) -> V {
    b.ins()
        .load(types::I64, MemFlags::trusted(), state, index(r))
}
fn store(b: &mut FunctionBuilder, state: V, r: Reg, value: V) {
    b.ins().store(MemFlags::trusted(), value, state, index(r));
}
fn at(b: &mut FunctionBuilder, state: V, ty: Type, offset: usize) -> V {
    b.ins().load(ty, MemFlags::trusted(), state, offset as i32)
}
fn set(b: &mut FunctionBuilder, state: V, value: V, offset: usize) {
    b.ins()
        .store(MemFlags::trusted(), value, state, offset as i32);
}
struct Meter {
    state: V,
    checked: V,
    boundary: V,
    policy: V,
    sig: cranelift_codegen::ir::SigRef,
    fuel: Variable,
    quantum: Variable,
    done: Block,
}
impl Meter {
    fn position(&self, b: &mut FunctionBuilder, op: Option<usize>) {
        let entered = b.ins().iconst(types::I32, i64::from(op.is_some()));
        let operation = b.ins().iconst(types::I32, op.unwrap_or(0) as i64);
        set(
            b,
            self.state,
            entered,
            std::mem::offset_of!(Window, entered),
        );
        set(
            b,
            self.state,
            operation,
            std::mem::offset_of!(Window, next_op),
        );
    }
    fn charge(&self, b: &mut FunctionBuilder, op: Option<usize>, work: V, inputs: i64) {
        let external = b.create_block();
        let allowed = b.create_block();
        let denied = b.create_block();
        let fuel = b.use_var(self.fuel);
        let quantum = b.use_var(self.quantum);
        let take = b.create_block();
        let exhausted = b.create_block();
        b.ins().brif(quantum, take, &[], exhausted, &[]);
        b.switch_to_block(exhausted);
        self.position(b, op);
        let result = b.ins().iconst(types::I32, i64::from(READY));
        b.ins().jump(self.done, &[result]);
        b.switch_to_block(take);
        // 1/2 denote fixed scalar inputs. A block entry or terminator (3)
        // accounts for the entire live set, which bounds all scalar inputs.
        let seen = at(
            b,
            self.state,
            types::I32,
            std::mem::offset_of!(Window, touched),
        );
        let kind = b.ins().iconst(types::I32, inputs);
        let peak = b.ins().umax(seen, kind);
        set(b, self.state, peak, std::mem::offset_of!(Window, touched));
        b.ins().brif(self.checked, external, &[], allowed, &[]);
        b.switch_to_block(external);
        let call = b
            .ins()
            .call_indirect(self.sig, self.policy, &[self.state, fuel, work]);
        let failed = b.inst_results(call)[0];
        b.ins().brif(failed, denied, &[], allowed, &[]);
        b.switch_to_block(denied);
        self.position(b, op);
        let code = b.ins().iconst(types::I32, i64::from(CONTROL));
        b.ins().jump(self.done, &[code]);
        b.switch_to_block(allowed);
        let fuel = b.ins().isub(fuel, work);
        let quantum = b.ins().iadd_imm(quantum, -1);
        b.def_var(self.fuel, fuel);
        b.def_var(self.quantum, quantum);
    }
}
impl Kernel {
    pub(super) fn compile(f: &Function) -> Result<Option<Self>, String> {
        if f.blocks.len() > 128 || f.blocks.iter().map(|b| b.operations.len()).sum::<usize>() > 1024
        {
            return Ok(None);
        }
        let mut back = false;
        let mut next_label = 0;
        let mut registers = Vec::new();
        let mut slots = vec![None; f.kinds.len()];
        let blocks: Vec<_> = f
            .blocks
            .iter()
            .enumerate()
            .map(|(index, block)| {
                let (condition, backedge) = match block.exit.as_ref()? {
                    Exit::Jump(t) => (None, t.0 <= index),
                    Exit::Branch { condition, yes, no } => {
                        (Some(*condition), yes.0 <= index || no.0 <= index)
                    }
                    _ => return None,
                };
                if !block.operations.iter().all(pure) {
                    return None;
                }
                let used = || {
                    block
                        .operations
                        .iter()
                        .flat_map(|op| defined_register_iter(op).chain(operand_iter(op)))
                        .chain(condition)
                };
                if !used().all(|reg| {
                    matches!(
                        f.kinds[reg.0],
                        ValueShape::U64 | ValueShape::I64 | ValueShape::Bool
                    )
                }) {
                    return None;
                }
                back |= backedge;
                for reg in used() {
                    slots[reg.0].get_or_insert_with(|| {
                        registers.push(reg);
                        Reg(registers.len() - 1)
                    });
                }
                let phis = block
                    .operations
                    .iter()
                    .take_while(|op| matches!(op, Op::Phi { .. }))
                    .count();
                let mut written = std::collections::BTreeMap::new();
                for reg in block.operations.iter().flat_map(defined_register_iter) {
                    let slot = slots[reg.0].unwrap().0;
                    *written.entry(slot / 64).or_insert(0) |= 1u64 << (slot % 64);
                }
                let entry = next_label;
                next_label += (block.operations.len() - phis + 2) as u32;
                Some(LoopBlock {
                    written: written.into_iter().collect(),
                    phis,
                    entry,
                })
            })
            .collect();
        if !back || blocks.iter().all(Option::is_none) {
            return Ok(None);
        }
        let builder = JITBuilder::with_isa(isa(true)?, cranelift_module::default_libcall_names());
        let mut code = CodeMemory(Some(JITModule::new(builder)));
        let module = code.0.as_mut().unwrap();
        let ptr = module.target_config().pointer_type();
        let mut entry_sig = module.make_signature();
        entry_sig
            .params
            .extend([AbiParam::new(ptr), AbiParam::new(types::I32)]);
        entry_sig.returns.push(AbiParam::new(types::I32));
        let id = module
            .declare_function("ucell_actor_scalar", Linkage::Local, &entry_sig)
            .map_err(|e| e.to_string())?;
        let mut policy_sig = module.make_signature();
        policy_sig.params.extend([
            AbiParam::new(ptr),
            AbiParam::new(types::I64),
            AbiParam::new(types::I64),
        ]);
        policy_sig.returns.push(AbiParam::new(types::I32));
        let mut ctx = module.make_context();
        ctx.func.signature = entry_sig;
        let mut bc = FunctionBuilderContext::new();
        let mut b = FunctionBuilder::new(&mut ctx.func, &mut bc);
        let sig = b.import_signature(policy_sig);
        let entry = b.create_block();
        b.append_block_params_for_function_params(entry);
        b.switch_to_block(entry);
        let state = b.block_params(entry)[0];
        let start = b.block_params(entry)[1];
        let done = b.create_block();
        b.append_block_param(done, types::I32);
        let fuel = Variable::from_u32(0);
        b.declare_var(fuel, types::I64);
        let quantum = Variable::from_u32(1);
        b.declare_var(quantum, types::I32);
        let init = at(
            &mut b,
            state,
            types::I64,
            std::mem::offset_of!(Window, remaining),
        );
        b.def_var(fuel, init);
        let init = at(
            &mut b,
            state,
            types::I32,
            std::mem::offset_of!(Window, quantum),
        );
        b.def_var(quantum, init);
        let checked = at(
            &mut b,
            state,
            types::I32,
            std::mem::offset_of!(Window, checked),
        );
        let words = at(&mut b, state, ptr, std::mem::offset_of!(Window, words));
        let slot = |reg: Reg| slots[reg.0].expect("verified word register");
        let present: Vec<_> = (0..registers.len().div_ceil(64))
            .map(|i| word(&mut b, words, Reg(registers.len() + i)))
            .collect();
        let boundary = at(
            &mut b,
            state,
            types::I64,
            std::mem::offset_of!(Window, boundary_work),
        );
        let policy = b
            .ins()
            .iconst(ptr, check_policy as *const () as usize as i64);
        let met = Meter {
            state,
            checked,
            boundary,
            policy,
            sig,
            fuel,
            quantum,
            done,
        };
        let stop = b.create_block();
        let labels: Vec<_> = blocks
            .iter()
            .map(|plan| {
                if plan.is_some() {
                    b.create_block()
                } else {
                    stop
                }
            })
            .collect();
        let mut dispatch = Switch::new();
        let mut resumes = Vec::with_capacity(blocks.len());
        for (i, plan) in blocks.iter().enumerate() {
            let mut ops = Vec::new();
            if let Some(plan) = plan {
                dispatch.set_entry(u128::from(plan.entry), labels[i]);
                for (off, _) in (plan.phis..=f.blocks[i].operations.len()).enumerate() {
                    let label = b.create_block();
                    dispatch.set_entry(u128::from(plan.entry) + 1 + off as u128, label);
                    ops.push(label);
                }
            }
            resumes.push(ops);
        }
        dispatch.emit(&mut b, start, stop);
        for (i, (plan, block)) in blocks.iter().zip(&f.blocks).enumerate() {
            let Some(plan) = plan else { continue };
            b.switch_to_block(labels[i]);
            for &(group, mask) in &plan.written {
                let has = b.ins().band_imm(present[group], mask as i64);
                let stable = b.ins().icmp_imm(IntCC::Equal, has, mask as i64);
                let enter = b.create_block();
                b.ins().brif(stable, enter, &[], stop, &[]);
                b.switch_to_block(enter);
            }
            met.charge(&mut b, None, met.boundary, 3);
            let prev = at(
                &mut b,
                state,
                types::I32,
                std::mem::offset_of!(Window, prev),
            );
            let mut staged = Vec::new();
            for op in &block.operations {
                let Op::Phi { dest, sources } = op else { break };
                let Some((_, first)) = sources.first() else {
                    return Err("empty verified Phi".into());
                };
                let mut val = word(&mut b, words, slot(*first));
                for (pred, src) in &sources[1..] {
                    let other = word(&mut b, words, slot(*src));
                    let selected = b.ins().icmp_imm(IntCC::Equal, prev, pred.0 as i64);
                    val = b.ins().select(selected, other, val);
                }
                staged.push((*dest, val));
            }
            for (dest, val) in staged {
                store(&mut b, words, slot(dest), val);
            }
            let mut arithmetic_faults = Vec::new();
            for (n, op) in block.operations.iter().enumerate() {
                if matches!(op, Op::Phi { .. }) {
                    continue;
                }
                let resume = resumes[i][n - plan.phis];
                b.ins().jump(resume, &[]);
                b.switch_to_block(resume);
                let inputs = match op {
                    Op::Binary { .. } | Op::Equal { .. } => 2,
                    _ => 1,
                };
                let work = b.ins().iconst(
                    types::I64,
                    1 + (inputs * std::mem::size_of::<Value>() / 64) as i64,
                );
                met.charge(&mut b, Some(n), work, inputs as i64);
                let (dest, val) = match op {
                    Op::Const { dest, value } => {
                        let bits = match value {
                            Value::I64(v) => *v,
                            Value::U64(v) => *v as i64,
                            Value::Bool(v) => i64::from(*v),
                            _ => unreachable!(),
                        };
                        (*dest, b.ins().iconst(types::I64, bits))
                    }
                    Op::Equal { dest, left, right } => {
                        let x = word(&mut b, words, slot(*left));
                        let y = word(&mut b, words, slot(*right));
                        let eq = b.ins().icmp(IntCC::Equal, x, y);
                        (*dest, b.ins().uextend(types::I64, eq))
                    }
                    Op::Unary { dest, op, value } => {
                        let x = word(&mut b, words, slot(*value));
                        let v = match op {
                            Unary::Not => b.ins().bxor_imm(x, 1),
                            Unary::BitNot => b.ins().bnot(x),
                            Unary::Neg => {
                                let min = b.ins().icmp_imm(IntCC::Equal, x, i64::MIN);
                                let ok = b.create_block();
                                let err = b.create_block();
                                b.ins().brif(min, err, &[], ok, &[]);
                                b.switch_to_block(err);
                                met.position(&mut b, Some(n));
                                let code = b.ins().iconst(types::I32, i64::from(ARITHMETIC));
                                b.ins().jump(done, &[code]);
                                b.switch_to_block(ok);
                                b.ins().ineg(x)
                            }
                        };
                        (*dest, v)
                    }
                    Op::Binary {
                        dest,
                        op,
                        left,
                        right,
                    } => {
                        let x = word(&mut b, words, slot(*left));
                        let y = word(&mut b, words, slot(*right));
                        let fault = b.create_block();
                        b.append_block_param(fault, types::I8);
                        let v = crate::cranelift_jit::lower_int_binary(
                            &mut b,
                            *op,
                            matches!(f.kinds[left.0], ValueShape::I64),
                            x,
                            y,
                            None,
                            fault,
                        )?;
                        arithmetic_faults.push((fault, n));
                        let v = if b.func.dfg.value_type(v) == types::I64 {
                            v
                        } else {
                            b.ins().uextend(types::I64, v)
                        };
                        (*dest, v)
                    }
                    _ => unreachable!(),
                };
                store(&mut b, words, slot(dest), val);
            }
            let resume = *resumes[i].last().unwrap();
            b.ins().jump(resume, &[]);
            b.switch_to_block(resume);
            met.charge(&mut b, Some(block.operations.len()), met.boundary, 3);
            let pred = b.ins().iconst(types::I32, i as i64);
            set(&mut b, state, pred, std::mem::offset_of!(Window, prev));
            match block.exit.as_ref().unwrap() {
                Exit::Jump(t) => {
                    let target = b.ins().iconst(types::I32, t.0 as i64);
                    set(&mut b, state, target, std::mem::offset_of!(Window, block));
                    b.ins().jump(labels[t.0], &[]);
                }
                Exit::Branch { condition, yes, no } => {
                    let test = word(&mut b, words, slot(*condition));
                    let y = b.ins().iconst(types::I32, yes.0 as i64);
                    let n = b.ins().iconst(types::I32, no.0 as i64);
                    let target = b.ins().select(test, y, n);
                    set(&mut b, state, target, std::mem::offset_of!(Window, block));
                    b.ins().brif(test, labels[yes.0], &[], labels[no.0], &[]);
                }
                _ => unreachable!(),
            }
            for (fault, n) in arithmetic_faults {
                b.switch_to_block(fault);
                met.position(&mut b, Some(n));
                let code = b.ins().iconst(types::I32, i64::from(ARITHMETIC));
                b.ins().jump(done, &[code]);
            }
        }
        b.switch_to_block(stop);
        let result = b.ins().iconst(types::I32, i64::from(READY));
        b.ins().jump(done, &[result]);
        b.switch_to_block(done);
        let result = b.block_params(done)[0];
        let q = b.use_var(quantum);
        let rem = b.use_var(fuel);
        set(&mut b, state, q, std::mem::offset_of!(Window, quantum));
        set(&mut b, state, rem, std::mem::offset_of!(Window, remaining));
        b.ins().return_(&[result]);
        b.seal_all_blocks();
        b.finalize();
        module
            .define_function(id, &mut ctx)
            .map_err(|e| format!("compile scalar {}: {e}", f.name))?;
        module.finalize_definitions().map_err(|e| e.to_string())?;
        let entry =
            unsafe { std::mem::transmute::<*const u8, Entry>(module.get_finalized_function(id)) };
        Ok(Some(Self {
            _code: code,
            blocks,
            registers,
            entry,
        }))
    }
    pub(crate) fn run(
        &self,
        m: &mut Machine,
        options: &Options,
        ancestor: usize,
        q: &mut u32,
        remaining: &mut u64,
        stats: &mut Stats,
    ) -> Result<(), Error> {
        let start = m.cursor;
        let Some(plan) = &self.blocks[start.block] else {
            return Ok(());
        };
        if *q == 0 {
            return Ok(());
        }
        let live = m.live_register_bytes()?;
        if live < 2 * std::mem::size_of::<Value>() {
            return Ok(());
        }
        let memory = m
            .managed_memory_bytes()?
            .checked_add(ancestor)
            .and_then(|base| base.checked_add(live.checked_mul(4)?))
            .ok_or(Error::MemoryExceeded)?;
        if memory > options.max_memory_bytes.min(crate::MAX_MANAGED_FRAME_BYTES) {
            return Ok(());
        }
        let step_cost = 1 + live as u64 / 64;
        let external =
            options.cancel.is_some() || options.deadline.is_some() || options.shared.is_some();
        // If a nonshared request could exhaust its fuel in this slice, use the
        // per-instruction compiled entry to report the exact fault location.
        if !external && *remaining < u64::from(*q) * step_cost {
            return Ok(());
        }
        // Non-scalar slots stay in the managed frame and still count toward
        // boundary fuel and memory. Only registers used by native blocks cross.
        let count = self.registers.len();
        let len = count + count.div_ceil(64);
        let mut inline = [0; INLINE_WORDS];
        let mut spill;
        let storage = if len <= INLINE_WORDS {
            &mut inline[..len]
        } else {
            spill = vec![0; len];
            &mut spill[..]
        };
        let (words, present) = storage.split_at_mut(count);
        for (i, reg) in self.registers.iter().enumerate() {
            words[i] = match &m.registers[reg.0] {
                Some(Value::I64(v)) => *v as u64,
                Some(Value::U64(v)) => *v,
                Some(Value::Bool(v)) => u64::from(*v),
                None => continue,
                _ => return Ok(()),
            };
            present[i / 64] |= 1u64 << (i % 64);
        }
        if plan
            .written
            .iter()
            .any(|&(group, mask)| present[group] & mask != mask)
        {
            return Ok(());
        }
        let mut window = Window {
            words: storage.as_mut_ptr(),
            remaining: *remaining,
            quantum: *q,
            block: start.block as u32,
            next_op: 0,
            prev: start.predecessor.map_or(u32::MAX, |i| i as u32),
            entered: 0,
            touched: 0,
            checked: u32::from(external),
            boundary_work: step_cost,
            options,
            error: None,
        };
        let label = if start.entered {
            plan.entry + 1 + (start.next_op - plan.phis) as u32
        } else {
            plan.entry
        };
        let result = unsafe { (self.entry)(&mut window, label) };
        if window.touched != 0 {
            let input = if window.touched == 3 {
                live
            } else {
                window.touched as usize * std::mem::size_of::<Value>()
            };
            stats.peak_memory_bytes = stats.peak_memory_bytes.max(memory - 4 * (live - input));
        }
        let used = *remaining - window.remaining;
        stats.fuel_used += used;
        stats.steps += u64::from(*q - window.quantum);
        *remaining = window.remaining;
        *q = window.quantum;
        m.cursor = Cursor {
            block: window.block as usize,
            next_op: window.next_op as usize,
            entered: window.entered != 0,
            predecessor: Some(window.prev as usize).filter(|_| window.prev != u32::MAX),
        };
        // Only initialized scalars are changed; per-register costs and total live
        // bytes therefore stay identical throughout the generated loop.
        for (i, reg) in self.registers.iter().enumerate() {
            match &mut m.registers[reg.0] {
                Some(Value::I64(v)) => *v = storage[i] as i64,
                Some(Value::U64(v)) => *v = storage[i],
                Some(Value::Bool(v)) => *v = storage[i] != 0,
                _ => {}
            }
        }
        match result {
            READY => Ok(()),
            ARITHMETIC => Err(Error::Machine(Fault::Arithmetic)),
            _ => Err(window
                .error
                .unwrap_or(Error::Plan("invalid scalar native exit".into()))),
        }
    }
}
