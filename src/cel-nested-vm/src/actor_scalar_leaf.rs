//! Bounded, effect-free Actor handlers that can publish a typed result inline.
//! The ordinary handler path remains responsible for faults and resource limits
//! when a leaf cannot finish.
use super::*;
use celc_async_mir::owned::SegmentExit;
use celc_mir::{
    nested::{Binary, Exit, Function, Op, Unary},
    sum_layout::ValueShape,
};

const MAX_REGISTERS: usize = 32;
const MAX_OPERATIONS: usize = 32;
const MAX_BLOCKS: usize = 8;
const INLINE_FUEL: u32 = 64;

fn acyclic(edges: impl Iterator<Item = [Option<usize>; 2]>) -> bool {
    let pending: Vec<_> = edges
        .map(|edges| {
            edges
                .into_iter()
                .flatten()
                .fold(0u16, |mask, target| mask | (1 << target))
        })
        .collect();
    let mut finished = 0u16;
    for _ in &pending {
        let ready = pending.iter().enumerate().fold(0, |ready, (index, edges)| {
            if edges & !finished == 0 {
                ready | (1 << index)
            } else {
                ready
            }
        });
        if ready == finished {
            break;
        }
        finished = ready;
    }
    finished.count_ones() as usize == pending.len()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Signed,
    Unsigned,
    Bool,
}
impl Kind {
    fn from_shape(shape: &ValueShape) -> Option<Self> {
        match shape {
            ValueShape::I64 => Some(Self::Signed),
            ValueShape::U64 => Some(Self::Unsigned),
            ValueShape::Bool => Some(Self::Bool),
            _ => None,
        }
    }

    fn bits(self, value: &Value) -> Option<u64> {
        match (self, value) {
            (Self::Signed, Value::I64(value)) => Some(*value as u64),
            (Self::Unsigned, Value::U64(value)) => Some(*value),
            (Self::Bool, Value::Bool(value)) => Some(u64::from(*value)),
            _ => None,
        }
    }

    fn value(self, bits: u64) -> Value {
        match self {
            Self::Signed => Value::I64(bits as i64),
            Self::Unsigned => Value::U64(bits),
            Self::Bool => Value::Bool(bits != 0),
        }
    }
}

#[derive(Clone, Copy)]
struct Register {
    index: usize,
    kind: Kind,
}

#[derive(Clone, Copy)]
enum Step {
    Add(usize, usize, usize),
    Sub(usize, usize, usize),
    Mul(usize, usize, usize),
    Binary(usize, Kind, Binary, usize, usize),
    Equal(usize, usize, usize),
    Neg(usize, usize),
    Not(usize, usize),
    BitNot(usize, usize),
    Copy(usize, usize),
    Const(usize, u64),
}

struct StraightLine {
    args: Box<[Register]>,
    steps: Box<[Step]>,
    out: Box<[Register]>,
    stats: crate::eval::Stats,
}

enum Code {
    StraightLine(StraightLine),
    ControlFlow(Arc<owned_async::Executable>),
}

pub(super) struct Leaf {
    code: Code,
    has_reply: bool,
}

impl Leaf {
    pub(super) fn prepare(
        executable: &Arc<owned_async::Executable>,
        handler: &HandlerContract,
        contract: &ActorTypeContract,
    ) -> Option<Self> {
        let has_reply = handler.output.is_some();
        if handler
            .output
            .as_ref()
            .is_some_and(|shape| Kind::from_shape(shape).is_none())
            || contract.state.len() > crate::actor::MAX_INLINE_SCALAR_FIELDS
            || handler
                .arguments
                .iter()
                .chain(&contract.state)
                .any(|field| Kind::from_shape(&field.shape).is_none())
            || executable.native_enabled()
        {
            return None;
        }

        let segments = executable.program().entry().segments();
        if let [segment] = segments {
            if matches!(segment.exit, SegmentExit::Complete) {
                if let Some(code) = StraightLine::prepare(
                    executable,
                    &segment.function,
                    contract.state.len(),
                    has_reply,
                ) {
                    return Some(Self {
                        code: Code::StraightLine(code),
                        has_reply,
                    });
                }
            }
        }

        // With no calls, effects, or heap-backed values, the existing frame can
        // safely execute short control flow before any state is published.
        if segments.len() > MAX_BLOCKS
            || segments
                .iter()
                .map(|segment| segment.function.blocks.len())
                .sum::<usize>()
                > MAX_BLOCKS
            || segments
                .iter()
                .flat_map(|segment| &segment.function.blocks)
                .map(|block| block.operations.len())
                .sum::<usize>()
                > MAX_OPERATIONS
            || !acyclic(segments.iter().map(|segment| match &segment.exit {
                SegmentExit::Jump { next, .. } => [Some(*next), None],
                SegmentExit::Branch { yes, no, .. } => [Some(yes.target), Some(no.target)],
                _ => [None, None],
            }))
            || segments.iter().any(|segment| {
                !matches!(
                    segment.exit,
                    SegmentExit::Complete | SegmentExit::Jump { .. } | SegmentExit::Branch { .. }
                ) || segment.function.kinds.len() > MAX_REGISTERS
                    || !acyclic(
                        segment
                            .function
                            .blocks
                            .iter()
                            .map(|block| match &block.exit {
                                Some(Exit::Jump(target)) => [Some(target.0), None],
                                Some(Exit::Branch { yes, no, .. }) => [Some(yes.0), Some(no.0)],
                                _ => [None, None],
                            }),
                    )
                    || segment.function.kinds.iter().any(|shape| match shape {
                        ValueShape::Struct { fields, .. } => fields
                            .iter()
                            .any(|(_, field)| Kind::from_shape(field).is_none()),
                        scalar => Kind::from_shape(scalar).is_none(),
                    })
                    || segment
                        .function
                        .blocks
                        .iter()
                        .flat_map(|block| &block.operations)
                        .any(|op| {
                            !matches!(
                                op,
                                Op::Binary { .. }
                                    | Op::Equal { .. }
                                    | Op::Unary { .. }
                                    | Op::Clone { .. }
                                    | Op::Record { .. }
                                    | Op::Const {
                                        value: Value::I64(_) | Value::U64(_) | Value::Bool(_),
                                        ..
                                    }
                            )
                        })
            })
        {
            return None;
        }

        Some(Self {
            code: Code::ControlFlow(Arc::clone(executable)),
            has_reply,
        })
    }

