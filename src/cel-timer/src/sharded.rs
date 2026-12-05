//! Per-worker sharded hierarchical timer wheel service (T2.6b).
//!
//! Each worker owns an isolated cache-padded `HierarchicalWheel` and `DeadlineParker`,
//! eliminating cross-core lock contention on the common local schedule/cancel path.
//! Global capacity is enforced via chunked per-shard leases so steady-state operations
//! avoid bouncing a shared atomic counter while never overbooking total capacity.

use crate::clock::DeadlineParker;
use crate::wheel::{HierarchicalWheel, TimerHandle};
use crate::TimerError;
use std::cell::Cell;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

const LEASE_CHUNK: usize = 64;

type Action = Box<dyn FnOnce() + Send + 'static>;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

fn discard_untrusted<T>(value: T) {
    if let Err(payload) = catch_unwind(AssertUnwindSafe(|| drop(value))) {
        let _ = catch_unwind(AssertUnwindSafe(|| drop(payload)));
    }
}

/// Routed handle identifying both the owning worker shard and its generational wheel slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ShardedTimerId {
    pub worker: u16,
    pub handle: u64,
}

struct ShardState {
    wheel: HierarchicalWheel<Action>,
    leased_free: usize,
    stopping: bool,
}

#[repr(align(64))]
struct WorkerShard {
    state: Mutex<ShardState>,
    wake: DeadlineParker,
}

struct Shared {
    shards: Vec<WorkerShard>,
    global_free: AtomicUsize,
    next_affinity: AtomicUsize,
}

impl Shared {
    fn acquire_slot(&self, shard_idx: usize) -> Result<MutexGuard<'_, ShardState>, TimerError> {
        let mut state = lock(&self.shards[shard_idx].state);
        if state.stopping {
            return Err(TimerError::Shutdown);
        }
        if self.take_local_or_global_slot(&mut state) {
            return Ok(state);
        }
        drop(state);

        // Credits can move while a shard is busy. Lock in shard order to get
        // a consistent capacity snapshot, including the destination shard.
        let mut states: Vec<_> = self.shards.iter().map(|shard| lock(&shard.state)).collect();
        let mut target = states.swap_remove(shard_idx);
        if target.stopping {
            return Err(TimerError::Shutdown);
        }
        if !self.take_local_or_global_slot(&mut target) {
            let donor = states
                .iter_mut()
                .find(|state| state.leased_free > 0)
                .ok_or(TimerError::Full)?;
            let take = donor.leased_free.min(LEASE_CHUNK);
            donor.leased_free -= take;
            target.leased_free = take - 1;
        }
        Ok(target)
    }

    fn take_local_or_global_slot(&self, state: &mut ShardState) -> bool {
        if state.leased_free > 0 {
            state.leased_free -= 1;
            return true;
        }
        let claimed = self.claim_global(LEASE_CHUNK);
        if claimed == 0 {
            return false;
        }
        state.leased_free = claimed - 1;
        true
    }

    fn claim_global(&self, want: usize) -> usize {
        let mut cur = self.global_free.load(Ordering::Acquire);
        while cur > 0 {
            let take = cur.min(want);
            match self.global_free.compare_exchange_weak(
                cur,
                cur - take,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => return take,
                Err(next) => cur = next,
            }
        }
        0
    }

    fn release_slot(&self, state: &mut ShardState, count: usize) {
        state.leased_free += count;
        if state.leased_free >= LEASE_CHUNK * 2 {
            let give_back = state.leased_free - LEASE_CHUNK;
            state.leased_free -= give_back;
            self.global_free.fetch_add(give_back, Ordering::AcqRel);
        }
    }
}

thread_local! {
    static LOCAL_SHARD: Cell<Option<(usize, usize)>> = const { Cell::new(None) };
}

pub struct ShardedTimerService {
    shared: Arc<Shared>,
    workers: Vec<JoinHandle<()>>,
}

impl ShardedTimerService {
    /// Start a per-worker timer service with `worker_count` independent wheels and threads.
    pub fn start(worker_count: usize, total_capacity: usize) -> Self {
        let count = worker_count.clamp(1, u16::MAX as usize);
        let shards: Vec<WorkerShard> = (0..count)
            .map(|_| WorkerShard {
                state: Mutex::new(ShardState {
                    wheel: HierarchicalWheel::new(),
                    leased_free: 0,
                    stopping: false,
                }),
                wake: DeadlineParker::default(),
            })
            .collect();
        let shared = Arc::new(Shared {
            shards,
            global_free: AtomicUsize::new(total_capacity),
            next_affinity: AtomicUsize::new(0),
        });
        let mut workers = Vec::with_capacity(count);
        for idx in 0..count {
            let ctx = Arc::clone(&shared);
            workers.push(thread::spawn(move || shard_worker_loop(ctx, idx)));
        }
        Self { shared, workers }
    }

    pub fn worker_count(&self) -> usize {
        self.shared.shards.len()
    }

    /// Pick a stable home shard for the current thread (round-robin on first use).
    fn home_worker(&self) -> usize {
        let key = Arc::as_ptr(&self.shared) as usize;
        let count = self.shared.shards.len();
        LOCAL_SHARD
            .try_with(|cell| {
                if let Some((saved_key, idx)) = cell.get() {
                    if saved_key == key {
                        return idx;
                    }
                }
                let idx = self.shared.next_affinity.fetch_add(1, Ordering::Relaxed) % count;
                cell.set(Some((key, idx)));
                idx
            })
            .unwrap_or(0)
    }

