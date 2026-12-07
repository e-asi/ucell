//! Process-wide OS counters, read only for the active system/load/memory view.
#[derive(Default)]
pub(super) struct Host {
    pub rss: Option<u64>,
    pub peak: Option<u64>,
    pub commit: Option<u64>,
    pub cpu_us: Option<u64>,
    pub read: Option<u64>,
    pub write: Option<u64>,
}
#[cfg(windows)]
pub(super) fn sample() -> Host {
    use std::{ffi::c_void, mem::size_of};
    #[repr(C)]
    #[derive(Default)]
    struct Memory {
        size: u32,
        faults: u32,
        peak: usize,
        rss: usize,
        paged_peak: usize,
        paged: usize,
        nonpaged_peak: usize,
        nonpaged: usize,
        pagefile: usize,
        pagefile_peak: usize,
        private: usize,
    }
    #[repr(C)]
    #[derive(Default, Clone, Copy)]
    struct FileTime {
        lo: u32,
        hi: u32,
    }
    impl FileTime {
        fn ticks(self) -> u64 {
            (u64::from(self.hi) << 32) | u64::from(self.lo)
        }
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcess() -> *mut c_void;
        fn GetProcessTimes(
            p: *mut c_void,
            c: *mut FileTime,
            e: *mut FileTime,
            k: *mut FileTime,
            u: *mut FileTime,
        ) -> i32;
        fn GetProcessIoCounters(p: *mut c_void, c: *mut [u64; 6]) -> i32;
        fn K32GetProcessMemoryInfo(p: *mut c_void, m: *mut Memory, n: u32) -> i32;
    }
    let mut h = Host::default();
    let mut m = Memory {
        size: size_of::<Memory>() as u32,
        ..Default::default()
    };
    let mut times = [FileTime::default(); 4];
    let [c, e, k, u] = &mut times;
    let mut io = [0u64; 6];
    // The pseudo-handle is process-local. Win32 writes into these stack-owned C layouts.
    unsafe {
        let p = GetCurrentProcess();
        if GetProcessTimes(p, c, e, k, u) != 0 {
            h.cpu_us = Some((k.ticks() + u.ticks()) / 10);
        }
        if GetProcessIoCounters(p, &mut io) != 0 {
            h.read = Some(io[3]);
            h.write = Some(io[4]);
        }
        if K32GetProcessMemoryInfo(p, &mut m, m.size) != 0 {
            h.rss = Some(m.rss as u64);
            h.peak = Some(m.peak as u64);
            h.commit = Some(m.private as u64);
        }
    }
    h
}
#[cfg(unix)]
pub(super) fn sample() -> Host {
    let mut h = Host::default();
    let mut usage = std::mem::MaybeUninit::uninit();
    if unsafe { libc::getrusage(libc::RUSAGE_SELF, usage.as_mut_ptr()) } == 0 {
        let u = unsafe { usage.assume_init() };
        let us = |t: libc::timeval| t.tv_sec as u64 * 1_000_000 + t.tv_usec as u64;
        h.cpu_us = Some(us(u.ru_utime) + us(u.ru_stime));
        h.peak = Some(u.ru_maxrss as u64 * if cfg!(target_os = "macos") { 1 } else { 1024 });
    }
    #[cfg(target_os = "macos")]
    {
        let mut info = std::mem::MaybeUninit::<libc::rusage_info_v2>::uninit();
        // proc_pid_rusage writes exactly the requested version of the SDK structure.
        if unsafe {
            libc::proc_pid_rusage(
                libc::getpid(),
                libc::RUSAGE_INFO_V2,
                info.as_mut_ptr().cast(),
            )
        } == 0
        {
            let info = unsafe { info.assume_init() };
            h.rss = Some(info.ri_resident_size);
            h.read = Some(info.ri_diskio_bytesread);
            h.write = Some(info.ri_diskio_byteswritten);
        }
    }
    #[cfg(target_os = "linux")]
    {
        fn field(text: &str, name: &str) -> Option<u64> {
            text.lines()
                .find_map(|l| l.strip_prefix(name))?
                .split_whitespace()
                .next()?
                .parse()
                .ok()
        }
        if let Ok(s) = std::fs::read_to_string("/proc/self/status") {
            h.rss = field(&s, "VmRSS:").map(|n| n * 1024);
            h.commit = field(&s, "RssAnon:")
                .or_else(|| field(&s, "VmData:"))
                .map(|n| n * 1024);
        }
        if let Ok(s) = std::fs::read_to_string("/proc/self/io") {
            h.read = field(&s, "rchar:");
            h.write = field(&s, "wchar:");
        }
    }
    h
}
#[cfg(not(any(unix, windows)))]
pub(super) fn sample() -> Host {
    Host::default()
}
