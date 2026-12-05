//! Broad-deadline wheel differential tests and end-to-end TimerService callback delivery tests (T2.7).
use cel_timer::{wheel::HierarchicalWheel, TimerService};
use std::sync::{
    atomic::{AtomicBool, AtomicUsize, Ordering},
    mpsc, Arc,
};
use std::thread;
use std::time::{Duration, Instant};

struct DropCounter(Arc<AtomicUsize>);
impl Drop for DropCounter {
    fn drop(&mut self) {
        self.0.fetch_add(1, Ordering::AcqRel);
    }
}

/// Deterministic LCG so test failures are 100% reproducible.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        self.0
    }
}

#[test]
fn broad_multi_level_and_overflow_deadlines_match_reference_order() {
    let base = Instant::now();
    let span_ms: u64 = 1 << 24; // 4-level wheel span (64^4 ms)
    let mut wheel = HierarchicalWheel::new();
    let mut rng = Rng(0x2026_1205_0001);
    let mut handles = Vec::new();
    let mut expected = Vec::new();

    // Cover L0 (<64ms), L1 (<4096ms), L2 (<262144ms), L3 (<16777216ms), and 1x..4x overflow spans,
    // including sub-millisecond offsets and duplicate exact deadlines (FIFO).
    for id in 0..4096usize {
        let bucket = id % 7;
        let offset_ms = match bucket {
            0 => rng.next() % 64,                        // L0
            1 => 64 + (rng.next() % 4_032),              // L1
            2 => 4_096 + (rng.next() % 258_048),         // L2
            3 => 262_144 + (rng.next() % 16_515_072),    // L3
            4 => span_ms + (rng.next() % 100_000),       // 1x overflow
            5 => 3 * span_ms + (rng.next() % 500_000),   // 3x overflow
            _ => 0,                                      // zero-delay / exact tie
        };
        let sub_us = (rng.next() % 1000) * (u64::from(bucket != 6));
        let due = base + Duration::from_millis(offset_ms) + Duration::from_micros(sub_us);
        let h = wheel.insert(due, id);
        handles.push((h, due, id));
    }

    // Cancel ~30% across all levels before any expiry.
    let mut cancelled = vec![false; handles.len()];
    for &(h, _, id) in &handles {
        if id % 10 < 3 {
            assert_eq!(wheel.remove(h), Some(id));
            assert_eq!(wheel.remove(h), None);
            cancelled[id] = true;
        }
    }
    for &(_, due, id) in &handles {
        if !cancelled[id] {
            expected.push((due, id));
        }
    }
    expected.sort_unstable();

    let mut out = Vec::new();
    let mut idx = 0usize;
    while idx < expected.len() {
        let (due, id) = expected[idx];
        assert_eq!(wheel.next_due(), Some(due), "next_due mismatch at step {idx}");
        if due > base {
            // Never fire 1 ns early.
            assert_eq!(wheel.expire_due(due - Duration::from_nanos(1), 4, &mut out), 0);
        }
        assert_eq!(wheel.expire_due(due, 1, &mut out), 1);
        assert_eq!(out.pop(), Some(id), "delivery order mismatch at step {idx}");
        idx += 1;

        // Mid-flight re-insertion of a near deadline and an overflow deadline after cascading.
        if idx == 1000 {
            let extra_near = due + Duration::from_micros(250);
            let extra_far = base + Duration::from_millis(4 * span_ms + 77);
            let id_near = 100_000;
            let id_far = 100_001;
            wheel.insert(extra_near, id_near);
            wheel.insert(extra_far, id_far);
            expected.push((extra_near, id_near));
            expected.push((extra_far, id_far));
            expected[idx..].sort_unstable();
        }
    }
    assert!(wheel.is_empty());
    assert_eq!(wheel.next_due(), None);
}

