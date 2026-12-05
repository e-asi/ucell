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
            prepaid: false,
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
                Stop::Await => return Err(Error::Runtime(Fault::InvalidPlan("inline await outside async frame".into()))),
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
        if runner.prepaid && runner.frames.len() == 1 {
            if let Some(reg) = reply {
                let shape = &frame.prepared.function.kinds[reg.0];
                if !fixed_scalar(shape) && *shape != ValueShape::Atom {
                    let work = frame.get(reg)?.work;
                    runner.charge(work)?;
                }
            }
        }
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
    fn before(&mut self, op: Option<&Op>, reduction: Option<crate::jit_fuel::Reduction>) -> Result<u32, Fault> {
        // A Shell root also takes snapshots of its retained bindings.
        let reduction = reduction.filter(|_| self.runner.session.is_none() || self.runner.frames.len() > 1);
        self.runner.prepaid = reduction.is_some_and(|r| r.extra == crate::jit_fuel::ExtraCost::None);
        if let Some(cost) = reduction.map(|r| r.base).filter(|&c| c != 0) {
            self.runner.charge(cost).map_err(as_fault)?;
        }
        self.before_step(op).map_err(as_fault)?;
        Ok(0)
    }
    fn after(&mut self) -> Result<(), Fault> {
        self.after_step().map_err(as_fault)
    }
    fn call(&mut self, _name: &str, args: &[Reg], dest: Option<Reg>, _budget: u32) -> Result<Option<u32>, Fault> {
        let frame = self.runner.frames.last().unwrap();
        let cursor = frame.machine.cursor;
        let target =
            frame.prepared.calls[cursor.block][cursor.next_op].expect("verified call target");
        self.runner.call(target, args, dest).map_err(as_fault)?;
        Ok(None)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn branching_subtrees_preserve_depth_limits_and_exact_reductions() {
        let source = "fn fork(n:u64)->u64 {
            if n<2 -> begin return n; end end return fork(n-1)+fork(n-2); }";
        let program = Program::new(nested::lower(&celc_parser::parse(source).unwrap()).unwrap()).unwrap();
        for (n, answer) in [(0, 0), (2, 1), (9, 34), (17, 1597)] {
            let args = [Value::U64(n)];
            let ok = program.run("fork", &args, Options::default());
            assert_eq!(ok.reply, Some(Value::U64(answer)));
            assert_eq!(ok.stats.jit_frames, "native-stack");
            // At these depths the recursion peak exceeds host argument staging.
            if n >= 9 {
                let peak = ok.stats.peak_memory_bytes;
                for (limit, error) in [(peak, None), (peak - 1, Some(Error::MemoryExceeded))] {
                    let run = program.run("fork", &args, Options { max_memory_bytes: limit, ..Default::default() });
                    assert_eq!(run.error, error, "n={n}, memory={limit}");
                }
            }
            let exact = ok.stats.fuel_used;
            for (depth, fuel) in [(1, exact), (n.max(1) as usize, exact),
                                  (30, exact), (30, exact - 1), (30, exact / 2)] {
                let opts = Options { max_depth: depth, fuel, ..Default::default() };
                let a = program.run("fork", &args, opts.clone());
                let b = program.run_resumable("fork", &args, opts);
                assert_eq!((a.reply, a.error, a.stats.fuel_used), (b.reply, b.error, b.stats.fuel_used),
                           "n={n}, depth={depth}, fuel={fuel}");
            }
        }
    }

    #[test]
    fn reverse_scan_preserves_bounds_comparison_and_fuel_across_refills() {
        let source = "fn scan(xs:Vec<i64>,p:u64,key:i64)->u64 {
               while p>0 andalso xs[p-1]>=key {p-=1;} return p;}
            fn control(xs:Vec<i64>,p:u64,key:i64)->u64 {
               while p>0 andalso key<=xs[p-1] {p-=1;} return p;}";
        let program = Program::new(nested::lower(&celc_parser::parse(source).unwrap()).unwrap()).unwrap();
        let n = 20_000;
        let xs = Value::Vector { elements: (0..n).map(|i| Value::I64(i as i64 - 10_000)).collect(), capacity: n };
        for (pos, key, expected) in [(0,-12,Some(0)), (100,-9_909,Some(91)),
                                     (20_000,-10_001,Some(0)), (20_001,0,None)] {
            let args = [xs.clone(), Value::U64(pos), Value::I64(key)];
            let control = program.run("control", &args, Options::default());
            assert_eq!(control.reply, expected.map(Value::U64));
            assert_eq!(control.error.is_none(), expected.is_some());
            let exact = control.stats.fuel_used;
            for fuel in [exact.saturating_sub(1), exact, exact + 4096] {
                let opts = Options { fuel, ..Default::default() };
                let a = program.run("scan", &args, opts.clone());
                let b = program.run("control", &args, opts);
                assert_eq!(a.stats.jit_frames, "native-stack");
                assert_eq!((a.reply,a.error,a.stats.fuel_used,a.stats.peak_memory_bytes),
                           (b.reply,b.error,b.stats.fuel_used,b.stats.peak_memory_bytes), "pos={pos}, fuel={fuel}");
            }
        }
    }

    #[test]
    fn ordinary_fuel_matches_for_real_heap_and_native_frames() {
        let source = "fn sum(n:u64)->u64 { if n==0 -> begin return 0; end end return n+sum(n-1); }
            fn loop_sum(n:u64)->u64 {i:u64=0; a:u64=0; while i<n { a+=i; i+=1; } return a;}";
        let program = Program::new(nested::lower(&celc_parser::parse(source).unwrap()).unwrap()).unwrap();
        for name in ["sum", "loop_sum"] {
            program.prepare_jit(name).unwrap();
            let args = [Value::U64(64)];
            let opts = Options { max_depth: 1_000_000, ..Default::default() };
            let native = program.run(name, &args, opts.clone());
            let heap = program.run_resumable(name, &args, opts.clone());
            assert_eq!((native.stats.jit_frames, heap.stats.jit_frames), ("native-stack", "resumable"));
            assert_eq!(native.error, None);
            assert_eq!(native.reply, heap.reply);
            assert_eq!(native.stats.fuel_used, heap.stats.fuel_used);
            let exact = native.stats.fuel_used;
            if name == "sum" { assert_eq!(exact, 4 + 65); }
            for fuel in [0, 1, exact-1, exact] {
                let options = Options { fuel, ..opts.clone() };
                let a = program.run(name, &args, options.clone());
                let b = program.run_resumable(name, &args, options);
                assert_eq!((a.reply, &a.error,a.stats.fuel_used),(b.reply,&b.error,b.stats.fuel_used));
                assert_eq!(a.error,(fuel<exact).then_some(Error::FuelExceeded));
            }
        }
    }

    #[test]
    fn loops_only_share_a_reduction_with_an_unconditional_guest_call() {
        let source = r#"
            fn step(i:u64)->u64 { return i+1; }
            fn covered(n:u64)->u64 { i:u64=0; while i<n { i=step(i); } return i; }
            fn optional(n:u64,call:bool)->u64 {
                i:u64=0; while i<n {
                    if call -> begin i=step(i); end; _ -> begin i+=1; end end
                } return i;
            }
        "#;
        let program = Program::new(nested::lower(&celc_parser::parse(source).unwrap()).unwrap()).unwrap();
        for (entry, flag, reductions) in [("covered", None, 1), ("optional", Some(false), 1),
                                         ("optional", Some(true), 2)] {
            let run = |n, fuel, resumable| {
                let mut args = vec![Value::U64(n)];
                args.extend(flag.map(Value::Bool));
                let options = Options { fuel, ..Options::default() };
                if resumable { program.run_resumable(entry, &args, options) }
                else { program.run(entry, &args, options) }
            };
            for resumable in [false, true] {
                let base = run(0, 100, resumable);
                assert_eq!(base.error, None);
                let n = 37;
                let exact = base.stats.fuel_used + n * reductions;
                let ok = run(n, exact, resumable);
                assert_eq!(ok.reply, Some(Value::U64(n)), "{entry}/{flag:?}: {:?}", ok.error);
                assert_eq!(ok.stats.fuel_used, exact);
                assert_eq!(ok.stats.jit_frames, if resumable { "resumable" } else { "native-stack" });
                assert_eq!(run(n, exact-1, resumable).error, Some(Error::FuelExceeded));
            }
        }
    }

    #[test]
    fn value_calls_and_host_aggregate_results_pay_for_the_actual_input() {
        let source = "fn hex(b:Binary)->String {return std::binary::hex_encode(b);}
             fn size(b:Binary)->u64 {return len(b);}
             fn echo(xs:Vec<u64>)->Vec<u64> {return xs;}
             fn pass(xs:Vec<u64>)->Vec<u64> {return echo(xs);}";
        let program = Program::new(nested::lower(&celc_parser::parse(source).unwrap()).unwrap()).unwrap();
        for n in [0, 257] {
            for (name, arg) in [("hex", Value::Bytes(vec![3; n].into())), ("size", Value::Bytes(vec![3; n].into())),
                ("echo", Value::Vector{elements:vec![Value::U64(2);n].into(),capacity:n}),
                ("pass", Value::Vector{elements:vec![Value::U64(2);n].into(),capacity:n})] {
                let args = [arg];
                let native = program.run(name, &args, Options::default());
                assert_eq!(native.error,None,"{name}");
                let exact = native.stats.fuel_used;
                if name == "pass" {
                    // Calling echo adds one function entry even for large Vecs.
                    let direct = program.run("echo", &args, Options::default());
                    assert_eq!(exact, direct.stats.fuel_used + 1);
                }
                for fuel in [exact, exact-1] {
                    let options = Options {fuel, ..Default::default()};
                    let a = program.run(name,&args,options.clone());
                    let b = program.run_resumable(name,&args,options);
                    assert_eq!((a.reply,&a.error,a.stats.fuel_used),(b.reply,&b.error,b.stats.fuel_used),"{name}/{n}");
                }
            }
        }
    }

    #[test]
    fn collection_work_does_not_change_the_price_of_an_ordinary_call() {
        let source = "fn sum(n:u64)->u64 {if n==0 -> begin return 0; end end return n+sum(n-1);}
            fn mixed(n:u64)->u64 {xs:Vec<u64>=vec_new();vec_push(xs,7);return len(xs)+sum(n);}";
        let program = Program::new(nested::lower(&celc_parser::parse(source).unwrap()).unwrap()).unwrap();
        for name in ["sum", "mixed"] { program.prepare_jit(name).unwrap(); }
        let delta = |name: &str, heap: bool| {
            let run = |n| {
                let args = [Value::U64(n)];
                let out = if heap { program.run_resumable(name, &args, Options::default()) }
                    else { program.run(name, &args, Options::default()) };
                assert_eq!(out.error, None);
                assert_eq!(out.reply, Some(Value::U64(n*(n+1)/2 + u64::from(name=="mixed"))));
                out.stats.fuel_used
            };
            run(64) - run(0)
        };
        let expected = delta("sum", false);
        for heap in [true, false] { assert_eq!(delta("mixed", heap), expected); }
    }
}
