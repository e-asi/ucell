//! Resumable word-register loops for Actor frames. Initialized scalar slots
//! have a fixed memory cost. Each native instruction preserves the exact
//! continuation and metering boundary, including a yield in the middle of a loop.
use crate::{
    Cursor, Fault, Machine,
    eval::Stats,
    owned_async::{Error, Options},
};
use cranelift_codegen::ir::condcodes::IntCC;
use cranelift_codegen::ir::{AbiParam, Block, InstBuilder, MemFlags, Type, Value as V, types};
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext, Switch, Variable};
use cranelift_jit::JITModule;
use cranelift_module::{FuncId, Linkage, Module};
use std::sync::Arc;
use ucellc_mir::nested::{Binary, Exit, Function, Op, Reg, Unary, defined_register_iter, operand_iter};
use ucellc_mir::sum_layout::{Value, ValueShape};
use ucellc_parser::bitwise::Bitwise;
mod batch;
mod funded;
use batch::{BatchCost, BatchEmitter, Cache, Charge, RegisterFile};

const READY: u32 = 0;
const ARITHMETIC: u32 = 1;
const CONTROL: u32 = 2;
type Entry = unsafe extern "C" fn(&mut Window<'_>, u32) -> u32;

#[repr(C)]
struct Window<'a> {
    registers: *mut Option<Value>,
    present: *const u64,
    cancel: *const bool,
    remaining: u64,
    quantum: u32,
    block: u32,
    next_op: u32,
    prev: u32,
    entered: u32,
    touched: u32,
    checked: u32,
    bulk: u8,
    stable: u8,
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
    required: Vec<(usize, u64)>,
    phi_inputs: Vec<(usize, Vec<(usize, u64)>)>,
    phis: usize,
    entry: u32,
}
pub(crate) struct Kernel {
    max_reduction: Option<u64>,
    blocks: Vec<Option<LoopBlock>>,
    registers: Arc<[Register]>,
    entry: Entry,
}
pub(super) struct Plan {
    max_reduction: Option<u64>,
    blocks: Vec<Option<LoopBlock>>,
    registers: Vec<Register>,
    indices: Vec<Option<usize>>,
    slots: Vec<Slot>,
}
// Published code and block descriptors are immutable. Every invocation has
// exclusive access to a private Window and its Actor's register file.
unsafe impl Send for Kernel {}
unsafe impl Sync for Kernel {}

/// Owned async machine with a reusable proof of its scalar register variants.
/// Any mutable access outside the scalar kernel invalidates the proof first.
pub(crate) struct FrameMachine {
    machine: Machine,
    validated: Option<Validated>,
}
struct Validated {
    layout: Arc<[Register]>,
    present: ValidSlots,
    literals_match: bool,
}
enum ValidSlots {
    Inline([u64; 1]),
    Wide(Box<[u64]>),
}
impl ValidSlots {
    fn as_slice(&self) -> &[u64] {
        match self { Self::Inline(bits) => bits, Self::Wide(bits) => bits }
    }
    fn check(regs: &[Register], values: &[Option<Value>]) -> Option<(Self, bool)> {
        let groups = regs.len().div_ceil(64);
        let mut slots = if groups == 1 {
            Self::Inline([0])
        } else {
            Self::Wide(vec![0; groups].into_boxed_slice())
        };
        let bits: &mut [u64] = match &mut slots {
            Self::Inline(bits) => bits,
            Self::Wide(bits) => bits,
        };
        let mut stable = true;
        for (i, reg) in regs.iter().enumerate() {
            let value = match (values.get(reg.id.0)?, reg.kind) {
                (Some(Value::I64(v)), Payload::Signed) => *v as u64,
                (Some(Value::U64(v)), Payload::Unsigned) => *v,
                (Some(Value::Bool(v)), Payload::Bool) => u64::from(*v),
                (None, _) => { stable = false; continue; }
                _ => return None,
            };
            bits[i / 64] |= 1 << (i % 64);
            stable &= reg.literal.is_none_or(|bits| bits == value);
        }
        Some((slots, stable))
    }
}
impl From<Machine> for FrameMachine {
    fn from(machine: Machine) -> Self { Self { machine, validated: None } }
}
impl std::ops::Deref for FrameMachine {
    type Target = Machine;
    fn deref(&self) -> &Machine { &self.machine }
}
impl std::ops::DerefMut for FrameMachine {
    fn deref_mut(&mut self) -> &mut Machine {
        self.validated = None;
        &mut self.machine
    }
}
impl FrameMachine {
    // Code pin transfers only touch the code cache. They leave register values
    // and their initialization state intact across scheduler handoffs.
    pub(crate) fn take_jit_body(&mut self) -> Result<(Arc<Function>, Arc<super::Body>), Fault> {
        self.machine.take_jit_body()
    }
    pub(crate) fn keep_jit_body(&mut self, pin: (Arc<Function>, Arc<super::Body>)) {
        self.machine.active_body = Some(pin);
    }
}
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
#[derive(Clone, Copy)]
enum Payload { Signed, Unsigned, Bool }

