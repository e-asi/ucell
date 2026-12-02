//! Read worker CPU clocks on demand; task execution needs no timing hooks.
#[cfg(windows)]
mod platform {
    use std::{
        os::windows::io::{AsRawHandle, BorrowedHandle, OwnedHandle},
        thread::JoinHandle,
    };
    pub struct Clock(Option<OwnedHandle>);
    impl Clock {
        pub fn new(worker: &JoinHandle<()>) -> Self {
            // The JoinHandle owns this live thread handle throughout the duplication.
            Self(
                unsafe { BorrowedHandle::borrow_raw(worker.as_raw_handle()) }
                    .try_clone_to_owned()
                    .ok(),
            )
        }
        pub fn micros(&self) -> Option<u64> {
            #[repr(C)]
            #[derive(Default, Copy, Clone)]
            struct Time {
                lo: u32,
                hi: u32,
            }
            #[link(name = "kernel32")]
            unsafe extern "system" {
                fn GetThreadTimes(
                    h: *mut std::ffi::c_void,
                    c: *mut Time,
                    e: *mut Time,
                    k: *mut Time,
                    u: *mut Time,
                ) -> i32;
            }
            let mut t = [Time::default(); 4];
            let [c, e, k, u] = &mut t;
            let ticks = |t: Time| (u64::from(t.hi) << 32) | u64::from(t.lo);
            (unsafe { GetThreadTimes(self.0.as_ref()?.as_raw_handle(), c, e, k, u) } != 0)
                .then(|| (ticks(*k) + ticks(*u)) / 10)
        }
    }
}
#[cfg(target_os = "linux")]
mod platform {
    use std::{os::unix::thread::JoinHandleExt, thread::JoinHandle};
    pub struct Clock(Option<libc::clockid_t>);
    impl Clock {
        pub fn new(worker: &JoinHandle<()>) -> Self {
            let mut id = 0;
            Self(
                (unsafe { libc::pthread_getcpuclockid(worker.as_pthread_t(), &mut id) } == 0)
                    .then_some(id),
            )
        }
        pub fn micros(&self) -> Option<u64> {
            let mut t = std::mem::MaybeUninit::uninit();
            if unsafe { libc::clock_gettime(self.0?, t.as_mut_ptr()) } != 0 {
                return None;
            }
            let t = unsafe { t.assume_init() };
            Some(t.tv_sec as u64 * 1_000_000 + t.tv_nsec as u64 / 1000)
        }
    }
}
#[cfg(not(any(target_os = "linux", windows)))]
mod platform {
    pub struct Clock;
    impl Clock {
        pub fn new(_: &std::thread::JoinHandle<()>) -> Self {
            Self
        }
        pub fn micros(&self) -> Option<u64> {
            None
        }
    }
}
pub(super) use platform::Clock;
