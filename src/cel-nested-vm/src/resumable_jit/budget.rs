//! Precomputed terms of the managed Actor instruction budget. The register
//! ledger still supplies the current size of variable-width values.
use super::{Function, Machine, Op, Reg};
use crate::jit_fuel::{ExtraCost, Reduction};
use crate::owned_async::Error;
use celc_mir::sum_layout::Value;
use celc_parser::value_builtins::ValueBuiltin;

enum Inputs {
    Constant,
    One(Reg),
    Two(Reg, Reg),
    Live,
}
enum Fuel {
    Fixed,
    Operands,
    InPlaceIndex { source: Reg, dest: Reg },
}
pub(crate) struct PlannedBudget {
    inputs: Inputs,
    fixed_bytes: usize,
    fixed_fuel: u64,
    fuel: Fuel,
    scratch: usize,
}
impl PlannedBudget {
    pub(super) fn prepare(f: &Function, op: Option<&Op>, reduction: Reduction) -> Option<Self> {
        let mut plan = Self {
            inputs: Inputs::Constant,
            fixed_bytes: 0,
            fixed_fuel: reduction.base,
            fuel: match (reduction.extra, op) {
                (ExtraCost::Operands, _) => Fuel::Operands,
                (ExtraCost::InPlaceIndex, Some(Op::WithIndex { source, dest, .. })) =>
                    Fuel::InPlaceIndex { source: *source, dest: *dest },
                _ => Fuel::Fixed,
            },
            scratch: 0,
        };
        let Some(op) = op else {
            // Some Phi groups charge only selected result operands.
            if reduction.extra != ExtraCost::None { return None; }
            plan.inputs = Inputs::Live;
            return Some(plan);
        };
        match op {
            Op::Call { name, .. } => {
                let builtin = ValueBuiltin::from_name(name)?;
                let (bytes, work) = match builtin {
                    ValueBuiltin::BinaryPackI64 | ValueBuiltin::BinaryPackU64 =>
                        (2 * std::mem::size_of::<Value>(), 2),
                    ValueBuiltin::BinaryUnpackU64 => (crate::eval::binary_reader_width(builtin)?, 8),
                    _ => return None,
                };
                // Value calls reserve 44 times the input bytes plus fixed codec scratch.
                // Keep the same formula as the generic codec preflight.
                if reduction.extra != ExtraCost::ValueCall { return None; }
                let (fuel, memory) = crate::eval::value_call_budget(bytes, work).ok()?;
                plan.fixed_fuel = plan.fixed_fuel.checked_add(fuel)?;
                plan.scratch = memory;
                return Some(plan);
            }
            Op::CallUnit { .. } | Op::VecNew { .. } | Op::VecReserve { .. } => return None,
            Op::Const { value, .. } => plan.fixed_bytes = crate::eval::logical_value_bytes(value).ok()?,
            _ => {}
        }
        for reg in crate::eval::operand_iter(op) {
            if crate::eval::fixed_scalar(&f.kinds[reg.0]) {
                plan.fixed_bytes = plan.fixed_bytes.checked_add(std::mem::size_of::<Value>())?;
            } else {
                plan.inputs = match plan.inputs {
                    Inputs::Constant => Inputs::One(reg),
                    Inputs::One(first) => Inputs::Two(first, reg),
                    _ => return None,
                };
            }
        }
        Some(plan)
    }
    pub(crate) fn costs(&self, m: &Machine) -> Result<(u64, usize), Error> {
        let dynamic = match self.inputs {
            Inputs::Constant => 0,
            Inputs::One(reg) => m.register_bytes(reg)?,
            Inputs::Two(a,b) => m.register_bytes(a)?.checked_add(m.register_bytes(b)?).ok_or(Error::FuelExceeded)?,
            Inputs::Live => m.live_register_bytes()?,
        };
        let bytes = self.fixed_bytes.checked_add(dynamic).ok_or(Error::FuelExceeded)?;
        let scratch = bytes.checked_mul(4).and_then(|bytes| bytes.checked_add(self.scratch)).ok_or(Error::MemoryExceeded)?;
        let extra = match self.fuel {
            Fuel::Fixed => 0,
            Fuel::InPlaceIndex { source, dest } if m.can_replace_scalar_index(source, dest) => 1,
            _ => 1 + bytes as u64 / 64,
        };
        let fuel = self.fixed_fuel.checked_add(extra).ok_or(Error::FuelExceeded)?;
        Ok((fuel, scratch))
    }
}