#[derive(Clone, Copy)]
struct Slot { offset: i32, kind: Payload, literal: Option<u64> }

struct Register { id: Reg, kind: Payload, literal: Option<u64> }

#[cfg(test)]
#[test]
fn loop_entry_checks_initialized_literal_values_as_well_as_types() {
    let registers = [
        Register { id: Reg(0), kind: Payload::Signed, literal: Some((-7_i64) as u64) },
        Register { id: Reg(1), kind: Payload::Bool, literal: None },
    ];
    let check = |values: &[Option<Value>]| {
        ValidSlots::check(&registers, values).map(|(present, stable)| (present.as_slice()[0], stable))
    };
    assert_eq!(check(&[Some(Value::I64(-7)), Some(Value::Bool(false))]), Some((3, true)));
    assert_eq!(check(&[Some(Value::I64(7)), Some(Value::Bool(false))]), Some((3, false)));
    assert_eq!(check(&[Some(Value::I64(-7)), None]), Some((1, false)));
    assert_eq!(check(&[Some(Value::U64(7)), Some(Value::Bool(true))]), None);
}

fn literal_bits(value: &Value) -> Option<u64> {
    match value {
        Value::I64(v) => Some(*v as u64),
        Value::U64(v) => Some(*v),
        Value::Bool(v) => Some(u64::from(*v)),
        _ => None,
    }
}

