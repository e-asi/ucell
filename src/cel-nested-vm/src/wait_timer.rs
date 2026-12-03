//! The clock parks until the earliest deadline or a requested maintenance poll.
//! Scheduler work and guest callbacks run outside the clock's wait mutex.
use crate::wait_registry::{Sweep, WaitRegistry};
use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

mod clock;
pub(crate) use clock::Clock;
use clock::Listener;

pub struct TimerDriver {
    stop: Arc<AtomicBool>,
    worker: Option<(Arc<Listener>, JoinHandle<()>)>,
}

impl TimerDriver {
    pub fn start(registry: &Arc<WaitRegistry>, tick: Duration, limit: usize) -> io::Result<Self> {
        Self::start_with_poll(registry, tick, limit, || false)
    }

    pub(crate) fn start_with_poll(
        registry: &Arc<WaitRegistry>,
        tick: Duration,
        limit: usize,
        poll: impl Fn() -> bool + Send + 'static,
    ) -> io::Result<Self> {
        if !(Duration::from_millis(1)..=Duration::from_secs(1)).contains(&tick)
            || !(1..=4096).contains(&limit)
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "clock tick must be 1ms..=1s, sweep limit 1..=4096",
            ));
        }
        let stop = Arc::new(AtomicBool::new(false));
        let signal = Arc::clone(&stop);
        let listener = registry.clock.listen();
        let worker_clock = Arc::clone(&listener);
        let registry = Arc::downgrade(registry);
        let thread = thread::Builder::new()
            .name("cel-await-clock".into())
            .spawn(move || {
                let mut next_poll = None;
                let mut sweep = Sweep::default();
                while !signal.load(Ordering::Acquire) {
                    let Some(waits) = registry.upgrade() else {
                        break;
                    };
                    let now = Instant::now();
                    if worker_clock.take_request() {
                        next_poll.get_or_insert(now + tick);
                    }
                    if next_poll.is_some_and(|at| at <= now) {
                        next_poll = poll().then(|| Instant::now() + tick);
                    }
                    let due = waits.next_due_and_arm(next_poll);
                    if due.is_some_and(|at| at <= now) {
                        // Return to the outer loop between bounded batches so stop
                        // and maintenance remain responsive during an expiry storm.
                        waits.expire_batch(now, limit, &mut sweep);
                        continue;
                    }
                    drop(waits);
                    let wake = due.into_iter().chain(next_poll).min();
                    worker_clock.wait(wake);
                }
            })?;
        Ok(Self {
            stop,
            worker: Some((listener, thread)),
        })
    }

    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some((listener, thread)) = self.worker.take() {
            listener.notify();
            if thread.thread().id() != thread::current().id() {
                let _ = thread.join();
            }
        }
    }
}
impl Drop for TimerDriver {
    fn drop(&mut self) {
        self.stop();
    }
}
