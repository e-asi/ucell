//! A straight-line scalar Handler can commit its already-typed state without
//! a general frame reset. Unsupported shapes, limits and arithmetic failures
//! fall back before mutating the state; the ordinary path provides the fault.
use super::*;
use celc_mir::{
    nested::{Binary, Exit, Op},
    sum_layout::ValueShape,
};
#[derive(Clone, Copy)]
enum Step {
    Add(usize, usize, usize),
    Sub(usize, usize, usize),
    Mul(usize, usize, usize),
    Copy(usize, usize),
    Const(usize, u64),
}
pub(super) struct Leaf {
    args: Box<[usize]>,
    steps: Box<[Step]>,
    out: Box<[usize]>,
    stats: crate::eval::Stats,
    has_reply: bool,
}
impl Leaf {
    pub(super) fn prepare(
        e: &Arc<owned_async::Executable>,
        h: &HandlerContract,
        c: &ActorTypeContract,
    ) -> Option<Self> {
        if h.output.as_ref().is_some_and(|shape| *shape != ValueShape::U64)
            || !(1..=4).contains(&c.state.len())
            || h.arguments
                .iter()
                .chain(&c.state)
                .any(|f| f.shape != ValueShape::U64)
            || !owned_async::Frame::is_single_segment_complete(e)
        {
            return None;
        }
        let f = &e.program().entry().segments()[0].function;
        let [b] = f.blocks.as_slice() else {
            return None;
        };
        if f.kinds.len() > 16
            || b.operations.len() > 8
            || f.parameters.len() != c.state.len() + h.arguments.len()
        {
            return None;
        }
        let (last, prefix) = b.operations.split_last()?;
        let Op::Record { dest, fields } = last else {
            return None;
        };
        if b.exit != Some(Exit::Return(*dest))
            || fields.len() != c.state.len() + usize::from(h.output.is_some())
            || f.kinds
                .iter()
                .enumerate()
                .any(|(i, k)| i != dest.0 && *k != ValueShape::U64)
        {
            return None;
        }
        if f.parameters.iter().chain(fields).any(|r| r == dest) {
            return None;
        }
        let mut steps = Vec::new();
        for op in prefix {
            steps.push(match op {
                Op::Binary {
                    dest,
                    op: Binary::Add,
                    left,
                    right,
                } => Step::Add(dest.0, left.0, right.0),
                Op::Binary {
                    dest,
                    op: Binary::Subtract,
                    left,
                    right,
                } => Step::Sub(dest.0, left.0, right.0),
                Op::Binary {
                    dest,
                    op: Binary::Multiply,
                    left,
                    right,
                } => Step::Mul(dest.0, left.0, right.0),
                Op::Clone { dest, source } => Step::Copy(dest.0, source.0),
                Op::Const {
                    dest,
                    value: Value::U64(v),
                } => Step::Const(dest.0, *v),
                _ => return None,
            })
        }
        let mut leaf = Self {
            args: f.parameters.iter().map(|r| r.0).collect(),
            steps: steps.into_boxed_slice(),
            out: fields.iter().map(|r| r.0).collect(),
            stats: Default::default(),
            has_reply: h.output.is_some(),
        };
        let p = vec![Value::U64(0); f.parameters.len()];
        let mut frame = owned_async::Frame::with_executable(
            Arc::new(CodeImage::new(0, [0; 32], 0, ())),
            Arc::clone(e),
            &p,
            Default::default(),
        )
        .ok()?;
        let owned_async::Poll::Complete(Some(Value::Record(result))) = frame.poll(512) else {
            return None;
        };
        let n = c.state.len();
        let actual = leaf.eval(&p[..n], &p[n..])?;
        if result.len() != n + usize::from(leaf.has_reply) || result.iter().zip(actual).any(|(v, x)| *v != Value::U64(x)) {
            return None;
        }
        leaf.stats = crate::eval::Stats {
            backend: "actor-u64-leaf",
            jit_frames: "",
            ..frame.statistics()
        };
        Some(leaf)
    }
    fn eval(&self, state: &[Value], args: &[Value]) -> Option<[u64; 5]> {
        if state.len() + usize::from(self.has_reply) != self.out.len() || state.len() + args.len() != self.args.len() {
            return None;
        }
        let mut regs = [0; 16];
        for (v, &i) in state.iter().chain(args).zip(&self.args) {
            let Value::U64(n) = v else { return None };
            regs[i] = *n;
        }
        for s in &self.steps {
            match *s {
                Step::Add(d, a, b) => regs[d] = regs[a].checked_add(regs[b])?,
                Step::Sub(d, a, b) => regs[d] = regs[a].checked_sub(regs[b])?,
                Step::Mul(d, a, b) => regs[d] = regs[a].checked_mul(regs[b])?,
                Step::Copy(d, a) => regs[d] = regs[a],
                Step::Const(d, v) => regs[d] = v,
            }
        }
        let mut out = [0; 5];
        for (x, &i) in out.iter_mut().zip(&self.out) {
            *x = regs[i]
        }
        Some(out)
    }
    pub(super) fn eval_reply(&self,state:&[Value],args:&[Value],opts:&owned_async::Options)
      ->Option<([u64;4],Value,crate::eval::Stats)> {
        if !self.has_reply || opts.shared.is_some() || opts.max_depth < self.stats.max_depth
            || opts.max_memory_bytes < self.stats.peak_memory_bytes || opts.fuel < self.stats.fuel_used
            || self.stats.fuel_used > 64 {
            return None;
        }
        let raw=self.eval(state,args)?;
        let mut next=[0;4];
        next[..state.len()].copy_from_slice(&raw[1..=state.len()]);
        Some((next,Value::U64(raw[0]),self.stats))
    }
    pub(super) fn run(
        &self,
        hot: &mut HotState,
        args: &[Value],
        budget: u32,
        opts: &owned_async::Options,
    ) -> Option<crate::eval::Stats> {
        if self.has_reply || opts.shared.is_some()
            || opts.cancel.is_some()
            || opts.deadline.is_some()
            || opts.max_depth < self.stats.max_depth
            || opts.max_memory_bytes < self.stats.peak_memory_bytes
            || opts.fuel < self.stats.fuel_used
            || u64::from(budget) < self.stats.fuel_used
        {
            return None;
        }
        for (v, n) in self
            .eval(&hot.values, args)?
            .into_iter()
            .zip(&mut hot.values)
        {
            *n = Value::U64(v);
        }
        hot.dirty = true;
        Some(self.stats)
    }
}
