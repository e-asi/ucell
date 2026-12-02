use super::*;

enum Mode {
    Passive,
    Once,
    Always,
    Count(u64),
}
enum Packet {
    Raw,
    Line,
    Frame2,
    Frame4,
}
struct SocketEvent {
    socket: u64,
    kind: u64,
    body: ucellc_mir::sum_layout::SharedBytes,
}
impl SocketEvent {
    fn into_args(self) -> Vec<Value> {
        vec![
            Value::U64(self.socket),
            Value::U64(self.kind),
            Value::Bytes(self.body),
        ]
    }
    fn from_args(args: Vec<Value>) -> Self {
        let mut it = args.into_iter();
        let socket = match it.next() { Some(Value::U64(v)) => v, _ => 0 };
        let kind = match it.next() { Some(Value::U64(v)) => v, _ => 0 };
        let body = match it.next() { Some(Value::Bytes(b)) => b, _ => Default::default() };
        Self { socket, kind, body }
    }
}
struct ReceiverState {
    actor: Weak<ScheduledActor>,
    options: crate::owned_async::Options,
    handler: u32,
    mode: Mode,
    packet: Packet,
    limit: usize,
    read: Option<u64>,
    events: VecDeque<SocketEvent>,
}
impl ReceiverState {
    fn push(&mut self, socket: u64, kind: u64, body: Vec<u8>) {
        self.events.push_back(SocketEvent {
            socket,
            kind,
            body: body.into(),
        });
    }
    fn data(&mut self, socket: u64, bytes: Vec<u8>) {
        self.push(socket, 0, bytes);
        match &mut self.mode {
            Mode::Once => self.mode = Mode::Passive,
            Mode::Count(n) if *n == 1 => {
                self.mode = Mode::Passive;
                self.push(socket, 1, vec![]);
            }
            Mode::Count(n) => *n -= 1,
            _ => {}
        }
    }
}
#[derive(Default)]
pub(super) struct Subscriptions {
    sockets: HashMap<u64, ReceiverState>,
    reads: HashMap<u64, u64>,
    calls: Vec<crate::scheduled_actor::Call>,
}
impl Subscriptions {
    pub(super) fn busy(&self, h: u64) -> bool {
        self.sockets
            .get(&h)
            .is_some_and(|s| !matches!(s.mode, Mode::Passive) || !s.events.is_empty())
    }
    pub(super) fn configure(
        &mut self,
        effect: &Effect,
        owners: &HashMap<u64, SocketOwner>,
        reactor: &mut sockets::Reactor,
        config: &Config,
    ) -> Result<Value, String> {
        let [Value::U64(h), Value::U64(mode), Value::U64(count), Value::U64(packet), Value::U64(limit)] =
            effect.request().arguments.as_slice()
        else {
            return Err("invalid active arguments".into());
        };
        let caller = effect.socket_owner().upgrade().ok_or("controller exited")?;
        if owners.get(h).is_none_or(|o| o.actor_id != caller.id()) {
            return Err("active requires the controlling actor".into());
        }
        let mut options = effect.execution_options();
        // The actor has a new mailbox turn for every event. Keep the origin's
        // resource budget and deadline. Admission installs a fresh call cancellation handle.
        options.cancel = None;
        let mode = match (mode, count) {
            (0, 0) => Mode::Passive,
            (1, 0) => Mode::Once,
            (2, 0) => Mode::Always,
            (3, 1..=32767) => Mode::Count(*count),
            _ => return Err("invalid active mode or count".into()),
        };
        let paused = matches!(mode, Mode::Passive);
        let packet = match packet {
            0 => Packet::Raw,
            1 => Packet::Line,
            2 => Packet::Frame2,
            4 => Packet::Frame4,
            _ => return Err("invalid active packet format".into()),
        };
        if *limit == 0 || *limit > config.max_bytes as u64 {
            return Err("invalid active byte limit".into());
        }
        let handler = if paused {
            0
        } else {
            caller.tcp_event_handler().ok_or(
                "controller needs TcpEvent(socket:u64,kind:u64,data:Binary) with no return value",
            )?
        };
        if self.sockets.get(h).is_none_or(|s| s.read.is_none()) && !reactor.can_start_read(*h) {
            return Err("active requires a connected stream without a passive read".into());
        }
        let limit = *limit as usize;
        if !paused {
            let mut reserved = limit;
            for (&handle, s) in &self.sockets {
                let queued = s
                    .events
                    .iter()
                    .map(|e| e.body.len())
                    .sum();
                reserved = reserved.saturating_add(if handle == *h {
                    queued
                } else {
                    s.limit.max(queued)
                });
            }
            if reserved > config.request_budget
                || !self.sockets.contains_key(h) && self.sockets.len() >= config.max_inflight
            {
                return Err("active subscription capacity reached".into());
            }
        }
        if let Some(s) = self.sockets.get_mut(h) {
            if let Some(id) = s.read.take() {
                reactor.pause_read(id);
                self.reads.remove(&id);
            }
            s.mode = mode;
            s.packet = packet;
            s.limit = limit;
            if !paused {
                s.handler = handler;
                s.options = options;
            }
        } else if !paused {
            self.sockets.insert(
                *h,
                ReceiverState {
                    actor: Arc::downgrade(&caller),
                    options,
                    handler,
                    mode,
                    packet,
                    limit,
                    read: None,
                    events: VecDeque::new(),
                },
            );
        }
        Ok(Value::Bool(true))
    }
    pub(super) fn complete(&mut self, id: u64, result: io::Result<sockets::Value>) {
        let Some(h) = self.reads.remove(&id) else {
            return;
        };
        let Some(s) = self.sockets.get_mut(&h) else {
            return;
        };
        s.read = None;
        match result {
            Ok(sockets::Value::Bytes(b)) if !b.is_empty() => s.data(h, b),
            Ok(sockets::Value::Frame(Some(b))) => s.data(h, b),
            Ok(sockets::Value::Bytes(_) | sockets::Value::Frame(None)) => {
                s.mode = Mode::Passive;
                s.push(h, 2, vec![]);
            }
            Err(e) => {
                s.mode = Mode::Passive;
                s.push(h, 3, e.to_string().into_bytes());
            }
            _ => unreachable!(),
        }
    }
    pub(super) fn has_read(&self, id: u64) -> bool {
        self.reads.contains_key(&id)
    }
    pub(super) fn poll(
        &mut self,
        reactor: &mut sockets::Reactor,
        next: &mut u64,
        process: &crate::process::Context,
        max_inflight: usize,
    ) {
        self.calls.retain(|call| {
            if matches!(call.receiver().try_recv(), Err(mpsc::TryRecvError::Empty)) {
                return true;
            }
            call.finish_scope();
            false
        });
        self.sockets.retain(|&h, s| {
            let Some(actor) = s.actor.upgrade().filter(|a| !a.is_closed()) else {
                if let Some(id) = s.read {
                    reactor.pause_read(id);
                    self.reads.remove(&id);
                }
                return false;
            };
            if s.options
                .shared
                .as_ref()
                .is_some_and(|b| b.failure().is_some())
                || s.options.deadline.is_some_and(|at| Instant::now() >= at)
            {
                if let Some(id) = s.read {
                    reactor.pause_read(id);
                    self.reads.remove(&id);
                }
                return false;
            }
            while let Some(event) = s.events.pop_front() {
                if self.calls.len() == max_inflight {
                    s.events.push_front(event);
                    return true;
                }
                match actor.admit_tcp_event(s.handler, event.into_args(), s.options.clone()) {
                    Ok(call) => self.calls.push(call),
                    Err(rejected) => {
                        s.events.push_front(SocketEvent::from_args(rejected.arguments));
                        return !process.requested() && !matches!(rejected.fault, Fault::Cancelled);
                    }
                }
            }
            if matches!(s.mode, Mode::Passive) {
                return false;
            }
            if process.requested() {
                if let Some(id) = s.read {
                    reactor.pause_read(id);
                    self.reads.remove(&id);
                }
                return false;
            }
            if s.read.is_none() {
                let id = *next;
                let Some(after) = next.checked_add(1) else {
                    return false;
                };
                *next = after;
                let request = match s.packet {
                    Packet::Raw => sockets::Request::Read(h, s.limit),
                    Packet::Line => sockets::Request::ReadLine(h, s.limit),
                    Packet::Frame2 => sockets::Request::ReadFrame2(h, s.limit),
                    Packet::Frame4 => sockets::Request::ReadFrame(h, s.limit),
                };
                match reactor.active_read(id, request) {
                    Ok(()) => {
                        self.reads.insert(id, h);
                        s.read = Some(id);
                    }
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
                    Err(e) => {
                        s.mode = Mode::Passive;
                        s.push(h, 3, e.to_string().into_bytes());
                    }
                }
            }
            true
        });
    }
}
