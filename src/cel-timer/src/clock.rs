//! Interruptible monotonic deadline sleeps. Each parker has a single waiting
//! thread and any number of notifiers. Notifications coalesce and are retained
//! when they arrive between checking a deadline and entering the OS wait.
use std::sync::{Condvar, Mutex};
use std::time::Instant;

pub struct DeadlineParker {
    #[cfg(windows)]
    native: Option<windows::Parker>,
    notified: Mutex<bool>,
    wake: Condvar,
}

impl Default for DeadlineParker {
    fn default() -> Self {
        Self {
            #[cfg(windows)]
            native: windows::Parker::new(),
            notified: Mutex::new(false),
            wake: Condvar::new(),
        }
    }
}

impl DeadlineParker {
    pub fn notify(&self) {
        #[cfg(windows)]
        if let Some(native) = &self.native {
            native.notify();
            return;
        }
        *self.notified.lock().unwrap_or_else(|p| p.into_inner()) = true;
        self.wake.notify_one();
    }
    /// Always recheck the deadline and stop condition after waking.
    pub fn wait_until(&self, until: Option<Instant>) {
        let timeout = until.map(|at| at.saturating_duration_since(Instant::now()));
        #[cfg(windows)]
        if let Some(native) = &self.native {
            native.wait(timeout);
            return;
        }
        let mut flag = self.notified.lock().unwrap_or_else(|p| p.into_inner());
        if !*flag {
            flag = match timeout {
                Some(delay) => {
                    self.wake
                        .wait_timeout(flag, delay)
                        .unwrap_or_else(|p| p.into_inner())
                        .0
                }
                None => self.wake.wait(flag).unwrap_or_else(|p| p.into_inner()),
            };
        }
        *flag = false;
    }
}

#[cfg(windows)]
mod windows {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use std::ptr;
    use std::time::Duration;
    use windows_sys::Win32::Foundation::WAIT_OBJECT_0;
    use windows_sys::Win32::System::Threading::{
        CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, CancelWaitableTimer, CreateEventW,
        CreateWaitableTimerExW, INFINITE, SYNCHRONIZATION_SYNCHRONIZE, SetEvent, SetWaitableTimer,
        TIMER_MODIFY_STATE, WaitForMultipleObjects, WaitForSingleObject,
    };

    pub(super) struct Parker {
        event: OwnedHandle,
        timer: Option<OwnedHandle>,
    }

    impl Parker {
        pub(super) fn new() -> Option<Self> {
            // Both unnamed kernel objects belong only to this driver. An
            // auto-reset event retains a notification sent before wait().
            unsafe {
                let event = CreateEventW(ptr::null(), 0, 0, ptr::null());
                if event.is_null() {
                    return None;
                }
                let timer = CreateWaitableTimerExW(
                    ptr::null(),
                    ptr::null(),
                    CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
                    TIMER_MODIFY_STATE | SYNCHRONIZATION_SYNCHRONIZE,
                );
                Some(Self {
                    event: OwnedHandle::from_raw_handle(event),
                    timer: (!timer.is_null()).then(|| OwnedHandle::from_raw_handle(timer)),
                })
            }
        }
        pub(super) fn notify(&self) {
            // The caller holds a live reference throughout the OS call.
            unsafe {
                SetEvent(self.event.as_raw_handle());
            }
        }
        pub(super) fn wait(&self, timeout: Option<Duration>) {
            let event = self.event.as_raw_handle();
            let Some(delay) = timeout else {
                unsafe {
                    WaitForSingleObject(event, INFINITE);
                }
                return;
            };
            if delay.is_zero() {
                return;
            }
            if let Some(timer) = &self.timer {
                // Relative due times are negative 100 ns units. Round up and
                // recheck Instant after every wake, including unrelated signals.
                let relative = -(delay.as_nanos().div_ceil(100).min(i64::MAX as u128) as i64);
                let handle = timer.as_raw_handle();
                unsafe {
                    if SetWaitableTimer(handle, &relative, 0, None, ptr::null(), 0) != 0 {
                        let handles = [event, handle];
                        let result = WaitForMultipleObjects(2, handles.as_ptr(), 0, INFINITE);
                        if result == WAIT_OBJECT_0 {
                            CancelWaitableTimer(handle);
                            return;
                        }
                        if result == WAIT_OBJECT_0 + 1 {
                            return;
                        }
                    }
                }
            }
            // Older Windows versions may lack high-resolution waitable timers.
            let ms = delay
                .as_nanos()
                .div_ceil(1_000_000)
                .min(u128::from(INFINITE - 1)) as u32;
            unsafe {
                WaitForSingleObject(event, ms);
            }
        }
    }
}
