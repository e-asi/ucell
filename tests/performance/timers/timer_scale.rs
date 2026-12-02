//! End-to-end timer load test. Run in release mode, one workload per process.
//! Modes: same, spread, burst (real clock), callbacks (host cancellation), host-burst (real host callbacks), churn (repeated fill/cancel).
#[path = "../../../src/ucell-distributed/examples/support/mod.rs"]
mod support;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock, mpsc};
use std::thread;
use std::time::{Duration, Instant};
use ucell_code_lifetime::CodeImage;
use ucell_nested_vm::wait_registry::{WaitEvent, WaitRegistry, WaitSource};
use ucell_nested_vm::wait_timer::TimerDriver;
use ucell_scheduler::{Runnable, Scheduler};

fn measure(stage: &str, metrics: support::Metrics) {
    let (wall, cpu, rss, cycles) = metrics.finish();
    println!(
        "{{\"stage\":\"{stage}\",\"ms\":{:.3},\"process_cpu_s\":{},\"rss_bytes\":{},\"cpu_cycles\":{}}}",
        wall.as_secs_f64() * 1000.0,
        support::number(cpu),
        support::memory(rss),
        cycles.map_or_else(|| "null".into(), |value| value.to_string())
    );
}

struct Census {
    count: AtomicUsize,
    target: usize,
    first: OnceLock<Instant>,
    p99: OnceLock<Instant>,
    last: OnceLock<Instant>,
}

impl Runnable for Census {
    fn run(&self, _: usize) -> bool {
        let n = self.count.fetch_add(1, Ordering::AcqRel) + 1;
        if n == 1 {
            self.first.set(Instant::now()).unwrap();
        }
        if n == (self.target * 99).div_ceil(100) {
            self.p99.set(Instant::now()).unwrap();
        }
        if n == self.target {
            self.last.set(Instant::now()).unwrap();
        }
        false
    }
}

struct Probe(mpsc::SyncSender<Instant>);
impl Runnable for Probe {
    fn run(&self, _: usize) -> bool {
        self.0.send(Instant::now()).unwrap();
        false
    }
}

fn probes(registry: &WaitRegistry, code: &Arc<CodeImage>) {
    let (tx, rx) = mpsc::sync_channel(1);
    let task = Arc::new(Probe(tx));
    let mut late_ns = Vec::new();
    for _ in 0..128 {
        let due = Instant::now() + Duration::from_millis(2);
        let ticket = registry
            .register_timer(u64::MAX, Arc::clone(code), task.clone(), due, None)
            .unwrap();
        let observed = rx.recv_timeout(Duration::from_secs(3)).unwrap();
        assert!(observed >= due);
        late_ns.push((observed - due).as_nanos() as u64);
        assert_eq!(registry.take_ready(ticket).unwrap().event, WaitEvent::Timer);
    }
    late_ns.sort_unstable();
    println!(
        "{{\"stage\":\"probe_late\",\"samples\":128,\"p50_us\":{:.3},\"p99_us\":{:.3},\"max_us\":{:.3}}}",
        support::percentile(&late_ns, 50),
        support::percentile(&late_ns, 99),
        late_ns[127] as f64 / 1000.0
    );
}

fn callback_burst(n: usize) {
    let mut service = ucell_timer::TimerService::start(n);
    let (finished, done) = mpsc::channel();
    let completed = Arc::new(AtomicUsize::new(0));
    let seen = Arc::new(
        (0..n)
            .map(|_| std::sync::atomic::AtomicBool::new(false))
            .collect::<Vec<_>>(),
    );
    let due = Instant::now() + Duration::from_secs(5);
    measure("base", support::Metrics::start());
    let phase = support::Metrics::start();
    for id in 0..n {
        let (completed, seen, finished) = (completed.clone(), seen.clone(), finished.clone());
        service
            .schedule(due.saturating_duration_since(Instant::now()), move || {
                let now = Instant::now();
                assert!(now >= due);
                assert!(!seen[id].swap(true, Ordering::Relaxed));
                let count = completed.fetch_add(1, Ordering::Relaxed) + 1;
                if count == (n * 99).div_ceil(100) || count == n {
                    finished.send((count, now)).unwrap();
                }
            })
            .unwrap();
    }
    measure("register", phase);
    assert!(Instant::now() < due);
    let (rank, p99) = done.recv_timeout(Duration::from_secs(60)).unwrap();
    assert_eq!(rank, (n * 99).div_ceil(100));
    let last = if rank == n {
        p99
    } else {
        let (count, last) = done.recv_timeout(Duration::from_secs(60)).unwrap();
        assert_eq!(count, n);
        last
    };
    assert!(seen.iter().all(|flag| flag.load(Ordering::Relaxed)));
    assert_eq!(service.pending(), 0);
    println!(
        "{{\"stage\":\"host_burst_late\",\"p99_ms\":{:.3},\"last_ms\":{:.3}}}",
        (p99 - due).as_secs_f64() * 1000.0,
        (last - due).as_secs_f64() * 1000.0
    );
    service.shutdown();
}

