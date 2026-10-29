//! Actor-driven stackless async execution. No scheduler worker waits for an
//! awaited operation: each resume is a short mailbox turn with a fixed budget.
//! This HOST runs the restricted ucell-async-vm plan; it is not the eventual
//! LLVM-generated native continuation ABI.
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{mpsc, Arc, Mutex, Weak};
use std::time::Duration;
use ucell_async_vm::{AwaitRequest, PlanMachine, RequestOutbox};
use ucell_code_lifetime::CodeImage;
use ucell_lifecycle::{ImagePin,RetainReason};
use ucell_coro::{Continuation, Event, Frame, ResumeError, Step};
use ucell_abi::ActorHandle;
use ucell_native_async::{NativeMachine,NativeOutbox};
use ucell_runtime::{ActorDecision, ActorRef, Runtime, RuntimeError, SendError};
use ucell_timer::{TimerId,TimerService,TimerError};
use ucell_schema::Value;
use ucellc_continuation::ContinuationPlan;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostError {
    InvalidBudget,
    InvalidCapacity,
    InvalidPinReason,
    Plan(String),
    Runtime(RuntimeError),
    MailboxFull,
    ActorClosed,
    RuntimeStopped,
    Frame(ResumeError),
    Step(String),
    MissingOutbox,
    OutboxMismatch,
    EffectPanicked,
    CompletionDisconnected,
    CompletionTimeout,
}
impl From<RuntimeError> for HostError {
    fn from(e: RuntimeError) -> Self { Self::Runtime(e) }
}
fn admission<E>(error: SendError<E>) -> HostError {
    match error {
        SendError::Full(_) => HostError::MailboxFull,
        SendError::Closed(_) => HostError::ActorClosed,
        SendError::RuntimeStopped(_) => HostError::RuntimeStopped,
    }
}
enum Command {
    Begin,
    Continue,
    Reply { request_id: u64, bytes: Vec<u8> },
    Timeout { request_id: u64 },
    Cancel,
}
/// A responder may be retained by an independent I/O executor. It only
/// enqueues mailbox messages; it never runs user code inline.
#[derive(Clone)]
pub struct ReplyPort {
    address: Arc<ActorRef<Command>>,
}
impl ReplyPort {
    pub fn reply(&self, request_id: u64, bytes: Vec<u8>) -> Result<(), HostError> {
        self.address.try_send(Command::Reply { request_id, bytes }).map_err(admission)
    }
    pub fn timeout(&self, request_id: u64) -> Result<(), HostError> {
        self.address.try_send(Command::Timeout { request_id }).map_err(admission)
    }
    pub fn cancel(&self) -> Result<(), HostError> {
        self.address.try_send(Command::Cancel).map_err(admission)
    }
    /// Route an await timeout through the shared bounded timer service.
    /// The resulting TimerId should be cancelled after a successful reply,
    /// but a late timeout is also checked against the Frame's request ID.
    pub fn schedule_timeout(
        &self,timers:&TimerService,request_id:u64,delay:Duration
    )->Result<TimerId,TimerError>{
        let responder=self.clone();
        timers.schedule(delay,move||{
            let _=responder.timeout(request_id);
        })
    }
}
pub struct AsyncSession {
    responder: ReplyPort,
    completed: mpsc::Receiver<Result<Vec<u8>, HostError>>,
}
impl AsyncSession {
    pub fn responder(&self) -> ReplyPort { self.responder.clone() }
    pub fn cancel(&self) -> Result<(), HostError> { self.responder.cancel() }
    pub fn recv_timeout(&self, timeout: Duration) -> Result<Vec<u8>, HostError> {
        match self.completed.recv_timeout(timeout) {
            Ok(result) => result,
            Err(mpsc::RecvTimeoutError::Timeout) => Err(HostError::CompletionTimeout),
            Err(mpsc::RecvTimeoutError::Disconnected) => Err(HostError::CompletionDisconnected),
        }
    }
}
fn wake_self(
    self_address: &Arc<Mutex<Weak<ActorRef<Command>>>>,
    command: Command,
) -> Result<(), HostError> {
    let address = self_address.lock()
        .unwrap_or_else(|p| p.into_inner()).upgrade()
        .ok_or(HostError::ActorClosed)?;
    address.try_send(command).map_err(admission)
}
#[derive(Clone,Copy)]
enum StartMode{New,Waiting(u64),Yielded}
trait EffectDrain:Send+'static {
    fn take(&self)->Option<AwaitRequest>;
}
impl EffectDrain for RequestOutbox {
    fn take(&self)->Option<AwaitRequest>{RequestOutbox::take(self)}
}
impl EffectDrain for NativeOutbox {
    fn take(&self)->Option<AwaitRequest>{NativeOutbox::take(self)}
}
/// Start an optional trusted-native GuestAsyncV1 continuation under
/// a classified CodeImage pin. The native Guest must implement the
/// pure, serialized resume-frame contract.
pub fn spawn_native_pinned<F>(
    runtime:&Runtime,pin:ImagePin,actor:ActorHandle,type_id:u128,
    initial_frame:Vec<u8>,mailbox_capacity:usize,reductions_per_turn:u32,effect:F,
)->Result<AsyncSession,HostError>
where F:Fn(AwaitRequest,ReplyPort)+Send+'static,
{
    if pin.reason()!=RetainReason::Continuation{
        return Err(HostError::InvalidPinReason);
    }
    let code=Arc::clone(pin.code());
    let (machine,outbox)=NativeMachine::new(Arc::clone(&code),actor,type_id,initial_frame)
        .map_err(HostError::Plan)?;
    spawn_inner_mode(runtime,code,Some(pin),machine,outbox,
        mailbox_capacity,reductions_per_turn,StartMode::New,effect)
}
pub fn spawn_native<F>(
    runtime:&Runtime,code:Arc<CodeImage>,actor:ActorHandle,type_id:u128,
    initial_frame:Vec<u8>,mailbox_capacity:usize,reductions_per_turn:u32,effect:F,
)->Result<AsyncSession,HostError>
where F:Fn(AwaitRequest,ReplyPort)+Send+'static,
{
    let (machine,outbox)=NativeMachine::new(Arc::clone(&code),actor,type_id,initial_frame)
        .map_err(HostError::Plan)?;
    spawn_inner_mode(runtime,code,None,machine,outbox,
        mailbox_capacity,reductions_per_turn,StartMode::New,effect)
}
/// Start a continuation with explicit typed CodeImage residency. A Caller
/// must obtain the RetainReason::Continuation pin before publishing work.
pub fn spawn_pinned<F>(
    runtime: &Runtime,
    pin: ImagePin,
    plan: Arc<ContinuationPlan>,
    instance: u32,
    arguments: Vec<Value>,
    mailbox_capacity: usize,
    reductions_per_turn: u32,
    effect: F,
) -> Result<AsyncSession, HostError>
where F: Fn(AwaitRequest, ReplyPort) + Send + 'static,
{
    if pin.reason()!=RetainReason::Continuation{
        return Err(HostError::InvalidPinReason);
    }
    let code = Arc::clone(pin.code());
    let (machine,outbox)=PlanMachine::new(plan,instance,arguments)
        .map_err(HostError::Plan)?;
    spawn_inner_mode(runtime, code, Some(pin), machine, outbox,
        mailbox_capacity, reductions_per_turn,StartMode::New, effect)
}
/// Starts with a strong CodeImage Arc but no classified residency pin.
pub fn spawn<F>(
    runtime: &Runtime,
    code: Arc<CodeImage>,
    plan: Arc<ContinuationPlan>,
    instance: u32,
    arguments: Vec<Value>,
    mailbox_capacity: usize,
    reductions_per_turn: u32,
    effect: F,
) -> Result<AsyncSession, HostError>
where F: Fn(AwaitRequest, ReplyPort) + Send + 'static,
{
    let (machine,outbox)=PlanMachine::new(plan,instance,arguments)
        .map_err(HostError::Plan)?;
    spawn_inner_mode(runtime, code, None, machine, outbox,
        mailbox_capacity, reductions_per_turn,StartMode::New, effect)
}
fn spawn_inner_mode<F,M,O>(
    runtime: &Runtime,
    code: Arc<CodeImage>,
    residency: Option<ImagePin>,
    machine: M,
    outbox: O,
    mailbox_capacity: usize,
    reductions_per_turn: u32,
    start_mode: StartMode,
    effect: F,
) -> Result<AsyncSession, HostError>
where
    F: Fn(AwaitRequest, ReplyPort) + Send + 'static,
    M: Continuation,
    O: EffectDrain,
{
    if mailbox_capacity == 0 { return Err(HostError::InvalidCapacity); }
    if reductions_per_turn == 0 { return Err(HostError::InvalidBudget); }
    let self_address: Arc<Mutex<Weak<ActorRef<Command>>>> =
        Arc::new(Mutex::new(Weak::new()));
    let self_weak = Arc::clone(&self_address);
    let (terminal_tx, terminal_rx) = mpsc::sync_channel(1);
    let restored = match start_mode{
        StartMode::New=>Frame::new(code,machine),
        StartMode::Waiting(id)=>Frame::from_waiting(code,machine,id)
            .map_err(HostError::Frame)?,
        StartMode::Yielded=>Frame::from_yielded(code,machine),
    };
    let mut live_frame = Some(restored);
    let mut residency = residency;
    let mut completion = Some(terminal_tx);
    let actor = runtime.spawn(mailbox_capacity, move |command: Command, _| {
        let Some(frame) = live_frame.as_ref() else {
            return ActorDecision::Stop;
        };
        let event = match command {
            Command::Begin => Event::Start,
            Command::Continue => Event::Continue,
            Command::Reply { request_id, bytes } =>
                Event::Reply { request_id, body: bytes },
            Command::Timeout { request_id } => Event::Timeout { request_id },
            Command::Cancel => Event::Cancel,
        };
        let step = frame.resume(event, reductions_per_turn);
        let next = match step {
            Ok(Step::Yield) => match wake_self(&self_weak, Command::Continue) {
                Ok(()) => None, Err(error) => Some(Err(error)),
            },
            Ok(Step::Waiting { request_id }) => match outbox_request(&outbox, request_id) {
                Err(error) => Some(Err(error)),
                Ok(request) => {
                    let port = self_weak.lock()
                        .unwrap_or_else(|p| p.into_inner()).upgrade()
                        .map(|address| ReplyPort { address });
                    match port {
                        None => Some(Err(HostError::ActorClosed)),
                        Some(port) => {
                            let result = catch_unwind(AssertUnwindSafe(|| effect(request, port)));
                            if result.is_err() { Some(Err(HostError::EffectPanicked)) }
                            else { None }
                        }
                    }
                }
            },
            Ok(Step::Complete(value)) => Some(Ok(value)),
            Ok(Step::Failed(error)) => Some(Err(HostError::Step(error))),
            Err(ResumeError::WrongEvent) => None, // stale or duplicate reply
            Err(error) => Some(Err(HostError::Frame(error))),
        };
        if let Some(outcome) = next {
            // Destroy guest continuation/drop glue while the associated
            // CodeImage guard is still held by the Frame.
            live_frame.take();
            residency.take(); // releases classified pin after guest drop glue
            if let Some(tx) = completion.take() { let _ = tx.send(outcome); }
            ActorDecision::Stop
        } else {
            ActorDecision::Continue
        }
    }).map_err(HostError::Runtime)?;
    let actor = Arc::new(actor);
    *self_address.lock().unwrap_or_else(|p| p.into_inner()) = Arc::downgrade(&actor);
    let port = ReplyPort { address: Arc::clone(&actor) };
    match start_mode{
        StartMode::New=>port.address.try_send(Command::Begin).map_err(admission)?,
        StartMode::Yielded=>port.address.try_send(Command::Continue).map_err(admission)?,
        // A restored wait has already dispatched its effect. Replay would
        // duplicate side effects; only a correlated external reply may resume.
        StartMode::Waiting(_)=>{},
    }
    Ok(AsyncSession { responder: port, completed: terminal_rx })
}
fn outbox_request<O:EffectDrain>(outbox: &O, request_id: u64)
    -> Result<AwaitRequest, HostError>
{
    let request = outbox.take().ok_or(HostError::MissingOutbox)?;
    if request.request_id != request_id {
        return Err(HostError::OutboxMismatch);
    }
    Ok(request)
}
/// Resume a serialized source continuation ONLY against its original
/// compiler plan and signed CodeImage. The caller supplies its pending
/// I/O reply through session.responder(); the awaited effect is not replayed.
pub fn spawn_restored_pinned<F>(
    runtime:&Runtime,pin:ImagePin,plan:Arc<ContinuationPlan>,
    saved_frame:&[u8],mailbox_capacity:usize,
    reductions_per_turn:u32,effect:F
)->Result<AsyncSession,HostError>
where F:Fn(AwaitRequest,ReplyPort)+Send+'static,
{
    if pin.reason()!=RetainReason::Continuation{
        return Err(HostError::InvalidPinReason);
    }
    let code=Arc::clone(pin.code());
    let (machine,outbox)=PlanMachine::restore(plan,saved_frame)
        .map_err(HostError::Plan)?;
    let mode=match machine.pending_request_id(){
        Some(id)=>StartMode::Waiting(id),
        None if machine.has_started()=>StartMode::Yielded,
        None=>StartMode::New,
    };
    spawn_inner_mode(runtime,code,Some(pin),machine,outbox,
        mailbox_capacity,reductions_per_turn,mode,effect)
}
/// Attach a previously suspended NATIVE frame from its original CodeImage.
/// The pending ID must originate from the verified saved-frame envelope;
/// a spoofed correlation ID is rejected by the native Guest on resume.
pub fn spawn_native_restored_pinned<F>(
    runtime:&Runtime,pin:ImagePin,actor:ActorHandle,type_id:u128,
    saved_frame:Vec<u8>,pending_request_id:u64,
    mailbox_capacity:usize,reductions_per_turn:u32,effect:F
)->Result<AsyncSession,HostError>
where F:Fn(AwaitRequest,ReplyPort)+Send+'static,
{
    if pin.reason()!=RetainReason::Continuation{
        return Err(HostError::InvalidPinReason);
    }
    if pending_request_id==0||saved_frame.is_empty(){
        return Err(HostError::Frame(ResumeError::WrongEvent));
    }
    let code=Arc::clone(pin.code());
    let (machine,outbox)=NativeMachine::new(Arc::clone(&code),actor,type_id,saved_frame)
        .map_err(HostError::Plan)?;
    spawn_inner_mode(runtime,code,Some(pin),machine,outbox,
        mailbox_capacity,reductions_per_turn,
        StartMode::Waiting(pending_request_id),effect)
}
#[cfg(test)]
mod tests {
    use super::*;
    use ucell_schema::{decode, encode};
    use ucellc_continuation::lower;
    use ucellc_parser::{parse, Item};

