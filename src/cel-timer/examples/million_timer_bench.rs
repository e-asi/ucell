use cel_timer::sharded::ShardedTimerService;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

fn read_proc_kb(field: &str) -> u64 {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    for line in status.lines() {
        if let Some(rest) = line.strip_prefix(field) {
            if let Some(val) = rest.split_whitespace().next() {
                if let Ok(kb) = val.parse::<u64>() {
                    return kb;
                }
            }
        }
    }
    0
}

fn read_cpu_ticks() -> (u64, u64) {
    let stat = std::fs::read_to_string("/proc/self/stat").unwrap_or_default();
    if let Some(rparen) = stat.rfind(')') {
        let fields: Vec<&str> = stat[rparen + 2..].split_whitespace().collect();
        let utime = fields
            .get(11)
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(0);
        let stime = fields
            .get(12)
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(0);
        return (utime, stime);
    }
    (0, 0)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mode = args.get(1).map(|s| s.as_str()).unwrap_or("long");
    let count: usize = args
        .get(2)
        .and_then(|s| s.parse().ok())
        .unwrap_or(1_000_000);
    let workers: usize = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(2);
    let clk_tck = 100.0_f64;

    match mode {
        "long" => {
            let rss_before = read_proc_kb("VmRSS:");
            let mut svc = ShardedTimerService::start_with_ticket_handler(
                workers,
                count + 1024,
                |_ticket| {},
            );
            let deadline = Instant::now() + Duration::from_secs(3600);
            let t0 = Instant::now();
            for i in 0..count {
                svc.schedule_ticket_at(i % workers, deadline, i as u64)
                    .expect("schedule long timer");
            }
            let sched_ms = t0.elapsed().as_secs_f64() * 1000.0;
            let rss_after = read_proc_kb("VmRSS:");
            let rss_delta_kb = rss_after.saturating_sub(rss_before);
            let bytes_per_timer = (rss_delta_kb as f64 * 1024.0) / count as f64;
            println!(
                "{{\"runtime\":\"ucell\",\"mode\":\"long_1h\",\"count\":{},\"workers\":{},\"schedule_ms\":{:.2},\"rss_before_mb\":{:.2},\"rss_after_mb\":{:.2},\"rss_delta_mb\":{:.2},\"bytes_per_timer\":{:.1}}}",
                count,
                workers,
                sched_ms,
                rss_before as f64 / 1024.0,
                rss_after as f64 / 1024.0,
                rss_delta_kb as f64 / 1024.0,
                bytes_per_timer,
            );
            svc.shutdown();
        }
        "zero" => {
            let fired = Arc::new(AtomicU64::new(0));
            let done = Arc::new((Mutex::new(false), Condvar::new()));
            let fired_cb = Arc::clone(&fired);
            let done_cb = Arc::clone(&done);
            let target = count as u64;
            let mut svc = ShardedTimerService::start_with_ticket_handler(
                workers,
                count + 1024,
                move |_ticket| {
                    if fired_cb.fetch_add(1, Ordering::Relaxed) + 1 == target {
                        let (lock, cv) = &*done_cb;
                        *lock.lock().unwrap() = true;
                        cv.notify_one();
                    }
                },
            );
            let (u0, s0) = read_cpu_ticks();
            let t0 = Instant::now();
            let now = Instant::now();
            for i in 0..count {
                svc.schedule_ticket_at(i % workers, now, i as u64)
                    .expect("schedule zero timer");
            }
            let sched_ms = t0.elapsed().as_secs_f64() * 1000.0;
            {
                let (lock, cv) = &*done;
                let mut finished = lock.lock().unwrap();
                while !*finished {
                    finished = cv.wait(finished).unwrap();
                }
            }
            let total_ms = t0.elapsed().as_secs_f64() * 1000.0;
            let (u1, s1) = read_cpu_ticks();
            let user_ms = (u1.saturating_sub(u0) as f64 / clk_tck) * 1000.0;
            let sys_ms = (s1.saturating_sub(s0) as f64 / clk_tck) * 1000.0;
            let cpu_ms = user_ms + sys_ms;
            let cpu_pct = if total_ms > 0.0 {
                cpu_ms / total_ms * 100.0
            } else {
                0.0
            };
            let hwm_mb = read_proc_kb("VmHWM:") as f64 / 1024.0;
            println!(
                "{{\"runtime\":\"ucell\",\"mode\":\"zero_0ms\",\"count\":{},\"workers\":{},\"schedule_ms\":{:.2},\"total_response_ms\":{:.2},\"timers_per_sec\":{:.0},\"cpu_user_ms\":{:.1},\"cpu_sys_ms\":{:.1},\"cpu_total_ms\":{:.1},\"avg_cpu_pct\":{:.1},\"rss_peak_mb\":{:.2}}}",
                count,
                workers,
                sched_ms,
                total_ms,
                count as f64 / (total_ms / 1000.0),
                user_ms,
                sys_ms,
                cpu_ms,
                cpu_pct,
                hwm_mb,
            );
            svc.shutdown();
        }
        "spread" => {
            let fired = Arc::new(AtomicU64::new(0));
            let done = Arc::new((Mutex::new(false), Condvar::new()));
            let fired_cb = Arc::clone(&fired);
            let done_cb = Arc::clone(&done);
            let target = count as u64;
            let mut svc = ShardedTimerService::start_with_ticket_handler(
                workers,
                count + 1024,
                move |_ticket| {
                    if fired_cb.fetch_add(1, Ordering::Relaxed) + 1 == target {
                        let (lock, cv) = &*done_cb;
                        *lock.lock().unwrap() = true;
                        cv.notify_one();
                    }
                },
            );
            let (u0, s0) = read_cpu_ticks();
            let t0 = Instant::now();
            let base = Instant::now();
            for i in 0..count {
                let delay_ms = 1000 + (i as u64 % 9001);
                svc.schedule_ticket_at(
                    i % workers,
                    base + Duration::from_millis(delay_ms),
                    i as u64,
                )
                .expect("schedule spread timer");
            }
            let sched_ms = t0.elapsed().as_secs_f64() * 1000.0;
            {
                let (lock, cv) = &*done;
                let mut finished = lock.lock().unwrap();
                while !*finished {
                    finished = cv.wait(finished).unwrap();
                }
            }
            let total_ms = t0.elapsed().as_secs_f64() * 1000.0;
            let (u1, s1) = read_cpu_ticks();
            let user_ms = (u1.saturating_sub(u0) as f64 / clk_tck) * 1000.0;
            let sys_ms = (s1.saturating_sub(s0) as f64 / clk_tck) * 1000.0;
            let cpu_ms = user_ms + sys_ms;
            let cpu_pct = if total_ms > 0.0 {
                cpu_ms / total_ms * 100.0
            } else {
                0.0
            };
            let hwm_mb = read_proc_kb("VmHWM:") as f64 / 1024.0;
            println!(
                "{{\"runtime\":\"ucell\",\"mode\":\"spread_1s_10s\",\"count\":{},\"workers\":{},\"schedule_ms\":{:.2},\"total_wall_ms\":{:.2},\"cpu_user_ms\":{:.1},\"cpu_sys_ms\":{:.1},\"cpu_total_ms\":{:.1},\"avg_cpu_pct\":{:.1},\"rss_peak_mb\":{:.2}}}",
                count,
                workers,
                sched_ms,
                total_ms,
                user_ms,
                sys_ms,
                cpu_ms,
                cpu_pct,
                hwm_mb,
            );
            svc.shutdown();
        }
        other => panic!("unknown mode: {other}"),
    }
}