impl Payload {
    // Each kernel belongs to this process and this Rust build. Derive the
    // payload offset from a live variant instead of assuming an enum layout.
    fn slot(self, reg: Reg, literal: Option<u64>) -> Option<Slot> {
        let sample = Some(match self {
            Self::Signed => Value::I64(0),
            Self::Unsigned => Value::U64(0),
            Self::Bool => Value::Bool(false),
        });
        let field = match &sample {
            Some(Value::I64(x)) => std::ptr::from_ref(x).addr(),
            Some(Value::U64(x)) => std::ptr::from_ref(x).addr(),
            Some(Value::Bool(x)) => std::ptr::from_ref(x).addr(),
            _ => unreachable!(),
        };
        let offset = reg.0.checked_mul(std::mem::size_of_val(&sample))?
            .checked_add(field - std::ptr::from_ref(&sample).addr())?;
        Some(Slot { offset: offset.try_into().ok()?, kind: self, literal })
    }
    fn load(self, b: &mut FunctionBuilder, base: V, offset: i32) -> V {
        if matches!(self, Self::Bool) {
            let byte = b.ins().load(types::I8, MemFlags::trusted(), base, offset);
            b.ins().uextend(types::I64, byte)
        } else {
            b.ins().load(types::I64, MemFlags::trusted(), base, offset)
        }
    }
}
fn word(b: &mut FunctionBuilder, base: V, slot: Slot) -> V {
    slot.kind.load(b, base, slot.offset)
}
fn store(b: &mut FunctionBuilder, base: V, slot: Slot, value: V) {
    let value = if matches!(slot.kind, Payload::Bool) {
        b.ins().icmp_imm(IntCC::NotEqual, value, 0)
    } else { value };
    b.ins().store(MemFlags::trusted(), value, base, slot.offset);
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
    policy: V,
    sig: cranelift_codegen::ir::SigRef,
    fuel: Variable,
    quantum: Variable,
    touched: Variable,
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
    fn charge(&self, b: &mut FunctionBuilder, op: Option<usize>, work: u64, inputs: i64, check: Option<V>) {
        // 1/2 denote fixed scalar inputs. A block entry or terminator (3)
        // accounts for the entire live set, which bounds all scalar inputs.
        let kind = b.ins().iconst(types::I32, inputs);
        let peak = if inputs == 3 {
            kind
        } else {
            let seen = b.use_var(self.touched);
            b.ins().umax(seen, kind)
        };
        b.def_var(self.touched, peak);
        if work == 0 {
            if let Some(check) = check {
                let external = b.create_block();
                let allowed = b.create_block();
                let denied = b.create_block();
                b.ins().brif(check, external, &[], allowed, &[]);
                b.switch_to_block(external);
                let fuel = b.use_var(self.fuel);
                let zero = b.ins().iconst(types::I64, 0);
                let call = b.ins().call_indirect(self.sig, self.policy, &[self.state, fuel, zero]);
                let failed = b.inst_results(call)[0];
                b.ins().brif(failed, denied, &[], allowed, &[]);
                b.switch_to_block(denied);
                self.position(b, op);
                let code = b.ins().iconst(types::I32, i64::from(CONTROL));
                b.ins().jump(self.done, &[code]);
                b.switch_to_block(allowed);
            }
            return;
        }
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
        let work_val = b.ins().iconst(types::I64, work as i64);
        if let Some(check) = check {
            let external = b.create_block();
            let allowed = b.create_block();
            let denied = b.create_block();
            b.ins().brif(check, external, &[], allowed, &[]);
            b.switch_to_block(external);
            let call = b.ins().call_indirect(self.sig, self.policy, &[self.state, fuel, work_val]);
            let failed = b.inst_results(call)[0];
            b.ins().brif(failed, denied, &[], allowed, &[]);
            b.switch_to_block(denied);
            self.position(b, op);
            let code = b.ins().iconst(types::I32, i64::from(CONTROL));
            b.ins().jump(self.done, &[code]);
            b.switch_to_block(allowed);
        }
        let fuel = b.ins().isub(fuel, work_val);
        let enough = b.ins().icmp_imm(IntCC::UnsignedGreaterThanOrEqual, quantum, work as i64);
        let diff = b.ins().iadd_imm(quantum, -(work as i64));
        let zero = b.ins().iconst(types::I32, 0);
        let quantum = b.ins().select(enough, diff, zero);
        b.def_var(self.fuel, fuel);
        b.def_var(self.quantum, quantum);
    }
}
fn binary_can_fault(op: Binary, signed: bool, rhs_const: Option<u64>) -> bool {
    match op {
        Binary::Add | Binary::Subtract | Binary::Multiply => true,
        Binary::Divide | Binary::Remainder => {
            if !signed {
                !rhs_const.is_some_and(|d| d > 0)
            } else {
                !rhs_const.is_some_and(|bits| {
                    let d = bits as i64;
                    d != 0 && d != -1
                })
            }
        }
        Binary::Bits(Bitwise::Left | Bitwise::Right) => !rhs_const.is_some_and(|s| s < 64),
        _ => false,
    }
}

