//! Straight-line groups of verified scalar operations in the ordinary VM.
//! Each group is bounded and ends at a control transfer or a generic op.
use super::eval::Error;
use super::eval_registers::ScalarRegisters;
use super::eval_scalars::{RegisterSlot, ScalarKind};
use super::{checked_integer_binary, float_binary, Fault, Machine};
use ucellc_mir::{
    nested::{Binary, Exit, Function, Op, Reg, Unary},
    sum_layout::{Value, ValueShape},
};

pub(super) const MAX_BUNDLE: usize = 24;

pub(super) enum ScalarOp {
    Const(Reg, u64),
    Signed(Reg, Binary, Reg, Reg),
    Unsigned(Reg, Binary, Reg, Reg),
    Float32(Reg, Binary, Reg, Reg),
    Float64(Reg, Binary, Reg, Reg),
    FloatEqual(Reg, Reg, Reg, ScalarKind),
    Equal(Reg, Reg, Reg, bool),
    Negate(Reg, Reg),
    XorMask(Reg, Reg, u64),
    Not(Reg, Reg),
    Index(Reg, Reg, Reg, ScalarKind, ScalarKind),
    Len(Reg, Reg),
}

impl ScalarOp {
    pub fn from_mir(op: &Op, f: &Function, registers: &ScalarRegisters) -> Option<Self> {
        let kind = |r: Reg| &f.kinds[r.0];
        let scalar = |r| ScalarKind::of(kind(r));
        let slot = |r: &Reg| registers.get(*r);
        Some(match op {
            Op::Const { dest, value } => Self::Const(slot(dest), scalar(*dest)?.bits(value)?),
            Op::Binary {
                dest,
                op,
                left,
                right,
            } => match scalar(*left)? {
                ScalarKind::I64 => Self::Signed(slot(dest), *op, slot(left), slot(right)),
                ScalarKind::U64 => Self::Unsigned(slot(dest), *op, slot(left), slot(right)),
                ScalarKind::Bool => Self::Equal(slot(dest), slot(left), slot(right), false),
                ScalarKind::F32 => Self::Float32(slot(dest), *op, slot(left), slot(right)),
                ScalarKind::F64 => Self::Float64(slot(dest), *op, slot(left), slot(right)),
            },
            Op::Equal { dest, left, right } => match scalar(*left)? {
                kind @ (ScalarKind::F32 | ScalarKind::F64) => {
                    Self::FloatEqual(slot(dest), slot(left), slot(right), kind)
                }
                _ => Self::Equal(slot(dest), slot(left), slot(right), true),
            },
            Op::Unary {
                dest,
                op: Unary::Neg,
                value,
            } => match scalar(*value)? {
                ScalarKind::I64 => Self::Negate(slot(dest), slot(value)),
                ScalarKind::F32 => Self::XorMask(slot(dest), slot(value), 1 << 31),
                ScalarKind::F64 => Self::XorMask(slot(dest), slot(value), 1 << 63),
                _ => return None,
            },
            Op::Unary {
                dest,
                op: Unary::Not,
                value,
            } => Self::Not(slot(dest), slot(value)),
            Op::Unary {
                dest,
                op: Unary::BitNot,
                value,
            } if matches!(scalar(*value), Some(ScalarKind::I64 | ScalarKind::U64)) => {
                Self::XorMask(slot(dest), slot(value), u64::MAX)
            }
            Op::Index {
                dest,
                source,
                index,
            } if matches!(kind(*source), ValueShape::Vector(_)) => {
                Self::Index(slot(dest), *source, slot(index), scalar(*index)?, scalar(*dest)?)
            }
            Op::Len { dest, source } if matches!(kind(*source), ValueShape::Vector(_)) => {
                Self::Len(slot(dest), *source)
            }
            _ => return None,
        })
    }

    fn inputs(&self) -> u64 {
        match self {
            Self::Const(..)
            | Self::Negate(..)
            | Self::XorMask(..)
            | Self::Not(..)
            | Self::Len(..) => 1,
            _ => 2,
        }
    }

    fn scratch(&self) -> usize {
        (4 * self.inputs() as usize + 8) * std::mem::size_of::<Value>()
    }

