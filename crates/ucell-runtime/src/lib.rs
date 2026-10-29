//! Experimental ucell S0 Runtime: bounded Actor mailboxes and cooperative scheduling.
//! Experimental only: no native hot loading, continuation migration or preemption.
//!
//! Invariant: send and scheduled-token publication share the mailbox lock;
//! the stealing scheduler never holds a mailbox lock. The token prevents
//! double dispatch and lost wakeups. Capacity counts queued, not in-flight.

use std::collections::VecDeque;
use std::fmt;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use ucell_scheduler::{Runnable, Scheduler, SchedulerHandle};

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ActorId {
    pub slot: u64,
    pub generation: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActorDecision {
    Continue,
    Stop,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopReason {
    HandlerStopped,
    Panicked,
    ExplicitClose,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ActorContext {
    pub id: ActorId,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ActorStatus {
    pub pending: usize,
    pub scheduled: bool,
    pub closed: bool,
    pub processed: u64,
    pub stop_reason: Option<StopReason>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuntimeError {
    InvalidWorkerCount,
    InvalidBudget,
    InvalidMailboxCapacity,
    ActorIdExhausted,
    Shutdown,
}

#[derive(Debug, PartialEq, Eq)]
pub enum SendError<M> {
    Full(M),
    Closed(M),
    RuntimeStopped(M),
}

impl<M: fmt::Debug> fmt::Display for SendError<M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Full(_) => write!(f, "actor mailbox is full"),
            Self::Closed(_) => write!(f, "actor is closed"),
            Self::RuntimeStopped(_) => write!(f, "runtime has stopped"),
        }
    }
}

struct MailboxState<M> {
    messages: VecDeque<M>,
    scheduled: bool,
    closed: bool,
    processed: u64,
    stop_reason: Option<StopReason>,
}

struct Mailbox<M> {
    state: Mutex<MailboxState<M>>,
    capacity: usize,
}

struct ActorTask<M, F> {
    mailbox: Arc<Mailbox<M>>,
    handler: Mutex<F>,
    id: ActorId,
}

impl<M, F> ActorTask<M, F>
where
    M: Send + 'static,
    F: FnMut(M, &ActorContext) -> ActorDecision + Send + 'static,
{
    fn terminate(&self, reason: StopReason) {
        let abandoned = {
            let mut state = lock(&self.mailbox.state);
            if !state.closed {
                state.closed = true;
                state.stop_reason = Some(reason);
            }
            state.scheduled = false;
            std::mem::take(&mut state.messages)
        };
        // Message Drop may release signed native CodeImage pins, invoke
        // guest destructors or reenter the runtime: never under mailbox lock.
        drop(abandoned);
    }
}

impl<M, F> Runnable for ActorTask<M, F>
where
    M: Send + 'static,
    F: FnMut(M, &ActorContext) -> ActorDecision + Send + 'static,
{
    fn run(&self, budget: usize) -> bool {
        for _ in 0..budget {
            let message = {
                let mut state = lock(&self.mailbox.state);
                if state.closed {
                    state.scheduled = false;
                    return false;
                }
                match state.messages.pop_front() {
                    Some(message) => message,
                    None => {
                        state.scheduled = false;
                        return false;
                    }
                }
            };

            // Unwinding is caught before releasing the handler mutex.
            // Native faults and aborting panics are NOT isolated.
            let result = {
                let mut handler = lock(&self.handler);
                catch_unwind(AssertUnwindSafe(|| (*handler)(message, &ActorContext { id: self.id })))
            };
            match result {
                Ok(decision) => {
                    let mut state = lock(&self.mailbox.state);
                    state.processed += 1;
                    if decision == ActorDecision::Stop {
                        drop(state);
                        self.terminate(StopReason::HandlerStopped);
                        return false;
                    }
                }
                Err(_) => {
                    self.terminate(StopReason::Panicked);
                    return false;
                }
            }
        }
        let mut state = lock(&self.mailbox.state);
        if state.messages.is_empty() || state.closed {
            state.scheduled = false;
            false
        } else {
            true
        }
    }
}

/// Primary Actor runtime with M:N work-stealing scheduling.
/// Actor mailbox admission is serialized by its own mutex; each Actor holds
/// only one scheduling token while queued/running, preventing parallel handlers.
pub struct Runtime {
    scheduler: Scheduler,
    next_slot: AtomicU64,
}

/// Typed process-local address; generation never reused in this initial runtime.
pub struct ActorRef<M: Send + 'static> {
    id: ActorId,
    scheduler: SchedulerHandle,
    mailbox: Arc<Mailbox<M>>,
    runner: Arc<dyn Runnable>,
}
impl<M: Send + 'static> Clone for ActorRef<M> {
    fn clone(&self) -> Self {
        Self {
            id: self.id,
            scheduler: self.scheduler.clone(),
            mailbox: Arc::clone(&self.mailbox),
            runner: Arc::clone(&self.runner),
        }
    }
}
impl<M: Send + 'static> ActorRef<M> {
    pub fn id(&self) -> ActorId { self.id }
    pub fn status(&self) -> ActorStatus {
        let state = lock(&self.mailbox.state);
        ActorStatus {
            pending: state.messages.len(),
            scheduled: state.scheduled,
            closed: state.closed,
            processed: state.processed,
            stop_reason: state.stop_reason,
        }
    }
    /// Explicitly close this Actor's message ingress and discard queued
    /// messages. The already executing handler (if any) is NOT interrupted.
    /// Returns false if another stop path already closed the Actor.
    pub fn close(&self) -> bool {
        let (changed, abandoned) = {
            let mut state = lock(&self.mailbox.state);
            if state.closed {
                (false, VecDeque::new())
            } else {
                state.closed = true;
                state.scheduled = false;
                state.stop_reason = Some(StopReason::ExplicitClose);
                (true, std::mem::take(&mut state.messages))
            }
        };
        // Do not drop native callback captures under the Actor mailbox lock.
        drop(abandoned);
        changed
    }
    /// Admission is serialized with the mailbox lock, and scheduler queue
    /// tokens are published before unlocking the admitted message.
    pub fn try_send(&self, message: M) -> Result<(), SendError<M>> {
        if self.scheduler.is_stopped() {
            return Err(SendError::RuntimeStopped(message));
        }
        let mut state = lock(&self.mailbox.state);
        if state.closed { return Err(SendError::Closed(message)); }
        if state.messages.len() >= self.mailbox.capacity {
            return Err(SendError::Full(message));
        }
        if !state.scheduled {
            // The worker cannot acquire this mailbox before the sender
            // publishes the payload: both use this mutex.
            if !self.scheduler.enqueue(Arc::clone(&self.runner)) {
                return Err(SendError::RuntimeStopped(message));
            }
            state.scheduled = true;
        }
        state.messages.push_back(message);
        Ok(())
    }
}
impl Runtime {
    pub fn new(worker_count: usize, messages_per_turn: usize) -> Result<Self, RuntimeError> {
        if worker_count == 0 { return Err(RuntimeError::InvalidWorkerCount); }
        if messages_per_turn == 0 { return Err(RuntimeError::InvalidBudget); }
        Ok(Self {
            scheduler: Scheduler::new(worker_count, messages_per_turn),
            next_slot: AtomicU64::new(1),
        })
    }
    pub fn spawn<M, F>(&self, capacity: usize, handler: F) -> Result<ActorRef<M>, RuntimeError>
    where
        M: Send + 'static,
        F: FnMut(M, &ActorContext) -> ActorDecision + Send + 'static,
    {
        if capacity == 0 { return Err(RuntimeError::InvalidMailboxCapacity); }
        if self.scheduler.handle().is_stopped() { return Err(RuntimeError::Shutdown); }
        let id = ActorId {
            slot: self.next_slot.fetch_update(
                Ordering::Relaxed, Ordering::Relaxed,
                |current| current.checked_add(1),
            ).map_err(|_| RuntimeError::ActorIdExhausted)?,
            generation: 1,
        };
        let mailbox = Arc::new(Mailbox {
            state: Mutex::new(MailboxState {
                messages: VecDeque::new(),
                scheduled: false,
                closed: false,
                processed: 0,
                stop_reason: None,
            }),
            capacity,
        });
        let runner: Arc<dyn Runnable> = Arc::new(ActorTask {
            mailbox: Arc::clone(&mailbox),
            handler: Mutex::new(handler),
            id,
        });
        Ok(ActorRef {
            id, scheduler: self.scheduler.handle(), mailbox, runner,
        })
    }
    /// Blocking handlers can still delay shutdown until they return.
    pub fn shutdown(&mut self) { self.scheduler.shutdown(); }
}
impl Drop for Runtime {
    fn drop(&mut self) { self.shutdown(); }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    fn until(mut predicate: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !predicate() {
            assert!(Instant::now() < deadline, "timed out waiting for actor state");
            thread::yield_now();
        }
    }