    #[test]
    fn runs_two_awaits_without_blocking_actor_worker() {
        let ast = parse("async fn work(n:i64)->i64 { let answer:i64=await first(n); await second(answer); return answer; }").unwrap();
        let Item::Function(f) = &ast.items[0] else { panic!() };
        let plan = Arc::new(lower(f).unwrap());
        let runtime = Runtime::new(2, 4).unwrap();
        let (tx, rx) = mpsc::sync_channel(4);
        let session = spawn(&runtime,
            Arc::new(CodeImage::new(1,[1u8;32],1,())),
            plan, 9, vec![Value::I64(7)], 16, 8,
            move |request, reply| { tx.send((request, reply)).unwrap(); },
        ).unwrap();
        let (first, responder) = rx.recv_timeout(Duration::from_secs(2)).unwrap();
        assert_eq!(first.callee, "first");
        assert_eq!(first.arguments, vec![Value::I64(7)]);
        responder.reply(first.request_id, encode(&Value::I64(12)).unwrap()).unwrap();
        let (second, responder) = rx.recv_timeout(Duration::from_secs(2)).unwrap();
        assert_eq!(second.callee, "second");
        responder.reply(second.request_id, encode(&Value::Null).unwrap()).unwrap();
        assert_eq!(decode(&session.recv_timeout(Duration::from_secs(2)).unwrap()).unwrap(),
            Value::I64(12));
    }