fn emit_word_op(
    b: &mut FunctionBuilder,
    f: &Function,
    op: &Op,
    dummy_fault: Block,
    read: impl Fn(&mut FunctionBuilder, Reg) -> V,
    const_rhs: impl Fn(Reg) -> Option<u64>,
) -> Result<(Reg, V, Option<Block>), String> {
    let mut fault = None;
    let mut fault_target = |b: &mut FunctionBuilder| {
        let block = b.create_block();
        b.append_block_param(block, types::I8);
        fault = Some(block);
        block
    };
    let (dest, val) = match op {
        Op::Const { dest, value } => {
            (*dest, b.ins().iconst(types::I64, literal_bits(value).unwrap() as i64))
        }
        Op::Equal { dest, left, right } => {
            let x = read(b, *left);
            let y = read(b, *right);
            let eq = b.ins().icmp(IntCC::Equal, x, y);
            (*dest, b.ins().uextend(types::I64, eq))
        }
        Op::Unary { dest, op, value } => {
            let x = read(b, *value);
            let v = match op {
                Unary::Not => b.ins().bxor_imm(x, 1),
                Unary::BitNot => b.ins().bnot(x),
                Unary::Neg => {
                    let min = b.ins().icmp_imm(IntCC::Equal, x, i64::MIN);
                    let ok = b.create_block();
                    let err = fault_target(b);
                    let code = b.ins().iconst(types::I8, 0);
                    b.ins().brif(min, err, &[code], ok, &[]);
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
            let x = read(b, *left);
            let y = read(b, *right);
            let signed = matches!(f.kinds[left.0], ValueShape::I64);
            let rhs_const = const_rhs(*right);
            let target = if binary_can_fault(*op, signed, rhs_const) {
                fault_target(b)
            } else {
                dummy_fault
            };
            let v = crate::cranelift_jit::lower_int_binary(
                b,
                *op,
                signed,
                x,
                y,
                rhs_const,
                target,
            )?;

            let v = if b.func.dfg.value_type(v) == types::I64 {
                v
            } else {
                b.ins().uextend(types::I64, v)
            };
            (*dest, v)
        }
        _ => unreachable!(),
    };
    Ok((dest, val, fault))
}

fn emit_phis(
    b: &mut FunctionBuilder,
    phis: &[Op],
    predecessor: Variable,
    words: V,
    slot: &impl Fn(Reg) -> Slot,
) -> Result<(), String> {
    if phis.is_empty() {
        return Ok(());
    }
    let prev = b.use_var(predecessor);
    let mut staged = Vec::with_capacity(phis.len());
    for op in phis {
        let Op::Phi { dest, sources } = op else { unreachable!() };
        let Some((_, first)) = sources.first() else {
            return Err("empty verified Phi".into());
        };
        // Untaken edges may refer to still-uninitialized registers. Only the
        // selected payload is read, after the predecessor's validity check.
        let mut address = b.ins().iadd_imm(words, i64::from(slot(*first).offset));
        for (pred, src) in &sources[1..] {
            let other = b.ins().iadd_imm(words, i64::from(slot(*src).offset));
            let selected = b.ins().icmp_imm(IntCC::Equal, prev, pred.0 as i64);
            address = b.ins().select(selected, other, address);
        }
        staged.push((*dest, slot(*dest).kind.load(b, address, 0)));
    }
    for (dest, val) in staged {
        store(b, words, slot(dest), val);
    }
    Ok(())
}

fn masks(regs: impl Iterator<Item = Reg>, indices: &[Option<usize>]) -> Vec<(usize, u64)> {
    let mut groups = std::collections::BTreeMap::new();
    for reg in regs {
        let index = indices[reg.0].unwrap();
        *groups.entry(index / 64).or_default() |= 1u64 << (index % 64);
    }
    groups.into_iter().collect()
}

fn available(b: &mut FunctionBuilder, present: &[V], group: usize, mask: u64) -> V {
    let has = b.ins().band_imm(present[group], mask as i64);
    b.ins().icmp_imm(IntCC::Equal, has, mask as i64)
}

impl Plan {
    pub(super) fn prepare(f: &Function, reductions: &[u64]) -> Option<Self> {
        if f.blocks.len() > 128 || f.blocks.iter().map(|b| b.operations.len()).sum::<usize>() > 1024
        {
            return None;
        }
        let mut back = false;
        let mut next_label = 0;
        let mut registers = Vec::new();
        let mut indices = vec![None; f.kinds.len()];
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
                    indices[reg.0].get_or_insert_with(|| {
                        let kind = match f.kinds[reg.0] {
                            ValueShape::Bool => Payload::Bool,
                            ValueShape::I64 => Payload::Signed,
                            _ => Payload::Unsigned,
                        };
                        registers.push(Register { id: reg, kind, literal: None });
                        registers.len() - 1
                    });
                }
                let phis = block
                    .operations
                    .iter()
                    .take_while(|op| matches!(op, Op::Phi { .. }))
                    .count();
                let required = masks(
                    block.operations.iter().flat_map(defined_register_iter)
                        .chain(block.operations[phis..].iter().flat_map(operand_iter))
                        .chain(condition),
                    &indices,
                );
                let mut incoming = std::collections::BTreeMap::<usize, Vec<Reg>>::new();
                for op in &block.operations[..phis] {
                    let Op::Phi { sources, .. } = op else { unreachable!() };
                    for (pred, source) in sources {
                        incoming.entry(pred.0).or_default().push(*source);
                    }
                }
                let phi_inputs = incoming.into_iter()
                    .map(|(pred, regs)| (pred, masks(regs.into_iter(), &indices))).collect();
                let entry = next_label;
                next_label += (block.operations.len() - phis + 2) as u32;
                Some(LoopBlock {
                    required,
                    phi_inputs,
                    phis,
                    entry,
                })
            })
            .collect();
        if !back || blocks.iter().all(Option::is_none) {
            return None;
        }
        // Verified MIR gives every register a single definition. A validated
        // literal slot will keep the same bits throughout a native invocation.
        for op in f.blocks.iter().flat_map(|b| &b.operations) {
            if let Op::Const { dest, value } = op {
                if let Some(i) = indices[dest.0] { registers[i].literal = literal_bits(value); }
            }
        }
        let slots: Vec<_> = registers.iter().map(|r| r.kind.slot(r.id, r.literal)).collect::<Option<_>>()?;
        Some(Self {
            max_reduction: reductions.iter().max().copied(),
            blocks,
            registers,
            indices,
            slots,
        })
    }

    pub(super) fn define(
        &self,
        module: &mut JITModule,
        f: &Function,
        reductions: &[u64],
    ) -> Result<FuncId, String> {
        let blocks = &self.blocks;
        let registers = &self.registers;
        let indices = &self.indices;
        let slots = &self.slots;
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
        let bulk = at(&mut b, state, types::I8, std::mem::offset_of!(Window, bulk));
        let cancel = at(&mut b, state, ptr, std::mem::offset_of!(Window, cancel));
        let zero = b.ins().iconst(types::I32, 0);
        // Keep the logical PC and peak input class in SSA across native edges.
        // The host only observes them when the kernel returns.
        let predecessor = Variable::from_u32(2);
        let current = Variable::from_u32(3);
        let touched = Variable::from_u32(4);
        for (var, offset) in [
            (predecessor, std::mem::offset_of!(Window, prev)),
            (current, std::mem::offset_of!(Window, block)),
        ] {
            b.declare_var(var, types::I32);
            let value = at(&mut b, state, types::I32, offset);
            b.def_var(var, value);
        }
        b.declare_var(touched, types::I32);
        b.def_var(touched, zero);
        let words = at(&mut b, state, ptr, std::mem::offset_of!(Window, registers));
        let slot = |reg: Reg| slots[indices[reg.0].expect("verified word register")];
        let mask_base = at(&mut b, state, ptr, std::mem::offset_of!(Window, present));
        let present: Vec<_> = (0..registers.len().div_ceil(64))
            .map(|i| at(&mut b, mask_base, types::I64, i * 8))
            .collect();
        let mut all_initialized = b.ins().iconst(types::I8, 1);
        for (group, &bits) in present.iter().enumerate() {
            let width = (registers.len() - group * 64).min(64);
            let full = u64::MAX >> (64 - width);
            let complete = b.ins().icmp_imm(IntCC::Equal, bits, full as i64);
            all_initialized = b.ins().band(all_initialized, complete);
        }
        let policy = b
            .ins()
            .iconst(ptr, check_policy as *const () as usize as i64);
        let met = Meter {
            state,
            policy,
            sig,
            fuel,
            quantum,
            touched,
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
        let stable = at(&mut b, state, types::I8, std::mem::offset_of!(Window, stable));
        dispatch.emit(&mut b, start, stop);
        let validated_blocks: Vec<_> = blocks
            .iter()
            .map(|plan| plan.is_some().then(|| b.create_block()))
            .collect();
        let file = RegisterFile { base: words, slots: &slots, indices: &indices };
        let batches = BatchEmitter { f, plans: &blocks, file, meter: &met, reductions, cancel };
        let precise = funded::emit(&mut b, &batches, &labels, &validated_blocks, predecessor, current, stable, bulk)?;
        for (i, (plan, block)) in blocks.iter().zip(&f.blocks).enumerate() {
            let Some(plan) = plan else { continue };
            b.switch_to_block(precise[i]);
            let validated = validated_blocks[i].unwrap();
            if !plan.phi_inputs.is_empty() {
                let partial = b.create_block();
                b.ins().brif(all_initialized, validated, &[], partial, &[]);
                b.switch_to_block(partial);
            }
            for &(group, mask) in &plan.required {
                let stable = available(&mut b, &present, group, mask);
                let enter = b.create_block();
                b.ins().brif(stable, enter, &[], stop, &[]);
                b.switch_to_block(enter);
            }
            if !plan.phi_inputs.is_empty() {
                let prev = b.use_var(predecessor);
                let mut valid = b.ins().iconst(types::I8, 0);
                for (pred, groups) in &plan.phi_inputs {
                    let mut edge = b.ins().icmp_imm(IntCC::Equal, prev, *pred as i64);
                    for &(group, bits) in groups {
                        let initialized = available(&mut b, &present, group, bits);
                        edge = b.ins().band(edge, initialized);
                    }
                    valid = b.ins().bor(valid, edge);
                }
                b.ins().brif(valid, validated, &[], stop, &[]);
            } else {
                b.ins().jump(validated, &[]);
            }
            b.switch_to_block(validated);
            let entry_work = reductions[i];
            let ops = &block.operations[plan.phis..];
            let branch = b.create_block();
            let mut arithmetic_faults = Vec::new();
            // A fully funded, uninterrupted block can debit its reduction together.
            // Partial slices, deadlines, shared fuel and low fuel enter the exact
            // instruction labels below. Faults debit only the executed prefix.
            if ops.len() <= 32 {
                let q = b.use_var(quantum);
                let q64 = b.ins().uextend(types::I64, q);
                let rem = b.use_var(fuel);
                let avail = b.ins().umin(rem, q64);
                let enough = b.ins().icmp_imm(IntCC::UnsignedGreaterThanOrEqual, avail, entry_work as i64);
                let fast = b.ins().band(enough, bulk);
                let cancelled = b.ins().atomic_load(types::I8, MemFlags::trusted(), cancel);
                let fast = b.ins().band_not(fast, cancelled);
                let batch = b.create_block();
                let slow = b.create_block();
                b.ins().brif(fast, batch, &[], slow, &[]);
                b.switch_to_block(batch);
                emit_phis(&mut b, &block.operations[..plan.phis], predecessor, words, &slot)?;
                let cache = Cache::Local(vec![None; slots.len()]);
                batches.emit(&mut b, i, cache, Charge::default(), None)?.debit(&mut b, &met);
                b.ins().jump(branch, &[]);
                b.switch_to_block(slow);
            }
            met.charge(&mut b, None, entry_work, 3, Some(checked));
            emit_phis(&mut b, &block.operations[..plan.phis], predecessor, words, &slot)?;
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
                // Poll cancellation on entry, resume and at least every 32 ops.
                let check = (n != 0 && n % 32 == 0).then_some(checked);
                met.charge(&mut b, Some(n), 0, inputs as i64, check);
                let (dest, value, fault) = emit_word_op(
                    &mut b,
                    f,
                    op,
                    stop,
                    |b, reg| word(b, words, slot(reg)),
                    |_| None,
                )?;
                store(&mut b, words, slot(dest), value);
                if let Some(fault) = fault {
                    arithmetic_faults.push((fault, n));
                }
            }
            let resume = *resumes[i].last().unwrap();
            b.ins().jump(resume, &[]);
            b.switch_to_block(resume);
            met.charge(&mut b, Some(block.operations.len()), 0, 3, None);
            b.ins().jump(branch, &[]);
            b.switch_to_block(branch);
            let pred = b.ins().iconst(types::I32, i as i64);
            b.def_var(predecessor, pred);
            match block.exit.as_ref().unwrap() {
                Exit::Jump(t) => {
                    let target = b.ins().iconst(types::I32, t.0 as i64);
                    b.def_var(current, target);
                    b.ins().jump(labels[t.0], &[]);
                }
                Exit::Branch { condition, yes, no } => {
                    let test = word(&mut b, words, slot(*condition));
                    let y = b.ins().iconst(types::I32, yes.0 as i64);
                    let n = b.ins().iconst(types::I32, no.0 as i64);
                    let target = b.ins().select(test, y, n);
                    b.def_var(current, target);
                    b.ins().brif(test, labels[yes.0], &[], labels[no.0], &[]);
                }
                _ => unreachable!(),
            }
            for (fault, n) in arithmetic_faults {
                b.switch_to_block(fault);
                b.set_cold_block(fault);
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
        for (var, offset) in [
            (predecessor, std::mem::offset_of!(Window, prev)),
            (current, std::mem::offset_of!(Window, block)),
            (touched, std::mem::offset_of!(Window, touched)),
        ] {
            let value = b.use_var(var);
            set(&mut b, state, value, offset);
        }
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
        Ok(id)
    }

    pub(super) fn finish(self, module: &JITModule, id: FuncId) -> Kernel {
        let entry =
            unsafe { std::mem::transmute::<*const u8, Entry>(module.get_finalized_function(id)) };
        Kernel {
            max_reduction: self.max_reduction,
            blocks: self.blocks,
            registers: self.registers.into(),
            entry,
        }
    }
}
impl Kernel {
    pub(crate) fn run(
        &self,
        frame: &mut FrameMachine,
        options: &Options,
        ancestor: usize,
        q: &mut u32,
        remaining: &mut u64,
        stats: &mut Stats,
    ) -> Result<(), Error> {
        let m = &mut frame.machine;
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
        let max_cost = self.max_reduction.unwrap_or(1);
        let low_fuel = *remaining < u64::from(*q).saturating_add(max_cost);
        // The validity bits guard native accesses to real enum payloads. Only
        // initialized slots of the exact expected variant may be read or written.
        if frame.validated.as_ref().is_none_or(|checked| !Arc::ptr_eq(&checked.layout, &self.registers)) {
            let Some((present, literals_match)) = ValidSlots::check(&self.registers, &m.registers) else { return Ok(()) };
            frame.validated = Some(Validated { layout: self.registers.clone(), present, literals_match });
        }
        let checked = frame.validated.as_ref().unwrap();
        let present = checked.present.as_slice();
        if plan.required.iter().any(|&(group, mask)| present[group] & mask != mask) {
            return Ok(());
        }
        // Both pointers remain valid through the generated call. Read the flag
        // with a Cranelift atomic load, matching the host's cancellation polls.
        static NEVER_CANCELLED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        let mut window = Window {
            cancel: options.cancel.as_deref().unwrap_or(&NEVER_CANCELLED).as_ptr(),
            registers: m.registers.as_mut_ptr(),
            present: present.as_ptr(),
            remaining: *remaining,
            quantum: *q,
            block: start.block as u32,
            next_op: 0,
            prev: start.predecessor.map_or(u32::MAX, |i| i as u32),
            entered: 0,
            touched: 0,
            checked: u32::from(external || low_fuel),
            bulk: u8::from(options.shared.is_none() && options.deadline.is_none()),
            stable: u8::from(checked.literals_match),
            boundary_work: step_cost,
            options,
            error: None,
        };
        let label = if start.entered {
            plan.entry + 1 + (start.next_op - plan.phis) as u32
        } else {
            plan.entry
        };
        // The exclusive register file stays allocated across the call. Each
        // load/store is guarded by the live variant bits for its block/edge.
        // Partial resumes were checked above and only scalar payloads change.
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
        stats.steps += used;
        *remaining = window.remaining;
        *q = window.quantum;
        m.cursor = Cursor {
            block: window.block as usize,
            next_op: window.next_op as usize,
            entered: window.entered != 0,
            predecessor: Some(window.prev as usize).filter(|_| window.prev != u32::MAX),
        };
        match result {
            READY => Ok(()),
            ARITHMETIC => Err(Error::Machine(Fault::Arithmetic)),
            _ => Err(window
                .error
                .unwrap_or(Error::Plan("invalid scalar native exit".into()))),
        }
    }
}
