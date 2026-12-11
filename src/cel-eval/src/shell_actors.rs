//! The Shell keeps one inbox owner even as each submission installs a new
//! stateless entry plan. Worker actors and pending replies use the same service.
use std::sync::{Arc, atomic::Ordering, mpsc::RecvTimeoutError};
use std::time::{Duration, Instant};
use cel_nested_vm::{eval::Error, owned_async, scheduled_actor::{Config, ScheduledActor, Service}};
use cel_runtime::Vm;
use celc_mir::sum_layout::{Value, ValueShape};
use crate::{Diagnostic, Options, Outcome, Result, asynchronous::{self, Prepared}};

pub(super) struct Runtime {
    vm: Vm,
    service: Service,
    entry: Arc<ScheduledActor>,
    _observer:crate::observer::Registration,
}

fn runtime_error(message: impl Into<String>) -> Vec<Diagnostic> {
    vec![Diagnostic::new("shell", "E_SHELL_ACTOR", message)]
}

fn frame_options(options: &Options, deadline: Option<Instant>) -> owned_async::Options {
    owned_async::Options {
        deadline, cancel: None, max_depth: options.max_depth,
        max_memory_bytes: options.max_memory_bytes, max_output_bytes: options.max_output_bytes,
        ..Default::default()
    }
}

impl Runtime {
    fn new(prepared: &Prepared, options: &Options, schedulers: usize, max_actors: usize, io: Option<cel_nested_vm::std_io::Config>, attach:impl FnOnce(&Service)->crate::observer::Registration) -> Result<Self> {
        let vm = Vm::new(schedulers.max(1), 256).map_err(|error| runtime_error(format!("{error:?}")))?;
        let service = Service::attach_local(&vm, Config {
            max_actors: max_actors.max(1), frame: frame_options(options, None), ..Default::default()
        }, Arc::clone(prepared.catalog.as_ref().expect("Shell Actor catalog")), 64, io)
            .map_err(|error| runtime_error(format!("{error:?}")))?;
        let observer=attach(&service);
        let entry = service.spawn(Arc::clone(&prepared.plan), Arc::clone(&prepared.image), 1)
            .map_err(|error| runtime_error(format!("{error:?}")))?;
        Ok(Self { vm, service, entry, _observer:observer })
    }

    pub(super) fn install_catalog(&self, prepared: &Prepared, options: &Options, deadline: Instant) -> Result<()> {
        self.service.install_shell_catalog(Arc::clone(prepared.catalog.as_ref().expect("Shell Actor catalog")),
            options.max_output_bytes, deadline, options.cancel.clone()).map_err(|error| match error {
                cel_nested_vm::Fault::DeadlineExceeded => vec![Diagnostic::new("shell", "E_DEADLINE", "Shell Actor update timed out")],
                cel_nested_vm::Fault::Cancelled => vec![Diagnostic::new("shell", "E_CANCELLED", "Shell Actor update was cancelled")],
                error => runtime_error(format!("{error:?}")),
            })
    }

    pub(super) fn actor_types(&self) -> Vec<String> { self.service.shell_actor_types() }
    pub(super) fn observer_handle(&self) -> cel_nested_vm::scheduled_actor::observer::Handle { self.service.observer() }
    pub(super) fn align_member_ids(&self, program: &mut celc_parser::Program) { self.service.align_shell_member_ids(program); }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn run(runtime: &mut Option<Self>, prepared: &Prepared, parameters: Vec<Value>, options: Options, schedulers: usize, max_actors: usize, io: Option<cel_nested_vm::std_io::Config>, attach:impl FnOnce(&Service)->crate::observer::Registration) -> Result<Outcome> {
        let mut outcome = asynchronous::empty_outcome();
        let control = || {
            if options.cancel.as_ref().is_some_and(|flag| flag.load(Ordering::Acquire)) { Some(Error::Cancelled) }
            else if options.deadline.is_some_and(|deadline| Instant::now() >= deadline) { Some(Error::DeadlineExceeded) }
            else { None }
        };
        if let Some(error) = control() { outcome.error = Some(error); return Ok(outcome); }
        let runtime=match runtime{
            Some(existing)=>{
                let update=existing.install_catalog(prepared,&options,options.deadline.expect("Shell submission deadline"));
                if let Err(errors)=update{
                    if let Some(stopped)=control(){outcome.error=Some(stopped);return Ok(outcome);}
                    return Err(errors);
                }
                existing.entry.replace_shell_entry(Arc::clone(&prepared.plan),Arc::clone(&prepared.image))
                    .map_err(|error|runtime_error(format!("{error:?}")))?;
                existing
            }
            // The new service already owns this exact catalog and entry image.
            None=>runtime.insert(Self::new(prepared,&options,schedulers,max_actors,io,attach)?),
        };
        if let Some(stopped)=control(){outcome.error=Some(stopped);return Ok(outcome);}
        let mut frame = frame_options(&options, options.deadline);
        frame.shared = Some(Arc::new(owned_async::SharedBudget::new(options.max_output_bytes)));
        let call = runtime.entry.try_call_with_options(prepared.handler, parameters, frame)
            .map_err(|rejected| runtime_error(format!("{:?}", rejected.fault)))?;
        loop {
            if let Some(error) = control() { call.cancel(); outcome.error = Some(error); break; }
            let interval = Duration::from_millis(10);
            let timeout = options.deadline.map_or(interval, |deadline| deadline.saturating_duration_since(Instant::now()).min(interval));
            match call.receiver().recv_timeout(timeout) {
                Ok(Ok(wire)) => {
                    if let Some(shape) = &prepared.result {
                        match celc_actor::nested_contract::decode_typed(shape, &wire) {
                            Ok(value) => outcome.reply = Some(value),
                            Err(error) => outcome.error = Some(Error::InvalidValue(error.0)),
                        }
                    }
                    break;
                }
                Ok(Err(fault)) => { outcome.error = Some(fault.into()); break; }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => { outcome.error = Some(Error::Cancelled); break; }
            }
        }
        runtime.service.collect_report(call.report());
        if let Some(report) = runtime.service.take_shell_report() {
            outcome.output = report.output;
            outcome.stats = report.stats;
        }
        Ok(outcome)
    }

    pub(super) fn publish_bindings<'a>(&mut self, _values: impl IntoIterator<Item = (&'a ValueShape, &'a Value)>) {}
}

impl Drop for Runtime {
    fn drop(&mut self) { self.service.shutdown(); self.vm.shutdown(); }
}