    fn eval(
        &self,
        image: &Arc<CodeImage>,
        state: &mut [Value],
        args: &[Value],
        budget: u32,
        options: &owned_async::Options,
    ) -> Option<(Option<Value>, crate::eval::Stats)> {
        if options.shared.is_some() {
            return None;
        }

        match &self.code {
            Code::StraightLine(code) => {
                if options.max_depth < code.stats.max_depth
                    || options.max_memory_bytes < code.stats.peak_memory_bytes
                    || options.fuel < code.stats.fuel_used
                    || u64::from(budget) < code.stats.fuel_used
                {
                    return None;
                }
                let regs = code.eval(state.iter().chain(args))?;
                let mut output = code
                    .out
                    .iter()
                    .map(|register| register.kind.value(regs[register.index]));
                let reply = self.has_reply.then(|| output.next()).flatten();
                for (slot, value) in state.iter_mut().zip(output) {
                    *slot = value;
                }
                Some((reply, code.stats))
            }
            Code::ControlFlow(executable) => {
                let parameters: Vec<_> = state.iter().chain(args).cloned().collect();
                let mut frame = owned_async::Frame::with_executable(
                    Arc::clone(image),
                    Arc::clone(executable),
                    &parameters,
                    options.clone(),
                )
                .ok()?;
                let owned_async::Poll::Complete(Some(Value::Record(mut output))) =
                    frame.poll(budget.min(INLINE_FUEL))
                else {
                    return None;
                };
                let fields = state.len() + usize::from(self.has_reply);
                if output.len() != fields.max(1) {
                    return None;
                }
                output.truncate(fields);
                let mut output = output.into_iter();
                let reply = self.has_reply.then(|| output.next()).flatten();
                for (slot, value) in state.iter_mut().zip(output) {
                    *slot = value;
                }
                Some((
                    reply,
                    crate::eval::Stats {
                        backend: "actor-scalar-leaf",
                        ..frame.statistics()
                    },
                ))
            }
        }
    }

    pub(super) fn eval_reply(
        &self,
        image: &Arc<CodeImage>,
        state: &mut [Value],
        args: &[Value],
        options: &owned_async::Options,
    ) -> Option<(Value, crate::eval::Stats)> {
        if !self.has_reply {
            return None;
        }
        let (reply, stats) = self.eval(image, state, args, INLINE_FUEL, options)?;
        Some((reply?, stats))
    }

    pub(super) fn run(
        &self,
        image: &Arc<CodeImage>,
        hot: &mut HotState,
        args: &[Value],
        budget: u32,
        options: &owned_async::Options,
    ) -> Option<crate::eval::Stats> {
        if self.has_reply || options.cancel.is_some() || options.deadline.is_some() {
            return None;
        }
        let (_, stats) = self.eval(image, &mut hot.values, args, budget, options)?;
        hot.dirty = true;
        Some(stats)
    }
}