    #[test]
    fn validates_configuration() {
        assert!(matches!(
            Runtime::new(0, 1),
            Err(RuntimeError::InvalidWorkerCount)
        ));
        assert!(matches!(
            Runtime::new(1, 0),
            Err(RuntimeError::InvalidBudget)
        ));
        let runtime = Runtime::new(1, 1).unwrap();
        assert!(matches!(
            runtime.spawn::<u8, _>(0, |_, _| ActorDecision::Continue),
            Err(RuntimeError::InvalidMailboxCapacity)
        ));
    }

    #[test]
    fn actor_id_exhaustion_never_wraps_to_an_old_address() {
        let runtime = Runtime::new(1, 1).unwrap();
        runtime.next_slot.store(u64::MAX - 1, Ordering::Relaxed);
        let last = runtime.spawn(1, |_:u8, _| ActorDecision::Continue).unwrap();
        assert_eq!(last.id().slot, u64::MAX - 1);
        assert_eq!(last.id().generation, 1);
        assert!(matches!(
            runtime.spawn(1, |_:u8, _| ActorDecision::Continue),
            Err(RuntimeError::ActorIdExhausted),
        ));
    }
    #[test]
    fn processes_fifo_and_exposes_id() {
        let runtime = Runtime::new(2, 3).unwrap();
        let (tx, rx) = mpsc::channel();
        let actor = runtime
            .spawn(32, move |n: usize, ctx| {
                tx.send((n, ctx.id)).unwrap();
                ActorDecision::Continue
            })
            .unwrap();
        for n in 0..20 {
            actor.try_send(n).unwrap();
        }
        for n in 0..20 {
            let (received, id) = rx.recv_timeout(Duration::from_secs(2)).unwrap();
            assert_eq!(received, n);
            assert_eq!(id, actor.id());
        }
        until(|| actor.status().processed == 20);
    }

