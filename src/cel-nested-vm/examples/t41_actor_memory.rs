//! T4.1 Actor hot/cold layout verification, 100k idle Actor memory delta, and wake P99.

use cel_code_lifetime::CodeImage;
use cel_nested_vm::scheduled_actor::{Config, ScheduledActor, Service};
use cel_runtime::Vm;
use celc_mir::sum_layout::Value;
use celc_parser::parse;
use std::mem::size_of;
use std::sync::Arc;
use std::time::{Duration, Instant};

#[cfg(windows)]
fn process_memory() -> (usize, usize) {
    #[repr(C)]
    struct ProcessMemoryCountersEx {
        cb: u32,
        page_fault_count: u32,
        peak_working_set_size: usize,
        working_set_size: usize,
        quota_peak_paged_pool_usage: usize,
        quota_paged_pool_usage: usize,
        quota_peak_non_paged_pool_usage: usize,
        quota_non_paged_pool_usage: usize,
        pagefile_usage: usize,
        peak_pagefile_usage: usize,
        private_usage: usize,
    }
    #[link(name = "psapi")]
    unsafe extern "system" {
        fn K32GetProcessMemoryInfo(
            process: *mut core::ffi::c_void,
            counters: *mut ProcessMemoryCountersEx,
            cb: u32,
        ) -> i32;
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcess() -> *mut core::ffi::c_void;
    }
    let mut c: ProcessMemoryCountersEx = unsafe { std::mem::zeroed() };
    c.cb = size_of::<ProcessMemoryCountersEx>() as u32;
    let ok = unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb) };
    assert_ne!(ok, 0, "K32GetProcessMemoryInfo failed");
    (c.private_usage, c.working_set_size)
}

#[cfg(not(windows))]
fn process_memory() -> (usize, usize) {
    (0, 0)
}

fn main() {
    let hot_bytes = size_of::<ScheduledActor>();
    let source = r#"
        actor IdlePing {
            on Ping(x: u64) -> u64 { return x + 1; }
        }
    "#;
    let ast = parse(source).unwrap();
    let plan = Arc::new(cel_nested_vm::async_actor::Plan::compile(&ast, "IdlePing", 1).unwrap());
    let image = Arc::new(CodeImage::new(1, [0; 32], 1, ()));

    let count = 100_000usize;
    let mut vm = Vm::new(2, 64).unwrap();
    let service = Service::attach(
        &vm,
        Config {
            max_actors: count + 16,
            ..Default::default()
        },
    )
    .unwrap();

    // Warm up one actor first so one-time runtime/allocator state is in baseline.
    let ping_id = plan.contract().handlers[0].id;
    let probe = service.spawn(Arc::clone(&plan), Arc::clone(&image), 16).unwrap();
    let call = probe.try_call(ping_id, vec![Value::U64(41)]).unwrap();
    let _ = call.receiver().recv_timeout(Duration::from_secs(5)).unwrap().unwrap();

    // Measure wake P99 on an idle actor (2000 sequential calls).
    let mut wake_ns = Vec::with_capacity(2000);
    for i in 0..2000u64 {
        let t0 = Instant::now();
        let c = probe.try_call(ping_id, vec![Value::U64(i)]).unwrap();
        let _ = c.receiver().recv_timeout(Duration::from_secs(5)).unwrap().unwrap();
        wake_ns.push(t0.elapsed().as_nanos() as u64);
    }
    wake_ns.sort_unstable();
    let wake_p50_us = wake_ns[1000] as f64 / 1000.0;
    let wake_p99_us = wake_ns[1979] as f64 / 1000.0;

    // Measure 100,000 idle Actors memory delta.
    let (base_priv, base_ws) = process_memory();
    let t0 = Instant::now();
    let mut actors = Vec::with_capacity(count);
    for _ in 0..count {
        actors.push(service.spawn(Arc::clone(&plan), Arc::clone(&image), 16).unwrap());
    }
    let spawn_ms = t0.elapsed().as_secs_f64() * 1000.0;
    let (full_priv, full_ws) = process_memory();

    let delta_priv = full_priv.saturating_sub(base_priv);
    let delta_ws = full_ws.saturating_sub(base_ws);
    println!(
        "{{\"scheduled_actor_bytes\":{hot_bytes},\"count\":{count},\"spawn_ms\":{spawn_ms:.2},\"delta_private_bytes\":{delta_priv},\"bytes_per_actor_private\":{:.1},\"delta_ws_bytes\":{delta_ws},\"bytes_per_actor_ws\":{:.1},\"wake_p50_us\":{wake_p50_us:.2},\"wake_p99_us\":{wake_p99_us:.2}}}",
        delta_priv as f64 / count as f64,
        delta_ws as f64 / count as f64
    );

    drop(actors);
    service.shutdown();
    vm.shutdown();
}