    #[test]
    fn suspended_frames_keep_typed_native_code_guard(){
        use ucell_lifecycle::{ResidencyRegistry,RetainReason};
        let registry = ResidencyRegistry::new();
        let id = [3u8;32];
        registry.register(Arc::new(CodeImage::new(3,id,1,()))).unwrap();
        let ast = parse("async fn work()->i64 { let n:i64=await wait(); return n; }").unwrap();
        let Item::Function(f) = &ast.items[0] else { panic!() };
        let plan = Arc::new(lower(f).unwrap());
        let runtime = Runtime::new(1, 3).unwrap();
        let (tx,rx) = mpsc::sync_channel(1);
        let session = spawn_pinned(&runtime,
            registry.pin(id,RetainReason::Continuation).unwrap(),
            plan,7,vec![],16,8,
            move |request, _port| { tx.send(request).unwrap(); },
        ).unwrap();
        rx.recv_timeout(Duration::from_secs(2)).unwrap();
        assert_eq!(registry.pins(id),Ok(1));
        assert!(!registry.reclaim(id));
        session.cancel().unwrap();
        assert!(matches!(session.recv_timeout(Duration::from_secs(2)),
            Err(HostError::Step(_))));
        assert_eq!(registry.pins(id),Ok(0));
        assert!(registry.reclaim(id));
    }
    #[test]
    fn restored_waiting_source_does_not_reemit_effect(){
        use ucell_lifecycle::{ResidencyRegistry,RetainReason};
        use ucell_coro::{Budget,Continuation};
        let ast=parse("async fn work(n:i64)->i64 { let x:i64=await once(n); return x; }").unwrap();
        let Item::Function(f)=&ast.items[0] else{panic!();};
        let plan=Arc::new(lower(f).unwrap());
        let (mut original,_outbox)=PlanMachine::new(plan.clone(),4,vec![Value::I64(3)]).unwrap();
        let wanted=(4u64<<32)|1;
        assert_eq!(original.resume(Event::Start,&mut Budget::new(8)),
            Step::Waiting{request_id:wanted});
        let persisted=original.snapshot().unwrap();
        let registry=ResidencyRegistry::new();
        let id=[8u8;32];
        registry.register(Arc::new(CodeImage::new(8,id,1,()))).unwrap();
        let runtime=Runtime::new(2,8).unwrap();
        let calls=Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let count=Arc::clone(&calls);
        let session=spawn_restored_pinned(&runtime,
            registry.pin(id,RetainReason::Continuation).unwrap(),
            plan,&persisted,16,8,
            move |_req,_port|{count.fetch_add(1,std::sync::atomic::Ordering::SeqCst);},
        ).unwrap();
        let bytes=encode(&Value::I64(14)).unwrap();
        session.responder().reply(wanted,bytes.clone()).unwrap();
        assert_eq!(session.recv_timeout(Duration::from_secs(2)).unwrap(),bytes);
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst),0);
        assert_eq!(registry.pins(id),Ok(0));
    }
    #[test]
    fn cancellation_is_terminal() {
        let ast = parse("async fn work()->i64 { let n:i64=await wait(); return n; }").unwrap();
        let Item::Function(f) = &ast.items[0] else { panic!() };
        let plan = Arc::new(lower(f).unwrap());
        let runtime = Runtime::new(1, 2).unwrap();
        let (tx, rx) = mpsc::sync_channel(1);
        let session = spawn(&runtime,
            Arc::new(CodeImage::new(1,[1u8;32],1,())),
            plan, 5, vec![], 16, 8,
            move |request, _| { tx.send(request).unwrap(); },
        ).unwrap();
        rx.recv_timeout(Duration::from_secs(2)).unwrap();
        session.cancel().unwrap();
        assert!(matches!(session.recv_timeout(Duration::from_secs(2)),
            Err(HostError::Step(_))));
    }
}