impl StraightLine {
    fn prepare(
        executable: &Arc<owned_async::Executable>,
        function: &Function,
        state_len: usize,
        has_reply: bool,
    ) -> Option<Self> {
        let [block] = function.blocks.as_slice() else {
            return None;
        };
        if function.kinds.len() > MAX_REGISTERS || block.operations.len() > MAX_OPERATIONS {
            return None;
        }
        let (Op::Record { dest, fields }, prefix) = block.operations.split_last()? else {
            return None;
        };
        let fields_len = state_len + usize::from(has_reply);
        if block.exit != Some(Exit::Return(*dest))
            || fields.len() != fields_len.max(1)
            || function
                .kinds
                .iter()
                .enumerate()
                .any(|(index, kind)| index != dest.0 && Kind::from_shape(kind).is_none())
        {
            return None;
        }
        let register = |index: usize| {
            Some(Register {
                index,
                kind: Kind::from_shape(function.kinds.get(index)?)?,
            })
        };
        let args = function
            .parameters
            .iter()
            .map(|reg| register(reg.0))
            .collect::<Option<Box<[_]>>>()?;
        let out = fields
            .iter()
            .map(|reg| register(reg.0))
            .collect::<Option<Box<[_]>>>()?;
        let steps = prefix
            .iter()
            .map(|op| {
                Some(match op {
                    Op::Binary {
                        dest,
                        op,
                        left,
                        right,
                    } => match (register(left.0)?.kind, op) {
                        (Kind::Unsigned, Binary::Add) => Step::Add(dest.0, left.0, right.0),
                        (Kind::Unsigned, Binary::Subtract) => Step::Sub(dest.0, left.0, right.0),
                        (Kind::Unsigned, Binary::Multiply) => Step::Mul(dest.0, left.0, right.0),
                        (kind, op) => Step::Binary(dest.0, kind, *op, left.0, right.0),
                    },
                    Op::Equal { dest, left, right } => Step::Equal(dest.0, left.0, right.0),
                    Op::Unary {
                        dest,
                        op: Unary::Neg,
                        value,
                    } => Step::Neg(dest.0, value.0),
                    Op::Unary {
                        dest,
                        op: Unary::Not,
                        value,
                    } => Step::Not(dest.0, value.0),
                    Op::Unary {
                        dest,
                        op: Unary::BitNot,
                        value,
                    } => Step::BitNot(dest.0, value.0),
                    Op::Clone { dest, source } => Step::Copy(dest.0, source.0),
                    Op::Const { dest, value } => {
                        Step::Const(dest.0, register(dest.0)?.kind.bits(value)?)
                    }
                    _ => return None,
                })
            })
            .collect::<Option<Box<[_]>>>()?;
        let mut code = Self {
            args,
            out,
            steps,
            stats: Default::default(),
        };

        // This path has fixed control flow and scalar storage widths. Calibrate
        // its accounting with the ordinary frame before accepting the shortcut.
        let parameters: Vec<_> = code.args.iter().map(|reg| reg.kind.value(0)).collect();
        let mut frame = owned_async::Frame::with_executable(
            Arc::new(CodeImage::new(0, [0; 32], 0, ())),
            Arc::clone(executable),
            &parameters,
            Default::default(),
        )
        .ok()?;
        let owned_async::Poll::Complete(Some(Value::Record(expected))) = frame.poll(512) else {
            return None;
        };
        let regs = code.eval(&parameters)?;
        let actual = code.out.iter().map(|reg| reg.kind.value(regs[reg.index]));
        if !expected.into_iter().eq(actual) {
            return None;
        }
        let backend = if code
            .args
            .iter()
            .chain(&code.out)
            .all(|reg| reg.kind == Kind::Unsigned)
        {
            "actor-u64-leaf"
        } else {
            "actor-scalar-leaf"
        };
        code.stats = crate::eval::Stats {
            backend,
            jit_frames: "",
            ..frame.statistics()
        };
        Some(code)
    }

    fn eval<'a>(
        &self,
        inputs: impl IntoIterator<Item = &'a Value>,
    ) -> Option<[u64; MAX_REGISTERS]> {
        let mut registers = [0; MAX_REGISTERS];
        let mut inputs = inputs.into_iter();
        for reg in &self.args {
            registers[reg.index] = reg.kind.bits(inputs.next()?)?;
        }
        if inputs.next().is_some() {
            return None;
        }

        for step in &self.steps {
            match *step {
                Step::Add(dest, a, b) => {
                    registers[dest] = registers[a].checked_add(registers[b])?
                }
                Step::Sub(dest, a, b) => {
                    registers[dest] = registers[a].checked_sub(registers[b])?
                }
                Step::Mul(dest, a, b) => {
                    registers[dest] = registers[a].checked_mul(registers[b])?
                }
                Step::Binary(dest, kind, op, a, b) => {
                    let (a, b) = (registers[a], registers[b]);
                    registers[dest] = match kind {
                        Kind::Signed => crate::checked_integer_binary!(
                            op,
                            a as i64,
                            b as i64,
                            |n| n as u64,
                            u64::from
                        ),
                        Kind::Unsigned => {
                            crate::checked_integer_binary!(op, a, b, |n| n, u64::from)
                        }
                        Kind::Bool if op == Binary::NotEqual => Some(u64::from(a != b)),
                        Kind::Bool => None,
                    }?;
                }
                Step::Equal(dest, a, b) => {
                    registers[dest] = u64::from(registers[a] == registers[b])
                }
                Step::Neg(dest, source) => {
                    registers[dest] = (registers[source] as i64).checked_neg()? as u64
                }
                Step::Not(dest, source) => registers[dest] = u64::from(registers[source] == 0),
                Step::BitNot(dest, source) => registers[dest] = !registers[source],
                Step::Copy(dest, source) => registers[dest] = registers[source],
                Step::Const(dest, value) => registers[dest] = value,
            }
        }
        Some(registers)
    }
}
