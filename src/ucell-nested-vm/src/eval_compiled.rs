//! Host for ordinary, metered Cranelift frames and Shell root-return snapshots.
use super::*;
use crate::resumable_jit::{Body, Host, Stop};
use crate::Completed;

impl Program {
    pub(super) fn prepare_resumable(&self, entry: &str) -> Result<(), Error> {
        let &root = self
            .function_ids
            .get(entry)
            .ok_or_else(|| Error::InvalidPlan(format!("unknown entry {entry}")))?;
        self.functions[root]
            .compiled_graph
            .get_or_init(|| {
                let mut seen = vec![false; self.functions.len()];
                let mut pending = vec![root];
                seen[root] = true;
                while let Some(id) = pending.pop() {
                    let function = &self.functions[id];
                    function
                        .compiled
                        .get_or_init(|| {
                            Body::compile_with_plan(&function.function, function.vectors.as_deref())
                        })
                        .as_ref()
                        .map_err(|message| {
                            Error::InvalidPlan(format!(
                                "Cranelift compilation of {} failed: {message}",
                                function.function.name
                            ))
                        })?;
                    for target in function
                        .calls
                        .iter()
                        .flat_map(|block| block.iter().flatten())
                    {
                        if let CallTarget::Function(id) = target {
                            if !std::mem::replace(&mut seen[*id], true) {
                                pending.push(*id);
                            }
                        }
                    }
                }
                Ok(())
            })
            .clone()
    }

    pub(super) fn run_resumable(
        &self,
        entry: &str,
        parameters: &[Value],
        options: Options,
    ) -> Outcome {
        let mut runner = Runner {
            program: self,
            session: None,
            remaining: options.fuel,
            options,
            frames: Vec::new(),
            pending: 0,
            checks: CONTROL_INTERVAL,
            live_bytes: 0,
            retained: Vec::new(),
            retained_bytes: 0,
            output: Vec::new(),
            stats: Stats {
                backend: "cranelift-jit",
                jit_frames: "resumable",
                ..Stats::default()
            },
            spare: FrameBuffers::default(),
        };
        let result = self
            .prepare_resumable(entry)
            .and_then(|()| runner.execute_compiled(entry, parameters));
        let settled = runner.settle_fuel();
        let (reply, error) = match result.and_then(|reply| settled.map(|()| reply)) {
            Ok(reply) => (reply, None),
            Err(error) => (None, Some(error)),
        };
        Outcome {
            reply,
            output: runner.output,
            stats: runner.stats,
            error,
        }
    }
}

impl Runner<'_> {
    pub(super) fn execute_compiled(
        &mut self,
        entry: &str,
        parameters: &[Value],
    ) -> Result<Option<Value>, Error> {
        self.start(entry, parameters, false)?;
        let mut host = CompiledHost {
            runner: self,
            pending: None,
        };
        loop {
            let frame = host
                .runner
                .frames
                .last()
                .ok_or_else(|| Error::InvalidPlan("missing JIT frame".into()))?;
            let body = frame
                .prepared
                .compiled
                .get()
                .and_then(|result| result.as_ref().ok())
                .ok_or_else(|| {
                    Error::InvalidPlan(format!(
                        "missing compiled body for {}",
                        frame.prepared.function.name
                    ))
                })?;
            let mut budget = u32::MAX;
            match body.run(&mut host, &mut budget)? {
                Stop::Switched | Stop::Yielded => continue,
                Stop::Complete(result) => {
                    host.runner.control()?;
                    return Ok(result.reply);
                }
            }
        }
    }
}

struct CompiledHost<'r, 'p> {
    runner: &'r mut Runner<'p>,
    // The native body advances its cursor before the post-operation accounting.
    pending: Option<(Cursor, Option<Reg>)>,
}

impl CompiledHost<'_, '_> {
    fn before_step(&mut self, op: Option<&Op>) -> Result<(), Error> {
        let runner = &mut *self.runner;
        runner.tick()?;
        let frame = runner.frames.last().unwrap();
        let cursor = frame.machine.cursor;
        let prepared = frame.prepared;
        let block = &prepared.function.blocks[cursor.block];
        let mut consumed = None;
        if let Some(op) = op {
            if matches!(op, Op::Call { .. } | Op::CallUnit { .. }) {
                // call() reserves the copies, output or callee frame before performing any work.
                return Ok(());
            }
            let moving = prepared.vectors.as_ref().is_some_and(|plan| {
                plan.moves_push_source(cursor.block, cursor.next_op)
                    || plan.moves_update_source(cursor.block, cursor.next_op)
            });
            consumed = moving.then(|| updated_source(op)).flatten();
            if let Some(source) = consumed {
                runner.preflight_update(op, source)?;
            } else {
                runner.preflight(runner.operation_inputs(op)?, runner.growth(op)?)?;
            }
        } else if !cursor.entered {
            if let Some(edge) = cursor
                .predecessor
                .and_then(|from| prepared.vectors.as_ref()?.phi_edge(cursor.block, from))
            {
                runner.preflight_vector_edge(edge)?;
            } else {
                let mut inputs = Metric::default();
                let mut count = 0;
                for op in &block.operations {
                    let Op::Phi { sources, .. } = op else {
                        break;
                    };
                    let source = sources
                        .iter()
                        .find(|(pred, _)| Some(pred.0) == cursor.predecessor)
                        .ok_or_else(|| Error::InvalidPlan("missing Phi predecessor".into()))?
                        .1;
                    let cost = frame.get(source)?;
                    inputs.bytes = add(inputs.bytes, cost.bytes)?;
                    inputs.work = work_add(inputs.work, cost.work)?;
                    count += 1;
                }
                runner.preflight(inputs, mul(count, size_of::<Value>())?)?;
            }
        } else {
            let input = match block.exit.as_ref() {
                Some(Exit::Branch { condition, .. }) => Some(*condition),
                Some(Exit::Return(_) | Exit::ReturnUnit) => return Ok(()),
                _ => None,
            };
            runner.preflight_exit(input, false, cursor.block)?;
        }
        runner.stats.steps = runner.stats.steps.saturating_add(1);
        self.pending = Some((cursor, consumed));
        Ok(())
    }