    fn execute(&self, machine: &Machine, slots: &mut [RegisterSlot]) -> Result<(), Error> {
        // MIR verification proves the type and availability of every scalar
        // operand. Ownership moves retire only generic Vec slots.
        let word = |reg: Reg| slots[reg.0].word;
        let arithmetic = Error::Runtime(Fault::Arithmetic);
        let (dest, bits) = match *self {
            Self::Const(dest, bits) => (dest, bits),
            Self::Signed(dest, op, left, right) => (
                dest,
                checked_integer_binary!(
                    op,
                    word(left) as i64,
                    word(right) as i64,
                    |n| n as u64,
                    u64::from
                )
                .ok_or(arithmetic)?,
            ),
            Self::Unsigned(dest, op, left, right) => (
                dest,
                checked_integer_binary!(op, word(left), word(right), |n| n, u64::from)
                    .ok_or(arithmetic)?,
            ),
            Self::Float32(dest, op, left, right) => (
                dest,
                float_binary!(
                    op,
                    f32::from_bits(word(left) as u32),
                    f32::from_bits(word(right) as u32),
                    |n: f32| u64::from(n.to_bits()),
                    u64::from
                ),
            ),
            Self::Float64(dest, op, left, right) => (
                dest,
                float_binary!(
                    op,
                    f64::from_bits(word(left)),
                    f64::from_bits(word(right)),
                    f64::to_bits,
                    u64::from
                ),
            ),
            Self::FloatEqual(dest, left, right, kind) => {
                let equal = match kind {
                    ScalarKind::F32 => {
                        f32::from_bits(word(left) as u32) == f32::from_bits(word(right) as u32)
                    }
                    ScalarKind::F64 => f64::from_bits(word(left)) == f64::from_bits(word(right)),
                    _ => return Err(invalid().into()),
                };
                (dest, u64::from(equal))
            }
            Self::Equal(dest, left, right, equal) => {
                (dest, u64::from((word(left) == word(right)) == equal))
            }
            Self::Negate(dest, source) => (
                dest,
                (word(source) as i64).checked_neg().ok_or(arithmetic)? as u64,
            ),
            Self::XorMask(dest, source, mask) => (dest, word(source) ^ mask),
            Self::Not(dest, value) => (dest, word(value) ^ 1),
            Self::Index(dest, source, index, index_kind, element_kind) => {
                let Value::Vector { elements, .. } = machine.read_ref(source)? else {
                    return Err(invalid().into());
                };
                let index = match index_kind {
                    ScalarKind::I64 => usize::try_from(word(index) as i64).map_err(|_| {
                        Error::InvalidValue("sequence index must be nonnegative".into())
                    })?,
                    ScalarKind::U64 => usize::try_from(word(index)).map_err(|_| {
                        Error::InvalidValue("sequence index exceeds address space".into())
                    })?,
                    _ => return Err(invalid().into()),
                };
                let element = elements
                    .get(index)
                    .ok_or_else(|| Error::InvalidValue("sequence index out of bounds".into()))?;
                (dest, element_kind.bits(element).ok_or_else(invalid)?)
            }
            Self::Len(dest, source) => {
                let Value::Vector { elements, .. } = machine.read_ref(source)? else {
                    return Err(invalid().into());
                };
                (dest, elements.len() as u64)
            }
        };
        slots[dest.0] = RegisterSlot::scalar(bits);
        Ok(())
    }
}

fn invalid() -> Fault {
    Fault::InvalidPlan("invalid verified scalar bundle operand".into())
}

enum Tail {
    Jump(usize),
    Branch(Reg, usize, usize),
}

pub(super) struct Bundle {
    ops: Vec<Instruction>,
    tail: Option<Tail>,
    pub fuel: u64,
    pub scratch: usize,
}

struct Instruction {
    op: ScalarOp,
    // Keep exact accounting at a fault without recalculating the running
    // prefix on every successful execution.
    fault_steps: u64,
    fault_fuel: u64,
    fault_scratch: usize,
}

pub(super) struct Completed {
    pub steps: u64,
    pub fuel: u64,
    pub scratch: usize,
    pub result: Result<(), Error>,
}