    #[test]
    fn explicit_close_drops_pending_messages_outside_the_mailbox_lock() {
        struct ReenterOnDrop(ActorRef<GuardedMessage>);
        struct GuardedMessage(Option<Box<ReenterOnDrop>>);
        impl Drop for ReenterOnDrop {
            fn drop(&mut self) {
                // Deadlocks if the abandoned message is destroyed while
                // the Actor mailbox mutex remains locked.
                let _ = self.0.status();
            }
        }
        let runtime = Runtime::new(1, 1).unwrap();
        let (entered_tx, entered_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let actor = runtime.spawn(2, move |_msg: GuardedMessage, _| {
            entered_tx.send(()).unwrap();
            release_rx.recv().unwrap();
            ActorDecision::Continue
        }).unwrap();
        actor.try_send(GuardedMessage(None)).unwrap();
        entered_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        actor.try_send(GuardedMessage(Some(Box::new(ReenterOnDrop(actor.clone()))))).unwrap();
        assert!(actor.close());
        assert!(!actor.close());
        assert_eq!(actor.status().stop_reason, Some(StopReason::ExplicitClose));
        assert_eq!(actor.status().pending, 0);
        release_tx.send(()).unwrap();
    }
    #[test]
    fn bounded_backpressure_preserves_rejected_payload() {
        let runtime = Runtime::new(1, 1).unwrap();
        let (started_tx, started_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let actor = runtime
            .spawn(1, move |n: i32, _| {
                if n == 1 {
                    started_tx.send(()).unwrap();
                    release_rx.recv().unwrap();
                }
                ActorDecision::Continue
            })
            .unwrap();
        actor.try_send(1).unwrap();
        started_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        actor.try_send(2).unwrap();
        assert_eq!(actor.try_send(3), Err(SendError::Full(3)));
        release_tx.send(()).unwrap();
        until(|| actor.status().processed == 2);
    }

    #[test]
    fn a_single_actor_is_never_dispatched_concurrently() {
        let runtime = Runtime::new(4, 8).unwrap();
        let running = Arc::new(AtomicUsize::new(0));
        let count = Arc::new(AtomicUsize::new(0));
        let active = Arc::clone(&running);
        let done = Arc::clone(&count);
        let actor = runtime
            .spawn(4096, move |_: (), _| {
                assert_eq!(active.fetch_add(1, Ordering::SeqCst), 0);
                thread::yield_now();
                active.fetch_sub(1, Ordering::SeqCst);
                done.fetch_add(1, Ordering::SeqCst);
                ActorDecision::Continue
            })
            .unwrap();
        let mut senders = Vec::new();
        for _ in 0..4 {
            let address = actor.clone();
            senders.push(thread::spawn(move || {
                for _ in 0..500 {
                    address.try_send(()).unwrap();
                }
            }));
        }
        for sender in senders {
            sender.join().unwrap();
        }
        until(|| count.load(Ordering::SeqCst) == 2000);
        assert_eq!(actor.status().stop_reason, None);
    }

    #[test]
    fn panic_isolated_and_actor_closed() {
        let runtime = Runtime::new(1, 4).unwrap();
        let broken = runtime
            .spawn(2, |_: (), _| -> ActorDecision {
                panic!("expected failure")
            })
            .unwrap();
        broken.try_send(()).unwrap();
        until(|| broken.status().closed);
        assert_eq!(broken.status().stop_reason, Some(StopReason::Panicked));
        assert_eq!(broken.try_send(()), Err(SendError::Closed(())));
        let (tx, rx) = mpsc::channel();
        let healthy = runtime
            .spawn(2, move |_: (), _| {
                tx.send(()).unwrap();
                ActorDecision::Continue
            })
            .unwrap();
        healthy.try_send(()).unwrap();
        rx.recv_timeout(Duration::from_secs(2)).unwrap();
    }

    #[test]
    fn actor_stop_and_runtime_shutdown() {
        let mut runtime = Runtime::new(1, 1).unwrap();
        let actor = runtime
            .spawn(1, |_: (), _| ActorDecision::Stop)
            .unwrap();
        actor.try_send(()).unwrap();
        until(|| actor.status().closed);
        assert_eq!(
            actor.status().stop_reason,
            Some(StopReason::HandlerStopped)
        );
        assert_eq!(actor.try_send(()), Err(SendError::Closed(())));
        runtime.shutdown();
        assert_eq!(actor.try_send(()), Err(SendError::RuntimeStopped(())));
    }
}
