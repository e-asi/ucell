//! Console/OS signal callbacks only publish a flag on first signal so guest
//! cleanup runs on its ordinary scheduled turns. A second Unix SIGINT/SIGTERM
//! forces immediate exit. OS-forced termination and console-close have no grace.
use std::sync::{Arc, OnceLock, atomic::{AtomicBool, Ordering}};

static FLAG: OnceLock<Arc<AtomicBool>> = OnceLock::new();
pub(crate) fn flag() -> Arc<AtomicBool> {
    Arc::clone(FLAG.get_or_init(|| Arc::new(AtomicBool::new(false))))
}

#[cfg(unix)]
static UNIX_SIGNAL_COUNT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

#[cfg(unix)]
extern "C" fn unix_callback(sig: libc::c_int) {
    let prev = UNIX_SIGNAL_COUNT.fetch_add(1, Ordering::AcqRel);
    if prev == 0 {
        if let Some(flag) = FLAG.get() {
            flag.store(true, Ordering::Release);
        }
    } else {
        // Async-signal-safe immediate exit on second SIGINT/SIGTERM.
        unsafe { libc::_exit(128 + sig) };
    }
}

pub(crate) struct Guard {
    #[cfg(unix)]
    prev_int: libc::sigaction,
    #[cfg(unix)]
    prev_term: libc::sigaction,
}

#[cfg(windows)]
#[link(name = "kernel32")]
extern "system" {
    fn SetConsoleCtrlHandler(handler: Option<unsafe extern "system" fn(u32) -> i32>, add: i32) -> i32;
}

#[cfg(windows)]
unsafe extern "system" fn callback(event: u32) -> i32 {
    if event > 1 {
        return 0;
    }
    if let Some(flag) = FLAG.get() {
        flag.store(true, Ordering::Release);
        1
    } else {
        0
    }
}

impl Guard {
    pub(crate) fn install() -> Result<Self, String> {
        flag().store(false, Ordering::Release);
        #[cfg(windows)]
        {
            if unsafe { SetConsoleCtrlHandler(Some(callback), 1) } == 0 {
                return Err(format!(
                    "cannot register console shutdown notification: {}",
                    std::io::Error::last_os_error()
                ));
            }
            Ok(Self {})
        }
        #[cfg(unix)]
        {
            UNIX_SIGNAL_COUNT.store(0, Ordering::Release);
            unsafe {
                let mut action: libc::sigaction = std::mem::zeroed();
                action.sa_sigaction = unix_callback as *const () as usize;
                libc::sigemptyset(&mut action.sa_mask);
                action.sa_flags = 0;

                let mut prev_int: libc::sigaction = std::mem::zeroed();
                if libc::sigaction(libc::SIGINT, &action, &mut prev_int) != 0 {
                    return Err(format!(
                        "cannot register SIGINT handler: {}",
                        std::io::Error::last_os_error()
                    ));
                }
                let mut prev_term: libc::sigaction = std::mem::zeroed();
                if libc::sigaction(libc::SIGTERM, &action, &mut prev_term) != 0 {
                    let _ = libc::sigaction(libc::SIGINT, &prev_int, std::ptr::null_mut());
                    return Err(format!(
                        "cannot register SIGTERM handler: {}",
                        std::io::Error::last_os_error()
                    ));
                }
                Ok(Self { prev_int, prev_term })
            }
        }
        #[cfg(not(any(unix, windows)))]
        {
            Ok(Self {})
        }
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        #[cfg(windows)]
        unsafe {
            SetConsoleCtrlHandler(Some(callback), 0);
        }
        #[cfg(unix)]
        unsafe {
            let _ = libc::sigaction(libc::SIGINT, &self.prev_int, std::ptr::null_mut());
            let _ = libc::sigaction(libc::SIGTERM, &self.prev_term, std::ptr::null_mut());
        }
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    #[test]
    fn frozen_deploy_console_callback_publishes_only_the_shutdown_flag() {
        let guard = Guard::install().unwrap();
        let signal = flag();
        assert!(!signal.load(Ordering::Acquire));
        assert_eq!(unsafe { callback(0) }, 1);
        assert!(signal.load(Ordering::Acquire));
        signal.store(false, Ordering::Release);
        assert_eq!(unsafe { callback(2) }, 0);
        assert!(!signal.load(Ordering::Acquire));
        drop(guard);
    }
}

#[cfg(all(test, unix))]
mod unix_tests {
    use super::*;
    #[test]
    fn unix_first_signal_publishes_shutdown_flag_and_restores_on_drop() {
        let guard = Guard::install().unwrap();
        let signal = flag();
        assert!(!signal.load(Ordering::Acquire));
        unix_callback(libc::SIGTERM);
        assert!(signal.load(Ordering::Acquire));
        assert_eq!(UNIX_SIGNAL_COUNT.load(Ordering::Acquire), 1);
        // Reset before drop so other tests start clean.
        signal.store(false, Ordering::Release);
        UNIX_SIGNAL_COUNT.store(0, Ordering::Release);
        drop(guard);
    }
}
