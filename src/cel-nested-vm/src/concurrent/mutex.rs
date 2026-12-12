//! A mutex is held by a Handler turn. The logical owner never holds a Rust
//! lock across a suspension. Only contended waits enter the service clock.
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

use crate::scheduled_actor::{Effect, Reply};
use crate::wait_registry::WaitError;
use crate::{lock, Fault};
use celc_mir::sum_layout::Value;

type Scope = Weak<AtomicBool>;
const CLOSED: &str = "mutex closed or unknown";
const REENTRANT: &str = "mutex already held by this Handler turn";

fn alive(scope: &Scope) -> bool {
    scope
        .upgrade()
        .is_some_and(|live| live.load(Ordering::Acquire))
}

struct Waiter {
    effect: Effect,
    until: Instant,
}

struct Completion {
    reply: Reply,
    granted_to: Option<Scope>,
}

#[derive(Default)]
struct State {
    holder: Scope,
    holder_id: Option<u64>,
    closed: bool,
    queue: VecDeque<Waiter>,
    next_sweep: Option<Instant>,
    ready: VecDeque<Completion>,
}

impl State {
    fn can_lock(&self, scope: &Scope) -> Result<bool, String> {
        if self.closed {
            return Err(CLOSED.into());
        }
        if !alive(scope) {
            return Err("mutex caller has exited".into());
        }
        if self.holder.ptr_eq(scope) {
            return Err(REENTRANT.into());
        }
        Ok(self.queue.is_empty() && !alive(&self.holder))
    }

    fn publish(&mut self, completion: Completion) {
        if let Err((reason, reply)) = completion.reply.try_deliver() {
            if reason == WaitError::BufferFull {
                self.ready.push_back(Completion {
                    reply,
                    granted_to: completion.granted_to,
                });
            } else if completion
                .granted_to
                .is_some_and(|owner| self.holder.ptr_eq(&owner))
            {
                // Cancellation or the outer invocation deadline won the race
                // before the grant reached its recipient.
                self.holder = Weak::new();
            }
        }
    }

    fn respond(&mut self, effect: Effect, result: Result<bool, String>) {
        let owner_id = if result == Ok(true) { effect.actor_id() } else { None };
        let granted_to = if result == Ok(true) {
            Some(effect.task_scope())
        } else {
            None
        };
        let value = match result {
            Ok(value) => Value::Ok(Box::new(Value::Bool(value))),
            Err(error) => Value::Err(Box::new(Value::Text(error))),
        };
        match effect.encode_result(Some(value)) {
            Ok(reply) => {
                if let Some(owner) = &granted_to {
                    self.holder = owner.clone();
                    self.holder_id = owner_id;
                }
                self.publish(Completion { reply, granted_to });
            }
            Err((fault, effect, _)) => effect.fail(fault),
        }
    }

    fn grant_next(&mut self) {
        if self.queue.is_empty() {
            return;
        }
        while !alive(&self.holder) {
            let Some(waiter) = self.queue.pop_front() else {
                break;
            };
            if !waiter.effect.is_pending() || !alive(&waiter.effect.task_scope()) {
                continue;
            }
            let in_time = Instant::now() < waiter.until;
            self.respond(waiter.effect, Ok(in_time));
        }
    }

    fn enqueue(&mut self, waiter: Waiter) {
        let wake = self
            .next_sweep
            .unwrap_or_else(|| Instant::now() + Duration::from_secs(1));
        self.next_sweep = Some(wake.min(waiter.until));
        self.queue.push_back(waiter);
    }

    fn sweep(&mut self, now: Instant) {
        // A shorter deadline can sit behind a longer one in FIFO order.
        self.next_sweep = None;
        for _ in 0..self.queue.len() {
            let waiter = self.queue.pop_front().unwrap();
            if !waiter.effect.is_pending() {
                continue;
            }
            if now >= waiter.until {
                self.respond(waiter.effect, Ok(false));
            } else {
                self.enqueue(waiter);
            }
        }
    }

    fn poll(&mut self) {
        for _ in 0..self.ready.len() {
            let completion = self.ready.pop_front().unwrap();
            self.publish(completion);
        }
        let now = Instant::now();
        if self.next_sweep.is_some_and(|wake| now >= wake) {
            self.sweep(now);
        }
        self.grant_next();
    }

    fn needs_clock(&self) -> bool {
        !self.queue.is_empty() || !self.ready.is_empty()
    }
}

#[derive(Default)]
pub(crate) struct ActorMutex(Mutex<State>);

impl ActorMutex {
    pub(super) fn try_lock(&self, scope: &Scope, owner: u64) -> Result<bool, String> {
        let mut state = lock(&self.0);
        let acquired = state.can_lock(scope)?;
        if acquired {
            state.holder = scope.clone();
            state.holder_id = Some(owner);
        }
        Ok(acquired)
    }

    pub(super) fn holder(&self) -> Option<u64> {
        let state = lock(&self.0);
        if alive(&state.holder) { state.holder_id } else { None }
    }

    pub(crate) fn try_lock_with_live(
        &self,
        scope: &Scope,
        live: &AtomicBool,
        owner: u64,
    ) -> Result<bool, String> {
        let mut state = lock(&self.0);
        if state.closed {
            return Err(CLOSED.into());
        }
        if !live.load(Ordering::Acquire) {
            return Err("mutex caller has exited".into());
        }
        if state.holder.ptr_eq(scope) {
            return Err(REENTRANT.into());
        }
        let acquired = state.queue.is_empty() && !alive(&state.holder);
        if acquired {
            state.holder = scope.clone();
            state.holder_id = Some(owner);
        }
        Ok(acquired)
    }

