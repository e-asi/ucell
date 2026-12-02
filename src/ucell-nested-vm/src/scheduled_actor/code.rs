//! File access, verification and dynamic calls run on one lazy worker per VM.
use super::{Effect, Service, WaitError};
use crate::{owned_async::Options, Fault};
use std::{
    sync::{
        mpsc::{self, SyncSender},
        Mutex,
    },
    thread,
    time::Duration,
};
use ucellc_mir::sum_layout::Value;
type Handler = Box<dyn FnMut(&str, &[Value], Options) -> Result<Value, String> + Send>;
#[derive(Default)]
struct State {
    handler: Option<Handler>,
    sender: Option<SyncSender<Effect>>,
    closed: bool,
}
#[derive(Default)]
pub(super) struct Driver(Mutex<State>);
impl Service {
    pub fn set_code_handler(
        &self,
        handler: impl FnMut(&str, &[Value], Options) -> Result<Value, String> + Send + 'static,
    ) {
        let mut state = crate::lock(&self.owner.env.code.0);
        if !state.closed && state.sender.is_none() {
            state.handler = Some(Box::new(handler));
        }
    }
}
impl Driver {
    pub(super) fn close(&self) {
        let mut state = crate::lock(&self.0);
        state.closed = true;
        state.handler.take();
        state.sender.take();
    }
    pub(super) fn submit(&self, effect: Effect) -> Result<(), Fault> {
        let mut state = crate::lock(&self.0);
        if state.closed {
            return Err(Fault::Cancelled);
        }
        if state.sender.is_none() {
            let mut handler = state
                .handler
                .take()
                .ok_or_else(|| Fault::InvalidValue("module loader unavailable".into()))?;
            let (tx, rx) = mpsc::sync_channel::<Effect>(64);
            thread::Builder::new()
                .name("ucell-code".into())
                .spawn(move || {
                    for mut effect in rx {
                        if !effect.begin_submission() {
                            continue;
                        }
                        let mut options = effect.execution_options();
                        options.deadline = effect.deadline();
                        let req = effect.request();
                        let value = match handler(&req.callee, &req.arguments, options) {
                            Ok(v) => Value::Ok(Box::new(v)),
                            Err(message) => Value::Err(Box::new(Value::Text(message))),
                        };
                        let mut reply = match effect.encode_result(Some(value)) {
                            Ok(reply) => reply,
                            Err((fault, effect, _)) => {
                                effect.fail(fault);
                                continue;
                            }
                        };
                        while let Err((WaitError::BufferFull, pending)) = reply.try_deliver() {
                            reply = pending;
                            thread::sleep(Duration::from_millis(1));
                        }
                    }
                })
                .map_err(|e| Fault::InvalidValue(e.to_string()))?;
            state.sender = Some(tx);
        }
        state
            .sender
            .as_ref()
            .unwrap()
            .try_send(effect)
            .map_err(|_| Fault::InvalidValue("module loader queue unavailable".into()))
    }
}
