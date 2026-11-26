//! Fold small, completed subtrees of branching pure scalar recursion. Each
//! entry carries its original reduction cost and simultaneous guest depth.
use super::{OFF_SCALAR_NEXT_DEPTH, fuel_register::Counter};
use cranelift_codegen::ir::{GlobalValue, InstBuilder, MemFlags, Value, condcodes::IntCC, types};
use cranelift_frontend::FunctionBuilder;
use cranelift_jit::JITModule;
use cranelift_module::{DataDescription, Module};
use ucellc_mir::{
    nested::{Binary, Exit, Function, Op},
    sum_layout::{Value as Literal, ValueShape},
};

#[derive(Clone, Copy)]
struct Entry {
    value: u64,
    fuel: u64,
    depth: u64,
}

// Only use smaller arguments whose complete execution has already been
// proved. Checked arithmetic, unsupported operations and cycles end the table.
fn evaluate(f: &Function, costs: &[u64], n: usize, prior: &[Entry]) -> Option<Entry> {
    let mut regs = vec![None; f.kinds.len()];
    regs[f.parameters[0].0] = Some(n as u64);
    let mut block = 0;
    let mut fuel = 0u64;
    let mut depth = 1;
    for _ in 0..f.blocks.len() {
        let bb = &f.blocks[block];
        fuel = fuel.checked_add(costs[block])?;
        for op in &bb.operations {
            let (dest, value) = match op {
                Op::Const {
                    dest,
                    value: Literal::U64(v),
                } => (*dest, *v),
                Op::Binary {
                    dest,
                    op,
                    left,
                    right,
                } => {
                    let (a, b) = (regs[left.0]?, regs[right.0]?);
                    (
                        *dest,
                        match op {
                            Binary::Add => a.checked_add(b)?,
                            Binary::Subtract => a.checked_sub(b)?,
                            Binary::Multiply => a.checked_mul(b)?,
                            Binary::Less => u64::from(a < b),
                            Binary::LessEqual => u64::from(a <= b),
                            Binary::Greater => u64::from(a > b),
                            Binary::GreaterEqual => u64::from(a >= b),
                            _ => return None,
                        },
                    )
                }
                Op::Call { dest, name, args } if name == &f.name => {
                    let [arg] = args.as_slice() else { return None };
                    let child = prior.get(usize::try_from(regs[arg.0]?).ok()?)?;
                    fuel = fuel.checked_add(child.fuel)?;
                    depth = depth.max(1 + child.depth);
                    (*dest, child.value)
                }
                _ => return None,
            };
            regs[dest.0] = Some(value);
        }
        match *bb.exit.as_ref()? {
            Exit::Jump(to) => block = to.0,
            Exit::Branch { condition, yes, no } => {
                block = if regs[condition.0]? != 0 { yes.0 } else { no.0 }
            }
            Exit::Return(r) => {
                return Some(Entry {
                    value: regs[r.0]?,
                    fuel,
                    depth,
                });
            }
            _ => return None,
        }
    }
    None
}

pub(super) struct Table {
    data: GlobalValue,
    len: usize,
}

impl Table {
    pub(super) fn compile(
        module: &mut JITModule,
        ir: &mut cranelift_codegen::ir::Function,
        f: &Function,
        costs: &[u64],
    ) -> Result<Option<Self>, String> {
        if f.signature.parameters.as_slice() != [ValueShape::U64]
            || f.signature.result != Some(ValueShape::U64)
            || f.kinds.len() > 128
            || f.kinds
                .iter()
                .any(|s| !matches!(s, ValueShape::U64 | ValueShape::Bool))
            || f.blocks
                .iter()
                .flat_map(|b| &b.operations)
                .filter(|op| matches!(op,Op::Call{name,..} if name==&f.name))
                .take(2)
                .count()
                < 2
        {
            return Ok(None);
        }
        let mut entries = Vec::new();
        for n in 0..16 {
            let Some(entry) = evaluate(f, costs, n, &entries) else {
                break;
            };
            // Subtrees exceeding one safepoint slice cannot be paid in a single
            // fast-path debit, and capping here keeps signed `slice_fuel` comparisons exact.
            if entry.fuel > super::FUEL_SLICE as u64 {
                break;
            }
            entries.push(entry);
        }
        if !entries.iter().any(|e| e.depth >= 3) {
            return Ok(None);
        }
        let bytes: Vec<_> = entries
            .iter()
            .flat_map(|e| [e.value, e.fuel, e.depth])
            .flat_map(u64::to_ne_bytes)
            .collect();
        let mut desc = DataDescription::new();
        desc.define(bytes.into_boxed_slice());
        desc.set_align(8);
        let id = module
            .declare_anonymous_data(false, false)
            .map_err(|e| e.to_string())?;
        module.define_data(id, &desc).map_err(|e| e.to_string())?;
        Ok(Some(Self {
            data: module.declare_data_in_func(id, ir),
            len: entries.len(),
        }))
    }

    pub(super) fn emit(
        &self,
        b: &mut FunctionBuilder,
        ctx: Value,
        arg: Value,
        depth: Value,
        fuel: Counter,
    ) {
        let lookup = b.create_block();
        let normal = b.create_block();
        let hit = b
            .ins()
            .icmp_imm(IntCC::UnsignedLessThan, arg, self.len as i64);
        b.ins().brif(hit, lookup, &[], normal, &[]);
        b.switch_to_block(lookup);
        let addr = b.ins().global_value(types::I64, self.data);
        let offset = b.ins().imul_imm(arg, 24);
        let row = b.ins().iadd(addr, offset);
        let cost = b.ins().load(types::I64, MemFlags::trusted(), row, 8);
        let frames = b.ins().load(types::I64, MemFlags::trusted(), row, 16);
        let credit = fuel.get(b);
        let funded = b
            .ins()
            .icmp(IntCC::SignedGreaterThanOrEqual, credit, cost);
        // This tree's previously admitted depth covers both peak memory and
        // peak depth. A new peak must run the normal prologue at each level.
        let floor = b
            .ins()
            .load(types::I64, MemFlags::trusted(), ctx, OFF_SCALAR_NEXT_DEPTH);
        let admitted_floor = b.ins().umin(depth, floor);
        let available = b.ins().isub(depth, admitted_floor);
        let admitted = b
            .ins()
            .icmp(IntCC::UnsignedGreaterThanOrEqual, available, frames);
        let fits = b.ins().band(funded, admitted);
        let fast = b.create_block();
        b.ins().brif(fits, fast, &[], normal, &[]);
        b.switch_to_block(fast);
        let left = b.ins().isub(credit, cost);
        fuel.set(b, left);
        fuel.write_abi(b, ctx);
        let result = b.ins().load(types::I64, MemFlags::trusted(), row, 0);
        let ok = b.ins().iconst(types::I8, 0);
        b.ins().return_(&[ok, result]);
        b.switch_to_block(normal);
    }
}
