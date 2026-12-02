#![allow(dead_code)]
// Host executables choose their allocator; library users retain that choice.
// The Rust reference and ucell benchmarks deliberately use the same policy.
#[cfg(not(feature = "system-allocator"))]
#[global_allocator]
static ALLOCATOR: ucell_allocator::RuntimeAllocator = ucell_allocator::RuntimeAllocator;
use std::time::{Duration, Instant};
pub fn fail_fast() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        previous(info);
        std::process::exit(1);
    }));
}
pub fn option(name: &str, default: u64) -> u64 {
    let args = std::env::args().collect::<Vec<_>>();
    args.windows(2)
        .find(|args| args[0] == name)
        .map(|args| args[1].parse().expect("numeric benchmark option"))
        .unwrap_or(default)
}
pub fn percentile(sorted: &[u64], percent: usize) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    sorted[((sorted.len() * percent).div_ceil(100))
        .saturating_sub(1)
        .min(sorted.len() - 1)] as f64
        / 1000.0
}
pub struct Metrics {
    cpu: Option<f64>,
    cycles: Option<u64>,
    started: Instant,
}
impl Metrics {
    pub fn start() -> Self {
        Self {
            cpu: process().0,
            cycles: cycles(),
            started: Instant::now(),
        }
    }
    pub fn finish(self) -> (Duration, Option<f64>, Option<usize>, Option<u64>) {
        let wall = self.started.elapsed();
        let (cpu, rss) = process();
        (
            wall,
            cpu.zip(self.cpu)
                .map(|(a, b)| (a - b).max(0.0))
                .filter(|v| *v > 0.0),
            rss,
            cycles().zip(self.cycles).map(|(a, b)| a.saturating_sub(b)),
        )
    }
}
#[cfg(not(windows))]
fn cycles() -> Option<u64> {
    None
}
#[cfg(windows)]
fn cycles() -> Option<u64> {
    use std::ffi::c_void;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcess() -> *mut c_void;
        fn QueryProcessCycleTime(process: *mut c_void, cycles: *mut u64) -> i32;
    }
    let mut count = 0;
    unsafe { (QueryProcessCycleTime(GetCurrentProcess(), &mut count) != 0).then_some(count) }
}
pub fn number(value: Option<f64>) -> String {
    value
        .map(|v| format!("{v:.6}"))
        .unwrap_or_else(|| "null".into())
}
pub fn memory(value: Option<usize>) -> String {
    value
        .map(|v| v.to_string())
        .unwrap_or_else(|| "null".into())
}
#[cfg(target_os = "linux")]
fn process() -> (Option<f64>, Option<usize>) {
    let rss = std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|status| {
            let mut fields = status
                .lines()
                .find_map(|line| line.strip_prefix("VmRSS:"))?
                .split_whitespace();
            let kib: usize = fields.next()?.parse().ok()?;
            if fields.next()? != "kB" {
                return None;
            }
            kib.checked_mul(1024)
        });
    (None, rss)
}
#[cfg(not(any(windows, target_os = "linux")))]
fn process() -> (Option<f64>, Option<usize>) {
    (None, None)
}
#[cfg(windows)]
fn process() -> (Option<f64>, Option<usize>) {
    use std::ffi::c_void;
    #[repr(C)]
    #[derive(Default)]
    struct Time {
        low: u32,
        high: u32,
    }
    impl Time {
        fn seconds(&self) -> f64 {
            ((u64::from(self.high) << 32) | u64::from(self.low)) as f64 / 10_000_000.0
        }
    }
    #[repr(C)]
    #[derive(Default)]
    struct Memory {
        size: u32,
        faults: u32,
        peak: usize,
        working: usize,
        quota_peak_paged: usize,
        quota_paged: usize,
        quota_peak_nonpaged: usize,
        quota_nonpaged: usize,
        pagefile: usize,
        peak_pagefile: usize,
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcess() -> *mut c_void;
        fn GetProcessTimes(
            process: *mut c_void,
            created: *mut Time,
            exited: *mut Time,
            kernel: *mut Time,
            user: *mut Time,
        ) -> i32;
        fn K32GetProcessMemoryInfo(process: *mut c_void, memory: *mut Memory, size: u32) -> i32;
    }
    let (mut created, mut exited, mut kernel, mut user) = (
        Time::default(),
        Time::default(),
        Time::default(),
        Time::default(),
    );
    let mut memory = Memory {
        size: std::mem::size_of::<Memory>() as u32,
        ..Default::default()
    };
    // Documented process-local Win32 queries. No pointers outlive this call.
    unsafe {
        let process = GetCurrentProcess();
        let cpu = (GetProcessTimes(process, &mut created, &mut exited, &mut kernel, &mut user)
            != 0)
            .then(|| kernel.seconds() + user.seconds());
        let rss = (K32GetProcessMemoryInfo(process, &mut memory, memory.size) != 0)
            .then_some(memory.working);
        (cpu, rss)
    }
}