    /// Schedule a timer on the calling thread's home worker shard.
    pub fn schedule(
        &self,
        delay: Duration,
        task: impl FnOnce() + Send + 'static,
    ) -> Result<ShardedTimerId, TimerError> {
        let worker = self.home_worker();
        self.schedule_on(worker, delay, task)
    }

    /// Schedule a timer explicitly on `worker_idx % worker_count()`.
    pub fn schedule_on(
        &self,
        worker_idx: usize,
        delay: Duration,
        task: impl FnOnce() + Send + 'static,
    ) -> Result<ShardedTimerId, TimerError> {
        let deadline = Instant::now()
            .checked_add(delay)
            .ok_or(TimerError::DeadlineOverflow)?;
        let shard_idx = worker_idx % self.shared.shards.len();
        let shard = &self.shared.shards[shard_idx];
        let mut task: Option<Action> = Some(Box::new(task));
        let result = match self.shared.acquire_slot(shard_idx) {
            Ok(mut state) => {
                let earlier = state.wheel.next_due().is_none_or(|first| deadline < first);
                let handle = state
                    .wheel
                    .insert(deadline, task.take().expect("task owned by admission"));
                if earlier {
                    shard.wake.notify();
                }
                Ok(ShardedTimerId {
                    worker: shard_idx as u16,
                    handle: handle.raw(),
                })
            }
            Err(error) => Err(error),
        };
        discard_untrusted(task);
        result
    }

    /// Cancel a timer from any thread or worker.
    ///
    /// Linearization point: returns `true` iff the entry was removed from its owning
    /// shard's wheel before that shard's worker popped it for execution. Any captured
    /// callback state is dropped outside the shard mutex.
    pub fn cancel(&self, id: ShardedTimerId) -> bool {
        let Some(shard) = self.shared.shards.get(id.worker as usize) else {
            return false;
        };
        let Some(handle) = TimerHandle::from_raw(id.handle) else {
            return false;
        };
        let cancelled = {
            let mut state = lock(&shard.state);
            let removed = state.wheel.remove(handle);
            if removed.is_some() {
                self.shared.release_slot(&mut state, 1);
            }
            removed
        };
        let Some(action) = cancelled else {
            return false;
        };
        discard_untrusted(action);
        true
    }

    /// Total pending timers across all shards (diagnostic snapshot).
    pub fn pending(&self) -> usize {
        self.shared
            .shards
            .iter()
            .map(|s| lock(&s.state).wheel.len())
            .sum()
    }

    /// Stop all worker shards, drain pending timers, and drop captures outside locks.
    pub fn shutdown(&mut self) {
        let mut drained = Vec::new();
        for shard in &self.shared.shards {
            let mut state = lock(&shard.state);
            state.stopping = true;
            shard.wake.notify();
            let count = state.wheel.len();
            if count > 0 {
                state.wheel.drain_all(&mut drained);
                let give_back = state.leased_free + count;
                state.leased_free = 0;
                self.shared.global_free.fetch_add(give_back, Ordering::AcqRel);
            } else if state.leased_free > 0 {
                let give_back = state.leased_free;
                state.leased_free = 0;
                self.shared.global_free.fetch_add(give_back, Ordering::AcqRel);
            }
        }
        for action in drained {
            discard_untrusted(action);
        }
        let current = thread::current().id();
        for worker in self.workers.drain(..) {
            if worker.thread().id() == current {
                drop(worker);
            } else {
                let _ = worker.join();
            }
        }
    }
}

impl Drop for ShardedTimerService {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn shard_worker_loop(shared: Arc<Shared>, shard_idx: usize) {
    let shard = &shared.shards[shard_idx];
    let mut fired = Vec::with_capacity(1);
    loop {
        let action = {
            let mut state = lock(&shard.state);
            if state.stopping {
                return;
            }
            let next = state.wheel.next_due();
            let now = Instant::now();
            if next.is_some_and(|at| at <= now) {
                fired.clear();
                state.wheel.expire_due(now, 1, &mut fired);
                let popped = fired.pop();
                if popped.is_some() {
                    shared.release_slot(&mut state, 1);
                }
                popped
            } else {
                drop(state);
                shard.wake.wait_until(next);
                None
            }
        };
        if let Some(action) = action {
            if let Err(payload) = catch_unwind(AssertUnwindSafe(action)) {
                discard_untrusted(payload);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn busy_shard_can_return_its_unused_capacity() {
        let service = ShardedTimerService::start(2, 2);
        let delay = Duration::from_secs(60);
        let first = service.schedule_on(0, delay, || {}).unwrap();
        assert!(service.cancel(first));
        assert_eq!(service.pending(), 0);

        let donor = lock(&service.shared.shards[0].state);
        assert_eq!(donor.leased_free, 2);
        assert_eq!(service.shared.global_free.load(Ordering::Acquire), 0);
        let service = &service;
        thread::scope(|scope| {
            let (started, starting) = mpsc::channel();
            let (result, finished) = mpsc::channel();
            scope.spawn(move || {
                started.send(()).unwrap();
                result.send(service.schedule_on(1, delay, || {})).unwrap();
            });
            starting.recv().unwrap();
            let while_locked = finished.recv_timeout(Duration::from_millis(50));
            drop(donor);
            assert_eq!(while_locked, Err(mpsc::RecvTimeoutError::Timeout));
            let id = finished.recv_timeout(Duration::from_secs(5)).unwrap().unwrap();
            assert_eq!(id.worker, 1);
            assert!(service.cancel(id));
        });
    }
}