    fn after_step(&mut self) -> Result<(), Error> {
        let Some((cursor, consumed)) = self.pending.take() else {
            return Ok(());
        };
        let runner = &mut *self.runner;
        let frame = runner.frames.last_mut().unwrap();
        let prepared = frame.prepared;
        let block = &prepared.function.blocks[cursor.block];
        if cursor.entered {
            if let Some(op) = block.operations.get(cursor.next_op) {
                runner.settle(consumed, nested::defined_register_iter(op))?;
            }
            return Ok(());
        }
        // Phi moves and all destinations belong to one parallel assignment. Release
        // the old source metrics first, including a source redefined by another Phi.
        let before = frame.bytes;
        if let Some(edge) = cursor
            .predecessor
            .and_then(|from| prepared.vectors.as_ref()?.phi_edge(cursor.block, from))
        {
            for phi in &edge.assignments {
                if phi.source != phi.dest && matches!(phi.transfer, Transfer::Move) {
                    frame.release(phi.source);
                }
            }
        }
        frame.refresh(block.operations.iter().map_while(|op| match op {
            Op::Phi { dest, .. } => Some(*dest),
            _ => None,
        }))?;
        runner.live_bytes = add(runner.live_bytes - before, frame.bytes)?;
        runner.memory(0)
    }

    fn complete_frame(&mut self, reply: Option<Reg>) -> Result<Option<Completed>, Error> {
        let runner = &mut *self.runner;
        let frame = runner.frames.last().unwrap();
        runner.preflight_exit(reply, true, frame.machine.cursor.block)?;
        runner.stats.steps = runner.stats.steps.saturating_add(1);
        let reply = reply
            .map(|reg| runner.frames.last_mut().unwrap().machine.take_return(reg))
            .transpose()?;
        Ok(runner.finish(reply)?.map(|reply| Completed {
            reply,
            state: Vec::new(),
        }))
    }
}

fn as_fault(error: Error) -> Fault {
    match error {
        Error::Runtime(fault) => fault,
        Error::InvalidPlan(message) => Fault::InvalidPlan(message),
        Error::InvalidValue(message) => Fault::InvalidValue(message),
        Error::FuelExceeded => Fault::FuelExceeded,
        Error::DepthExceeded => Fault::DepthExceeded,
        Error::MemoryExceeded => Fault::MemoryExceeded,
        Error::OutputExceeded => Fault::OutputExceeded,
        Error::Cancelled => Fault::Cancelled,
        Error::DeadlineExceeded => Fault::DeadlineExceeded,
        Error::ShutdownTimeout => Fault::InvalidPlan(error.to_string()),
    }
}

impl Host for CompiledHost<'_, '_> {
    fn machine(&mut self) -> &mut Machine {
        &mut self.runner.frames.last_mut().unwrap().machine
    }
    fn before(&mut self, op: Option<&Op>) -> Result<(), Fault> {
        self.before_step(op).map_err(as_fault)
    }
    fn after(&mut self) -> Result<(), Fault> {
        self.after_step().map_err(as_fault)
    }
    fn call(&mut self, _name: &str, args: &[Reg], dest: Option<Reg>) -> Result<(), Fault> {
        let frame = self.runner.frames.last().unwrap();
        let cursor = frame.machine.cursor;
        let target =
            frame.prepared.calls[cursor.block][cursor.next_op].expect("verified call target");
        self.runner.call(target, args, dest).map_err(as_fault)
    }
    fn returning(
        &mut self,
        reply: Option<Reg>,
        captures: Option<&[Reg]>,
    ) -> Result<Option<Completed>, Fault> {
        if captures.is_some() {
            return Err(Fault::InvalidPlan(
                "Actor capture in ordinary JIT function".into(),
            ));
        }
        self.complete_frame(reply).map_err(as_fault)
    }
}
