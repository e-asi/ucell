//! Measure the live footprint of a TimerService with zero-capture callbacks.
#[cfg(windows)]
mod windows {
    use cel_timer::TimerService;
    use std::ffi::c_void;
    use std::mem::size_of;
    use std::sync::mpsc;
    use std::time::Duration;

    const TIMERS: usize = 1_000_000;
    const BATCH: usize = 2_000;

    #[derive(Default)]
    #[repr(C)]
    struct MemoryCounters {
        size: u32,
        page_faults: u32,
        peak_working_set: usize,
        working_set: usize,
        quota_peak_paged: usize,
        quota_paged: usize,
        quota_peak_nonpaged: usize,
        quota_nonpaged: usize,
        commit: usize,
        peak_commit: usize,
        private_usage: usize,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcess() -> *mut c_void;
        fn GetCurrentProcessorNumber() -> u32;
        fn GetActiveProcessorGroupCount() -> u16;
        fn SetProcessAffinityMask(process: *mut c_void, mask: usize) -> i32;
        fn GetProcessAffinityMask(
            process: *mut c_void,
            mask: *mut usize,
            system: *mut usize,
        ) -> i32;
        fn K32GetProcessMemoryInfo(
            process: *mut c_void,
            counters: *mut MemoryCounters,
            size: u32,
        ) -> i32;
    }

    fn memory() -> MemoryCounters {
        let size = size_of::<MemoryCounters>() as u32;
        let mut counters = MemoryCounters {
            size,
            ..Default::default()
        };
        assert_ne!(
            unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut counters, size) },
            0
        );
        assert!(counters.peak_working_set >= counters.working_set);
        assert!(counters.peak_commit >= counters.private_usage);
        counters
    }

    fn early_callback() {
        panic!("a far-future callback fired during the memory measurement");
    }

    pub fn run() {
        let cpu: u32 = std::env::args().nth(1).expect("CPU index").parse().unwrap();
        assert!(cpu < usize::BITS);
        let desired = 1usize << cpu;
        let (mut current, mut allowed) = (0, 0);
        unsafe {
            assert_eq!(GetActiveProcessorGroupCount(), 1);
            let process = GetCurrentProcess();
            assert_ne!(SetProcessAffinityMask(process, desired), 0);
            assert_ne!(
                GetProcessAffinityMask(process, &mut current, &mut allowed),
                0
            );
            assert_eq!(current, desired);
            assert_eq!(GetCurrentProcessorNumber(), cpu);
        }

        // Warm the worker and Windows timer APIs in a separate service so
        // the measured empty service still has an unused wheel.
        let mut warm = TimerService::start(1);
        let (tx, rx) = mpsc::channel();
        warm.schedule(Duration::ZERO, move || {
            tx.send(unsafe { GetCurrentProcessorNumber() }).unwrap();
        })
        .unwrap();
        assert_eq!(rx.recv_timeout(Duration::from_secs(3)).unwrap(), cpu);
        warm.shutdown();
        drop(warm);
        drop(rx);
        let _ = memory();

        let mut service = TimerService::start(TIMERS);
        std::thread::sleep(Duration::from_millis(30));
        assert_eq!(service.pending(), 0);
        let empty = memory();
        let full_delay = Duration::from_secs(3600);
        let callback = early_callback;
        assert_eq!(std::mem::size_of_val(&callback), 0);
        for _ in 0..TIMERS / BATCH {
            for _ in 0..BATCH {
                service.schedule(full_delay, callback).unwrap();
            }
        }
        assert_eq!(service.pending(), TIMERS);
        assert_eq!(unsafe { GetCurrentProcessorNumber() }, cpu);
        let full = memory();
        assert!(full.peak_commit > empty.peak_commit);
        assert!(full.peak_working_set > empty.peak_working_set);
        // Shutdown drains into temporary storage. Snapshot while every timer
        // is still active, before that separate lifecycle phase.
        service.shutdown();
        assert_eq!(service.pending(), 0);
        println!(
            concat!(
                r#"{{"cpu":{},"batch":{},"active":{},"callback_capture_bytes":0,"#,
                r#""empty_commit":{},"empty_working_set":{},"#,
                r#""empty_peak_commit":{},"empty_peak_working_set":{},"#,
                r#""full_commit":{},"full_working_set":{},"#,
                r#""peak_commit":{},"peak_working_set":{},"#,
                r#""peak_commit_delta":{},"peak_working_set_delta":{},"verified":true}}"#
            ),
            cpu,
            BATCH,
            TIMERS,
            empty.private_usage,
            empty.working_set,
            empty.peak_commit,
            empty.peak_working_set,
            full.private_usage,
            full.working_set,
            full.peak_commit,
            full.peak_working_set,
            full.peak_commit - empty.private_usage,
            full.peak_working_set - empty.working_set,
        );
    }
}

#[cfg(windows)]
fn main() {
    windows::run();
}

#[cfg(not(windows))]
fn main() {
    panic!("this benchmark uses Windows process peak-memory counters");
}