fn callbacks(n: usize) {
    let mut service = ucell_timer::TimerService::start(n);
    let mut handles = Vec::with_capacity(n);
    measure("base", support::Metrics::start());
    let phase = support::Metrics::start();
    for _ in 0..n {
        handles.push(
            service
                .schedule(Duration::from_secs(3600), || panic!("early callback"))
                .unwrap(),
        );
    }
    assert_eq!(service.pending(), n);
    measure("register", phase);
    let phase = support::Metrics::start();
    thread::sleep(Duration::from_millis(support::option("--idle-ms", 2000)));
    measure("idle", phase);
    let phase = support::Metrics::start();
    for id in handles {
        assert!(service.cancel(id));
        assert!(!service.cancel(id));
    }
    assert_eq!(service.pending(), 0);
    measure("cancel_verify", phase);
    service.shutdown();
}

/// Keep the same registry, worker threads and one long-lived timer across all
/// rounds. Source IDs are deliberately reused to exercise ticket generation.
fn churn(n: usize, rounds: usize) {
    struct Unexpected;
    impl Runnable for Unexpected {
        fn run(&self, _: usize) -> bool {
            panic!("far-future timer ran during cancellation");
        }
    }
    let mut scheduler = Scheduler::new(2, 64);
    let registry = Arc::new(WaitRegistry::new(scheduler.handle(), n).unwrap());
    let mut driver = TimerDriver::start(&registry, Duration::from_millis(1), 256).unwrap();
    let code = Arc::new(CodeImage::new(1, [0; 32], 1, ()));
    let task: Arc<dyn Runnable> = Arc::new(Unexpected);
    let due = Instant::now() + Duration::from_secs(3600);
    let survivor = registry
        .register_timer(u64::MAX, code.clone(), task.clone(), due, None)
        .unwrap();
    let mut tickets = Vec::with_capacity(n - 1);
    let mut old_ticket = None;
    for round in 1..=rounds {
        println!("{{\"round\":{round}}}");
        let phase = support::Metrics::start();
        for id in 0..n - 1 {
            tickets.push(
                registry
                    .register_timer(id as u64, code.clone(), task.clone(), due, None)
                    .unwrap(),
            );
        }
        assert_eq!(registry.stats().pending, n);
        if let Some(stale) = old_ticket {
            assert!(!registry.discard(stale));
        }
        old_ticket = tickets.first().copied();
        measure("register", phase);
        let phase = support::Metrics::start();
        for ticket in tickets.drain(..) {
            assert!(registry.discard(ticket));
        }
        let stats = registry.stats();
        assert_eq!(
            (
                stats.registered,
                stats.pending,
                stats.ready,
                stats.deadline_entries
            ),
            (1, 1, 0, 1)
        );
        measure("cancel_verify", phase);
    }
    assert!(registry.discard(survivor));
    driver.stop();
    scheduler.shutdown();
}

