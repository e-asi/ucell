use std::sync::{
    Arc, Mutex, Weak,
    atomic::{AtomicBool, Ordering},
};
use std::time::Instant;
use ucell_timer::clock::DeadlineParker;

pub(super) struct Listener {
    parker: DeadlineParker,
    maintenance: AtomicBool,
}
impl Listener {
    pub(super) fn notify(&self) {
        self.parker.notify();
    }
    pub(super) fn take_request(&self) -> bool {
        self.maintenance.swap(false, Ordering::AcqRel)
    }
    pub(super) fn wait(&self, until: Option<Instant>) {
        self.parker.wait_until(until);
    }
}

#[derive(Default)]
pub(crate) struct Clock {
    listeners: Mutex<Vec<Weak<Listener>>>,
}
impl Clock {
    pub(super) fn listen(&self) -> Arc<Listener> {
        let listener = Arc::new(Listener {
            parker: DeadlineParker::default(),
            maintenance: AtomicBool::new(true),
        });
        let mut listeners = self.listeners.lock().unwrap_or_else(|p| p.into_inner());
        listeners.retain(|weak| weak.strong_count() > 0);
        listeners.push(Arc::downgrade(&listener));
        listener
    }
    pub(crate) fn notify(&self, maintenance: bool) {
        self.listeners
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .retain(|weak| {
                let Some(listener) = weak.upgrade() else {
                    return false;
                };
                if maintenance {
                    listener.maintenance.store(true, Ordering::Release);
                }
                listener.notify();
                true
            });
    }
}