impl Bundle {
    pub fn execute(&self, machine: &mut Machine, slots: &mut [RegisterSlot]) -> Completed {
        for instruction in &self.ops {
            if let Err(error) = instruction.op.execute(machine, slots) {
                return Completed {
                    steps: instruction.fault_steps,
                    fuel: instruction.fault_fuel,
                    scratch: instruction.fault_scratch,
                    result: Err(error),
                };
            }
        }
        let result = (|| {
            if let Some(tail) = &self.tail {
                let target = match *tail {
                    Tail::Jump(target) => target,
                    Tail::Branch(condition, yes, no) => {
                        if slots[condition.0].word != 0 {
                            yes
                        } else {
                            no
                        }
                    }
                };
                machine.jump(target)?;
            } else {
                machine.cursor.next_op += self.ops.len();
            }
            Ok(())
        })();
        Completed {
            steps: (self.ops.len() + usize::from(self.tail.is_some())) as u64,
            fuel: self.fuel,
            scratch: self.scratch,
            result,
        }
    }
}

pub(super) struct Bundles(Vec<Vec<Option<Bundle>>>);

impl Bundles {
    pub fn build(function: &Function, registers: &ScalarRegisters) -> Option<Self> {
        let mut blocks = Vec::new();
        let mut any = false;
        for block in &function.blocks {
            let mut bundles = Vec::with_capacity(block.operations.len() + 1);
            bundles.resize_with(block.operations.len() + 1, || None);
            let mut index = 0;
            while index < block.operations.len() {
                let ops = block.operations[index..]
                    .iter()
                    .take(MAX_BUNDLE)
                    .map_while(|op| ScalarOp::from_mir(op, function, registers))
                    .collect::<Vec<_>>();
                if ops.is_empty() {
                    index += 1;
                    continue;
                }
                let tail = if index + ops.len() == block.operations.len() {
                    match block.exit {
                        Some(Exit::Jump(target)) => Some(Tail::Jump(target.0)),
                        Some(Exit::Branch { condition, yes, no }) => {
                            Some(Tail::Branch(registers.get(condition), yes.0, no.0))
                        }
                        _ => None,
                    }
                } else {
                    None
                };
                let len = ops.len();
                if len > 1 || tail.is_some() {
                    let mut fuel = 0;
                    let mut scratch = 0;
                    let ops = ops
                        .into_iter()
                        .enumerate()
                        .map(|(index, op)| {
                            let previous_fuel = fuel;
                            let previous_scratch = scratch;
                            fuel += 4 * op.inputs() + 1;
                            scratch = scratch.max(op.scratch());
                            // A bad index is rejected before preflight. For
                            // other operations preflight happens before execution.
                            let (fault_steps, fault_fuel, fault_scratch) =
                                if matches!(op, ScalarOp::Index(..)) {
                                    (index as u64, previous_fuel, previous_scratch)
                                } else {
                                    (index as u64 + 1, fuel, scratch)
                                };
                            Instruction {
                                op,
                                fault_steps,
                                fault_fuel,
                                fault_scratch,
                            }
                        })
                        .collect();
                    fuel += match tail {
                        Some(Tail::Jump(_)) => 1,
                        Some(Tail::Branch(..)) => 5,
                        None => 0,
                    };
                    bundles[index] = Some(Bundle {
                        ops,
                        tail,
                        fuel,
                        scratch,
                    });
                    any = true;
                }
                index += len;
            }
            let exit = match block.exit {
                Some(Exit::Jump(target)) => Some((Tail::Jump(target.0), 1, 0)),
                Some(Exit::Branch { condition, yes, no })
                    if ScalarKind::of(&function.kinds[condition.0]).is_some() =>
                {
                    Some((Tail::Branch(registers.get(condition), yes.0, no.0), 5, 4 * std::mem::size_of::<Value>()))
                }
                _ => None,
            };
            // A block can consist of just Phis and a branch. Make its exit
            // available to a following scalar span without enabling scalar
            // slots in functions that had no bundles to begin with.
            if let Some((tail, fuel, scratch)) = exit {
                bundles[block.operations.len()] = Some(Bundle {
                    ops: Vec::new(),
                    tail: Some(tail),
                    fuel,
                    scratch,
                });
            }
            blocks.push(bundles);
        }
        any.then_some(Self(blocks))
    }

    pub fn get(&self, block: usize, operation: usize) -> Option<&Bundle> {
        self.0[block].get(operation)?.as_ref()
    }
}