fn main() {
    support::fail_fast();
    let mode = std::env::args().nth(1).unwrap_or_else(|| "same".into());
    let n = support::option("--count", 1_000_000) as usize;
    let producers = support::option("--producers", 1) as usize;
    assert!((2..=1_048_576).contains(&n) && (1..=n.min(128)).contains(&producers));
    println!("{{\"mode\":\"{mode}\",\"count\":{n},\"producers\":{producers}}}");
    if mode == "churn" {
        let rounds = support::option("--rounds", 10) as usize;
        assert!((1..=1000).contains(&rounds));
        churn(n, rounds);
        return;
    }
    if mode == "host-burst" {
        callback_burst(n);
        return;
    }
    if mode == "callbacks" {
        callbacks(n);
        return;
    }
    assert!(matches!(mode.as_str(), "same" | "spread" | "burst"));
    let burst = mode == "burst";
    let mut scheduler = Scheduler::new(2, 64);
    let registry = Arc::new(WaitRegistry::new(scheduler.handle(), n).unwrap());
    let mut driver = TimerDriver::start(&registry, Duration::from_millis(1), 256).unwrap();
    let code = Arc::new(CodeImage::new(1, [0; 32], 1, ()));
    let target = if burst { n } else { n / 2 };
    let job = Arc::new(Census {
        count: AtomicUsize::new(0),
        target,
        first: OnceLock::new(),
        last: OnceLock::new(),
        p99: OnceLock::new(),
    });
    let deadline = Instant::now() + Duration::from_secs(if burst { 5 } else { 3600 });
    measure("base", support::Metrics::start());
    let phase = support::Metrics::start();
    let chunks: Vec<_> = thread::scope(|scope| {
        let mut threads = Vec::new();
        for producer in 0..producers {
            let start = producer * n / producers;
            let end = (producer + 1) * n / producers;
            let (registry, code, job, mode) = (&registry, &code, &job, &mode);
            threads.push(scope.spawn(move || {
                let mut tickets = Vec::with_capacity(end - start);
                for id in start..end {
                    let at = if mode == "spread" {
                        deadline + Duration::from_nanos(((id as u64 * 31991) % n as u64) * 100)
                    } else {
                        deadline
                    };
                    tickets.push(
                        registry
                            .register_timer(id as u64, Arc::clone(code), job.clone(), at, None)
                            .unwrap(),
                    );
                }
                (start, tickets)
            }));
        }
        threads.into_iter().map(|t| t.join().unwrap()).collect()
    });
    measure("register", phase);
    assert_eq!(registry.stats().deadline_entries, n);
    assert!(
        Instant::now() < deadline,
        "registration exceeded real-time lead"
    );
    if !burst {
        let phase = support::Metrics::start();
        thread::sleep(Duration::from_millis(support::option("--idle-ms", 2000)));
        measure("idle", phase);
        let phase = support::Metrics::start();
        for (start, tickets) in &chunks {
            for (i, t) in tickets.iter().enumerate() {
                if (start + i) % 2 == 0 {
                    assert!(registry.discard(*t));
                }
            }
        }
        measure("cancel_half", phase);
        probes(&registry, &code);
    }
    // Hold one far-future timer across the drain to expose retained high-water storage.
    let survivor = (!burst).then(|| {
        registry
            .register_timer(
                u64::MAX - 1,
                Arc::clone(&code),
                job.clone(),
                deadline + Duration::from_secs(600),
                None,
            )
            .unwrap()
    });
    let phase = support::Metrics::start();
    if !burst {
        let now = deadline + Duration::from_secs(1);
        let mut expired = 0;
        loop {
            let batch = registry.expire_due(now, 256);
            if batch == 0 {
                break;
            }
            expired += batch;
        }
        assert_eq!(expired, target);
    }
    let timeout = Instant::now() + Duration::from_secs(60);
    while job.last.get().is_none() {
        assert!(
            Instant::now() < timeout,
            "scheduler did not complete all timers"
        );
        thread::sleep(Duration::from_millis(1));
    }
    measure("expire_and_dispatch", phase);
    if burst {
        let late = |stamp: &OnceLock<Instant>| {
            stamp
                .get()
                .unwrap()
                .checked_duration_since(deadline)
                .unwrap()
                .as_secs_f64()
                * 1000.0
        };
        println!(
            "{{\"stage\":\"burst_late\",\"first_ms\":{:.3},\"p99_ms\":{:.3},\"last_ms\":{:.3}}}",
            late(&job.first),
            late(&job.p99),
            late(&job.last)
        );
    }
    let phase = support::Metrics::start();
    for (start, tickets) in chunks {
        for (i, ticket) in tickets.into_iter().enumerate() {
            let id = start + i;
            if !burst && id % 2 == 0 {
                assert!(registry.take_ready(ticket).is_none());
            } else {
                let delivered = registry.take_ready(ticket).unwrap();
                assert_eq!(
                    (delivered.source, delivered.event),
                    (WaitSource::Timer(id as u64), WaitEvent::Timer)
                );
            }
        }
    }
    assert_eq!(registry.stats().registered, usize::from(survivor.is_some()));
    assert_eq!(job.count.load(Ordering::Acquire), target);
    measure("consume_verify", phase);
    if let Some(ticket) = survivor {
        assert!(registry.discard(ticket));
    }
    assert_eq!(registry.stats().registered, 0);
    driver.stop();
    scheduler.shutdown();
}
