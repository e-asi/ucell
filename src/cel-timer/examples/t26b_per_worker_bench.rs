//! T2.6b Per-Worker (ShardedTimerService) vs Global (TimerService) benchmark:
//! 1. 1/2/4/8-thread schedule+cancel throughput (Mops/s)
//! 2. Cross-core cancel latency (median & P99 ns/op)
//! 3. Real-clock 2ms expiry error P99 (us) across 4 workers

use cel_timer::sharded::ShardedTimerService;
use cel_timer::TimerService;
use std::sync::{mpsc, Barrier};
use std::thread;
use std::time::{Duration, Instant};

fn bench_global_throughput(threads: usize, pairs_per_thread: usize) -> f64 {
    let mut svc = TimerService::start(threads * 1024 + 1024);
    let barrier = Barrier::new(threads);
    let start = Instant::now();
    let elapsed = thread::scope(|s| {
        let svc_ref = &svc;
        let bar = &barrier;
        let mut hs = Vec::with_capacity(threads);
        for _ in 0..threads {
            hs.push(s.spawn(move || {
                bar.wait();
                let t0 = Instant::now();
                for _ in 0..pairs_per_thread {
                    let id = svc_ref.schedule(Duration::from_secs(60), || {}).unwrap();
                    assert!(svc_ref.cancel(id));
                }
                t0.elapsed()
            }));
        }
        hs.into_iter().map(|h| h.join().unwrap()).max().unwrap()
    });
    let _ = start;
    svc.shutdown();
    let total_ops = (threads * pairs_per_thread * 2) as f64;
    total_ops / elapsed.as_secs_f64() / 1e6
}

fn bench_sharded_throughput(threads: usize, pairs_per_thread: usize) -> f64 {
    let mut svc = ShardedTimerService::start(threads, threads * 1024 + 1024);
    let barrier = Barrier::new(threads);
    let elapsed = thread::scope(|s| {
        let svc_ref = &svc;
        let bar = &barrier;
        let mut hs = Vec::with_capacity(threads);
        for w in 0..threads {
            hs.push(s.spawn(move || {
                bar.wait();
                let t0 = Instant::now();
                for _ in 0..pairs_per_thread {
                    let id = svc_ref
                        .schedule_on(w, Duration::from_secs(60), || {})
                        .unwrap();
                    assert!(svc_ref.cancel(id));
                }
                t0.elapsed()
            }));
        }
        hs.into_iter().map(|h| h.join().unwrap()).max().unwrap()
    });
    svc.shutdown();
    let total_ops = (threads * pairs_per_thread * 2) as f64;
    total_ops / elapsed.as_secs_f64() / 1e6
}

fn percentile_u64(sorted: &[u64], pct: f64) -> u64 {
    let rank = ((sorted.len() as f64) * pct).ceil().max(1.0) as usize - 1;
    sorted[rank.min(sorted.len() - 1)]
}

fn bench_cross_core_cancel(sharded: bool, count: usize) -> (u64, u64) {
    if sharded {
        let mut svc = ShardedTimerService::start(8, count + 64);
        let ids: Vec<_> = (0..count)
            .map(|_| svc.schedule_on(0, Duration::from_secs(60), || {}).unwrap())
            .collect();
        let svc_ref = &svc;
        let mut lat_ns = thread::scope(|s| {
            s.spawn(move || {
                let mut v = Vec::with_capacity(count);
                for id in ids {
                    let t0 = Instant::now();
                    assert!(svc_ref.cancel(id));
                    v.push(t0.elapsed().as_nanos() as u64);
                }
                v
            })
            .join()
            .unwrap()
        });
        svc.shutdown();
        lat_ns.sort_unstable();
        (percentile_u64(&lat_ns, 0.50), percentile_u64(&lat_ns, 0.99))
    } else {
        let mut svc = TimerService::start(count + 64);
        let ids: Vec<_> = (0..count)
            .map(|_| svc.schedule(Duration::from_secs(60), || {}).unwrap())
            .collect();
        let svc_ref = &svc;
        let mut lat_ns = thread::scope(|s| {
            s.spawn(move || {
                let mut v = Vec::with_capacity(count);
                for id in ids {
                    let t0 = Instant::now();
                    assert!(svc_ref.cancel(id));
                    v.push(t0.elapsed().as_nanos() as u64);
                }
                v
            })
            .join()
            .unwrap()
        });
        svc.shutdown();
        lat_ns.sort_unstable();
        (percentile_u64(&lat_ns, 0.50), percentile_u64(&lat_ns, 0.99))
    }
}

