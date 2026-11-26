//! Register access and exact prefix charges shared by the two full-block emitters.
use super::*;

#[derive(Clone, Copy)]
pub(super) struct RegisterFile<'a> {
    pub(super) base: V,
    pub(super) slots: &'a [Slot],
    pub(super) indices: &'a [Option<usize>],
}
pub(super) enum Cache {
    Local(Vec<Option<V>>),
    Loop,
}
impl RegisterFile<'_> {
    pub(super) fn variable(index: usize) -> Variable {
        Variable::from_u32(5 + index as u32)
    }
    pub(super) fn read(self, b: &mut FunctionBuilder, reg: Reg, cache: &Cache) -> V {
        let index = self.indices[reg.0].unwrap();
        match cache {
            Cache::Local(values) => {
                values[index].unwrap_or_else(|| word(b, self.base, self.slots[index]))
            }
            Cache::Loop => match self.slots[index].literal {
                Some(bits) => b.ins().iconst(types::I64, bits as i64),
                None => b.use_var(Self::variable(index)),
            },
        }
    }
    pub(super) fn write(self, b: &mut FunctionBuilder, reg: Reg, value: V, cache: &mut Cache) {
        let index = self.indices[reg.0].unwrap();
        match cache {
            Cache::Local(values) => values[index] = Some(value),
            Cache::Loop if self.slots[index].literal.is_some() => return,
            Cache::Loop => b.def_var(Self::variable(index), value),
        }
        store(b, self.base, self.slots[index], value);
    }
}

// The frame tariff charges variable work at block boundaries. Represent
// that work symbolically so native edges can combine charges at compile time.
#[derive(Clone, Copy, Default, PartialEq)]
pub(super) struct Charge {
    steps: i64,
    fixed: i64,
    boundaries: i64,
}
impl Charge {
    pub(super) fn add(self, rhs: Self) -> Self {
        Self {
            steps: self.steps + rhs.steps,
            fixed: self.fixed + rhs.fixed,
            boundaries: self.boundaries + rhs.boundaries,
        }
    }
    pub(super) fn sub(self, rhs: Self) -> Self {
        Self {
            steps: self.steps - rhs.steps,
            fixed: self.fixed - rhs.fixed,
            boundaries: self.boundaries - rhs.boundaries,
        }
    }
    pub(super) fn min(self, rhs: Self) -> Self {
        Self {
            steps: self.steps.min(rhs.steps),
            fixed: self.fixed.min(rhs.fixed),
            boundaries: self.boundaries.min(rhs.boundaries),
        }
    }
    pub(super) fn debit(self, b: &mut FunctionBuilder, met: &Meter) {
        if self.fixed != 0 || self.boundaries != 0 {
            let fuel = b.use_var(met.fuel);
            let fuel = if self.boundaries == 0 {
                fuel
            } else {
                let work = b.ins().imul_imm(met.boundary, self.boundaries);
                b.ins().isub(fuel, work)
            };
            let fuel = b.ins().iadd_imm(fuel, -self.fixed);
            b.def_var(met.fuel, fuel);
        }
        if self.steps != 0 {
            let q = b.use_var(met.quantum);
            let q = b.ins().iadd_imm(q, -self.steps);
            b.def_var(met.quantum, q);
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct BatchCost {
    pub(super) reduction: Option<u64>,
}
impl BatchCost {
    fn entry(self) -> Charge {
        Charge {
            steps: 1,
            fixed: self.reduction.unwrap_or(0) as i64,
            boundaries: i64::from(self.reduction.is_none()),
        }
    }
    fn exit(self) -> Charge {
        Charge {
            steps: 1,
            fixed: 0,
            boundaries: i64::from(self.reduction.is_none()),
        }
    }
    fn operation(self, op: &Op) -> Charge {
        let inputs = if matches!(op, Op::Binary { .. } | Op::Equal { .. }) {
            2
        } else {
            1
        };
        let fixed = if self.reduction.is_some() {
            0
        } else {
            1 + (inputs * std::mem::size_of::<Value>() / 64) as i64
        };
        Charge {
            steps: 1,
            fixed,
            boundaries: 0,
        }
    }
    pub(super) fn total(self, ops: &[Op]) -> Charge {
        ops.iter().fold(self.entry().add(self.exit()), |sum, op| {
            sum.add(self.operation(op))
        })
    }
}

pub(super) struct BatchEmitter<'a> {
    pub(super) f: &'a Function,
    pub(super) plans: &'a [Option<LoopBlock>],
    pub(super) resumes: &'a [Vec<Block>],
    pub(super) file: RegisterFile<'a>,
    pub(super) meter: &'a Meter,
    pub(super) reductions: Option<&'a [u64]>,
    pub(super) cancel: V,
}
impl BatchEmitter<'_> {
    pub(super) fn emit(
        &self,
        b: &mut FunctionBuilder,
        i: usize,
        mut cache: Cache,
        carried: Charge,
    ) -> Result<Charge, String> {
        let phis = self.plans[i].as_ref().unwrap().phis;
        let ops = &self.f.blocks[i].operations[phis..];
        let cost = BatchCost {
            reduction: self.reductions.map(|r| r[i]),
        };
        let met = self.meter;
        let peak = b.ins().iconst(types::I32, 3);
        b.def_var(met.touched, peak);
        let mut charged = carried.add(cost.entry());
        let mut faults = Vec::new();
        for (i, op) in ops.iter().enumerate() {
            charged = charged.add(cost.operation(op));
            let (dest, value, fault) =
                emit_word_op(b, self.f, op, |b, reg| self.file.read(b, reg, &cache))?;
            self.file.write(b, dest, value, &mut cache);
            if let Some(fault) = fault {
                faults.push((fault, i, charged));
            }
        }
        let commit = b.create_block();
        if cost.reduction.is_none() {
            let cancelled = b
                .ins()
                .atomic_load(types::I8, MemFlags::trusted(), self.cancel);
            let interrupted = b.create_block();
            b.ins().brif(cancelled, interrupted, &[], commit, &[]);
            b.switch_to_block(interrupted);
            b.set_cold_block(interrupted);
            charged.debit(b, met);
            b.ins().jump(*self.resumes[i].last().unwrap(), &[]);
        } else {
            b.ins().jump(commit, &[]);
        }
        for (fault, i, prefix) in faults {
            b.switch_to_block(fault);
            b.set_cold_block(fault);
            prefix.debit(b, met);
            met.position(b, Some(phis + i));
            let code = b.ins().iconst(types::I32, i64::from(ARITHMETIC));
            b.ins().jump(met.done, &[code]);
        }
        b.switch_to_block(commit);
        Ok(charged.add(cost.exit()))
    }
}