#[test]
fn timer_service_broad_real_deadlines_with_captures_deliver_once_and_never_early() {
    let mut service = TimerService::start(512);
    let delays_ms = [0u64, 2, 5, 12, 25, 45, 75]; // spans L0 (0..45ms) and L1 (75ms)
    let per_bucket = 16usize;
    let total = delays_ms.len() * per_bucket;

    let drops = Arc::new(AtomicUsize::new(0));
    let seen: Arc<Vec<AtomicBool>> = Arc::new((0..total).map(|_| AtomicBool::new(false)).collect());
    let (tx, rx) = mpsc::channel();

    let mut id = 0usize;
    for &ms in &delays_ms {
        for _ in 0..per_bucket {
            let before = Instant::now();
            let delay = Duration::from_millis(ms);
            let payload = vec![id as u8; 64]; // non-zero heap capture
            let guard = DropCounter(Arc::clone(&drops));
            let seen_ref = Arc::clone(&seen);
            let tx_clone = tx.clone();
            let cur_id = id;
            service
                .schedule(delay, move || {
                    let fired = Instant::now();
                    assert_eq!(payload.len(), 64);
                    assert!(!seen_ref[cur_id].swap(true, Ordering::AcqRel));
                    let _keep_until_end = guard;
                    tx_clone.send((cur_id, before + delay, fired)).unwrap();
                })
                .unwrap();
            id += 1;
        }
    }
    drop(tx);

    let mut received = 0usize;
    while let Ok((cur_id, lower_due, fired)) = rx.recv_timeout(Duration::from_secs(5)) {
        assert!(
            fired >= lower_due,
            "timer {cur_id} fired early: fired={fired:?} < lower_due={lower_due:?}"
        );
        received += 1;
    }
    assert_eq!(received, total);
    assert!(seen.iter().all(|f| f.load(Ordering::Acquire)));
    assert_eq!(drops.load(Ordering::Acquire), total);
    assert_eq!(service.pending(), 0);
    service.shutdown();
}

#[test]
fn timer_service_reentrant_callback_schedule_and_cancel_do_not_deadlock() {
    let service = Arc::new(TimerService::start(64));
    let (tx, rx) = mpsc::channel();
    let victim_fired = Arc::new(AtomicBool::new(false));
    let victim_drops = Arc::new(AtomicUsize::new(0));

    let victim_flag = Arc::clone(&victim_fired);
    let victim_guard = DropCounter(Arc::clone(&victim_drops));
    let victim_id = service
        .schedule(Duration::from_secs(5), move || {
            let _g = victim_guard;
            victim_flag.store(true, Ordering::Release);
        })
        .unwrap();

    let svc = Arc::clone(&service);
    service
        .schedule(Duration::from_millis(2), move || {
            // Re-enter TimerService from inside a running callback: cancel victim and schedule follow-up.
            assert!(svc.cancel(victim_id));
            let tx2 = tx.clone();
            svc.schedule(Duration::from_millis(3), move || {
                tx2.send("followup").unwrap();
            })
            .unwrap();
        })
        .unwrap();

    assert_eq!(rx.recv_timeout(Duration::from_secs(3)).unwrap(), "followup");
    assert!(!victim_fired.load(Ordering::Acquire));
    assert_eq!(victim_drops.load(Ordering::Acquire), 1);

    // Shutdown with one pending captured timer verifies drop outside lock.
    let pending_drops = Arc::new(AtomicUsize::new(0));
    let g = DropCounter(Arc::clone(&pending_drops));
    service
        .schedule(Duration::from_secs(60), move || {
            let _g = g;
        })
        .unwrap();
    let mut owned = match Arc::try_unwrap(service) {
        Ok(s) => s,
        Err(_) => panic!("unique service owner"),
    };
    owned.shutdown();
    assert_eq!(pending_drops.load(Ordering::Acquire), 1);
}

#[test]
fn timer_service_concurrent_cancel_and_expiry_is_at_most_once() {
    let mut service = TimerService::start(2048);
    const N: usize = 256;
    let fired = Arc::new((0..N).map(|_| AtomicUsize::new(0)).collect::<Vec<_>>());
    let drops = Arc::new(AtomicUsize::new(0));
    let mut ids = Vec::with_capacity(N);

    for i in 0..N {
        let f = Arc::clone(&fired);
        let g = DropCounter(Arc::clone(&drops));
        let id = service
            .schedule(Duration::from_millis((i % 5) as u64), move || {
                let _g = g;
                f[i].fetch_add(1, Ordering::AcqRel);
            })
            .unwrap();
        ids.push(id);
    }

    let cancelled_flags: Vec<bool> = ids.into_iter().map(|id| service.cancel(id)).collect();
    // Wait long enough for any uncancelled short timers (<=4ms) to fire.
    let deadline = Instant::now() + Duration::from_secs(2);
    while service.pending() > 0 && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(5));
    }
    service.shutdown();

    for (i, was_cancelled) in cancelled_flags.into_iter().enumerate() {
        let count = fired[i].load(Ordering::Acquire);
        if was_cancelled {
            assert_eq!(count, 0, "cancelled timer {i} must never fire");
        } else {
            assert_eq!(count, 1, "uncancelled timer {i} must fire exactly once");
        }
    }
    assert_eq!(drops.load(Ordering::Acquire), N);
}