    pub(super) fn unlock(&self, scope: &Scope) -> Result<bool, String> {
        let mut state = lock(&self.0);
        if state.closed {
            return Err(CLOSED.into());
        }
        if !state.holder.ptr_eq(scope) || !alive(scope) {
            return Err("mutex unlock requires the holding Handler turn".into());
        }
        state.holder = Weak::new();
        state.grant_next();
        Ok(true)
    }

    pub(crate) fn unlock_with_live(&self, scope: &Scope, live: &AtomicBool) -> Result<bool, String> {
        let mut state = lock(&self.0);
        if state.closed {
            return Err(CLOSED.into());
        }
        if !state.holder.ptr_eq(scope) || !live.load(Ordering::Acquire) {
            return Err("mutex unlock requires the holding Handler turn".into());
        }
        state.holder = Weak::new();
        state.grant_next();
        Ok(true)
    }

    pub(super) fn close(&self) {
        let mut state = lock(&self.0);
        state.closed = true;
        state.holder = Weak::new();
        while let Some(waiter) = state.queue.pop_front() {
            state.respond(waiter.effect, Err(CLOSED.into()));
        }
    }
}

/// Per-service clock worklist. Uncontended mutexes never enter this map.
/// The map owns pending replies even when a mutex is closed or retired.
#[derive(Default)]
pub(super) struct Waiters {
    active: Mutex<HashMap<usize, Arc<ActorMutex>>>,
    has_work: AtomicBool,
}

impl Waiters {
    pub(super) fn submit(
        &self,
        mutex: Option<Arc<ActorMutex>>,
        mut effect: Effect,
    ) -> Result<bool, Fault> {
        let [Value::U64(_), Value::U64(ms)] = effect.request().arguments.as_slice() else {
            return Err(Fault::InvalidValue("invalid mutex wait arguments".into()));
        };
        let milliseconds = *ms;
        let started = Instant::now();
        if !effect.begin_submission() {
            return Err(Fault::Cancelled);
        }
        // A missing handle still returns an ordinary, retryable Err reply.
        let mutex = mutex.unwrap_or_else(|| {
            let mutex = ActorMutex::default();
            mutex.close();
            Arc::new(mutex)
        });
        let needs_clock = {
            let mut state = lock(&mutex.0);
            let scope = effect.task_scope();
            if started.checked_add(Duration::from_millis(milliseconds)).is_none() {
                state.respond(effect, Err("mutex timeout overflow".into()));
            } else {
                match state.can_lock(&scope) {
                    Ok(false) if milliseconds > 0 => {
                        let until = started.checked_add(Duration::from_millis(milliseconds)).unwrap();
                        state.enqueue(Waiter { effect, until });
                    }
                    Ok(true)
                        if milliseconds > 0
                            && started.elapsed() >= Duration::from_millis(milliseconds) =>
                    {
                        state.respond(effect, Ok(false));
                    }
                    result => state.respond(effect, result),
                }
            }
            state.needs_clock()
        };
        if needs_clock {
            let mut active = lock(&self.active);
            active.insert(Arc::as_ptr(&mutex) as usize, mutex);
            self.has_work.store(true, Ordering::Release);
        }
        Ok(needs_clock)
    }

    pub(super) fn poll(&self) -> bool {
        if !self.has_work.load(Ordering::Acquire) {
            return false;
        }
        let mut active = lock(&self.active);
        active.retain(|_, mutex| {
            let mut state = lock(&mutex.0);
            state.poll();
            state.needs_clock()
        });
        self.has_work.store(!active.is_empty(), Ordering::Release);
        !active.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicU64;

    #[test]
    fn ownership_is_per_live_turn_and_close_invalidates_every_alias() {
        let mutex = ActorMutex::default();
        let first = Arc::new(AtomicBool::new(true));
        let second = Arc::new(AtomicBool::new(true));
        let a = Arc::downgrade(&first);
        let b = Arc::downgrade(&second);
        assert_eq!(mutex.try_lock(&a, 1), Ok(true));
        assert_eq!(mutex.holder(), Some(1));
        assert!(mutex.try_lock(&a, 1).is_err());
        assert!(mutex.unlock(&b).is_err());
        assert_eq!(mutex.try_lock(&b, 2), Ok(false));
        first.store(false, Ordering::Release);
        assert_eq!(mutex.holder(), None);
        assert_eq!(mutex.try_lock(&b, 2), Ok(true));
        assert!(mutex.unlock(&a).is_err());
        assert_eq!(mutex.unlock(&b), Ok(true));
        let transient = Arc::new(AtomicBool::new(true));
        assert_eq!(mutex.try_lock(&Arc::downgrade(&transient), 3), Ok(true));
        drop(transient);
        assert_eq!(mutex.try_lock(&b, 2), Ok(true));
        mutex.close();
        assert_eq!(mutex.holder(), None);
        assert!(mutex.try_lock(&b, 2).is_err());
        assert!(mutex.unlock(&b).is_err());
    }

    #[test]
    fn concurrent_turns_exclude_each_other_across_multiple_operations() {
        let mutex = ActorMutex::default();
        let counter = AtomicU64::new(0);
        std::thread::scope(|threads| {
            for _ in 0..4 {
                threads.spawn(|| {
                    let turn = Arc::new(AtomicBool::new(true));
                    let scope = Arc::downgrade(&turn);
                    for _ in 0..512 {
                        while !mutex.try_lock(&scope, 1).unwrap() {
                            std::thread::yield_now();
                        }
                        let old = counter.load(Ordering::Relaxed);
                        counter.store(old + 1, Ordering::Relaxed);
                        mutex.unlock(&scope).unwrap();
                    }
                });
            }
        });
        assert_eq!(counter.into_inner(), 2048);
    }
}