fn bench_expiry_p99(sharded: bool, count: usize) -> (f64, f64, f64) {
    let mut late_ns = Vec::with_capacity(count);
    let delay = Duration::from_millis(2);
    if sharded {
        let mut svc = ShardedTimerService::start(4, 128);
        let far = svc.schedule_on(0, Duration::from_secs(60), || {}).unwrap();
        let (tx, rx) = mpsc::sync_channel(1);
        for i in 0..count {
            let tx = tx.clone();
            let before = Instant::now();
            svc.schedule_on(i % 4, delay, move || {
                tx.send(Instant::now()).unwrap();
            })
            .unwrap();
            let fired = rx.recv_timeout(Duration::from_secs(2)).unwrap();
            let due_lower = before + delay;
            assert!(fired >= due_lower, "sharded timer fired early");
            late_ns.push((fired - due_lower).as_nanos() as u64);
        }
        assert!(svc.cancel(far));
        svc.shutdown();
    } else {
        let mut svc = TimerService::start(128);
        let far = svc.schedule(Duration::from_secs(60), || {}).unwrap();
        let (tx, rx) = mpsc::sync_channel(1);
        for _ in 0..count {
            let tx = tx.clone();
            let before = Instant::now();
            svc.schedule(delay, move || {
                tx.send(Instant::now()).unwrap();
            })
            .unwrap();
            let fired = rx.recv_timeout(Duration::from_secs(2)).unwrap();
            let due_lower = before + delay;
            assert!(fired >= due_lower, "global timer fired early");
            late_ns.push((fired - due_lower).as_nanos() as u64);
        }
        assert!(svc.cancel(far));
        svc.shutdown();
    }
    late_ns.sort_unstable();
    (
        percentile_u64(&late_ns, 0.50) as f64 / 1000.0,
        percentile_u64(&late_ns, 0.99) as f64 / 1000.0,
        *late_ns.last().unwrap() as f64 / 1000.0,
    )
}

fn median(vals: &mut [f64]) -> f64 {
    vals.sort_by(|a, b| a.total_cmp(b));
    let mid = vals.len() / 2;
    if vals.len() % 2 == 1 {
        vals[mid]
    } else {
        (vals[mid - 1] + vals[mid]) / 2.0
    }
}

fn main() {
    let pairs = 50_000;
    let trials = 5;
    println!("{{");
    println!("  \"throughput_mops_per_sec\": [");
    for (idx, &threads) in [1usize, 2, 4, 8].iter().enumerate() {
        let mut g_vals = Vec::with_capacity(trials);
        let mut s_vals = Vec::with_capacity(trials);
        for t in 0..trials {
            if t % 2 == 0 {
                g_vals.push(bench_global_throughput(threads, pairs));
                s_vals.push(bench_sharded_throughput(threads, pairs));
            } else {
                s_vals.push(bench_sharded_throughput(threads, pairs));
                g_vals.push(bench_global_throughput(threads, pairs));
            }
        }
        let g_med = median(&mut g_vals);
        let s_med = median(&mut s_vals);
        let comma = if idx < 3 { "," } else { "" };
        println!(
            "    {{\"threads\":{threads},\"global_mops\":{g_med:.2},\"sharded_mops\":{s_med:.2},\"speedup\":{:.2}}}{comma}",
            s_med / g_med
        );
    }
    println!("  ],");

    let (gc_p50, gc_p99) = bench_cross_core_cancel(false, 2000);
    let (sc_p50, sc_p99) = bench_cross_core_cancel(true, 2000);
    println!(
        "  \"cross_core_cancel_ns\": {{\"global_p50\":{gc_p50},\"global_p99\":{gc_p99},\"sharded_p50\":{sc_p50},\"sharded_p99\":{sc_p99}}},"
    );

    let (ge_p50, ge_p99, ge_max) = bench_expiry_p99(false, 500);
    let (se_p50, se_p99, se_max) = bench_expiry_p99(true, 500);
    println!(
        "  \"expiry_2ms_us\": {{\"samples\":500,\"global_p50\":{ge_p50:.1},\"global_p99\":{ge_p99:.1},\"global_max\":{ge_max:.1},\"sharded_p50\":{se_p50:.1},\"sharded_p99\":{se_p99:.1},\"sharded_max\":{se_max:.1}}}"
    );
    println!("}}");
}
