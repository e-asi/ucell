//! Single-use completion storage. One allocation holds cancellation, result
//! and optional blocking-wait state; no general-purpose channel queue.
use super::{lock, AtomicBool, Ordering, Arc, Mutex, Condvar, Duration, Instant};
use std::sync::mpsc::{TryRecvError, RecvTimeoutError};

enum Value<T> { Empty, Ready(T), Closed }
struct State<T> { value: Value<T>, waiting: bool }
pub(super) struct Cell<T> { live: AtomicBool, published: AtomicBool, abandoned: AtomicBool, blocking: AtomicBool, state: Mutex<State<T>>, ready: Condvar }
impl<T> Cell<T> {
    pub fn load(&self, order: Ordering) -> bool { self.live.load(order) }
    pub fn store(&self, value: bool, order: Ordering) { self.live.store(value, order); }
    pub fn swap(&self, value: bool, order: Ordering) -> bool { self.live.swap(value, order) }
    pub fn blocking(&self)->bool{self.blocking.load(Ordering::Acquire)}
    pub fn begin_blocking(&self){self.blocking.store(true,Ordering::Release);}
}
pub(super) struct Sender<T>(Option<Arc<Cell<T>>>);
pub(super) struct Receiver<T>(Arc<Cell<T>>,bool);
pub(super) fn channel<T>() -> (Sender<T>, Receiver<T>) {
    let cell=Arc::new(Cell { live: AtomicBool::new(true), published: AtomicBool::new(false), abandoned: AtomicBool::new(false), blocking: AtomicBool::new(false), state: Mutex::new(State { value: Value::Empty, waiting: false }), ready: Condvar::new() });
    (Sender(Some(Arc::clone(&cell))),Receiver(cell,false))
}
impl<T> Sender<T> {
    pub fn try_send(mut self, value: T) -> Result<(), T> {
        let cell=self.0.take().unwrap();
        cell.live.store(false,Ordering::Release);
        if cell.abandoned.load(Ordering::Acquire) { return Err(value); }
        let mut state=lock(&cell.state);
        if !matches!(state.value,Value::Empty) { return Err(value); }
        state.value=Value::Ready(value);
        cell.published.store(true,Ordering::Release);
        let notify=state.waiting;drop(state);
        if notify { cell.ready.notify_one(); }
        Ok(())
    }
}
impl<T> Drop for Sender<T> {
    fn drop(&mut self) {
        let Some(cell)=self.0.take() else { return };
        cell.live.store(false,Ordering::Release);
        let mut state=lock(&cell.state);
        if matches!(state.value,Value::Empty) { state.value=Value::Closed; }
        cell.published.store(true,Ordering::Release);
        let notify=state.waiting;drop(state);
        if notify { cell.ready.notify_one(); }
    }
}
fn take<T>(state: &mut State<T>) -> Result<T, TryRecvError> {
    match std::mem::replace(&mut state.value,Value::Closed) {
        Value::Ready(value)=>Ok(value),
        Value::Empty=>{state.value=Value::Empty;Err(TryRecvError::Empty)},
        Value::Closed=>Err(TryRecvError::Disconnected),
    }
}
impl<T> Receiver<T> {
    pub fn published(&self)->bool{self.0.published.load(Ordering::Acquire)}
    pub fn cell(&self) -> Arc<Cell<T>> { Arc::clone(&self.0) }
    pub fn try_recv(&mut self) -> Result<T,TryRecvError> {
        if self.1 { return Err(TryRecvError::Disconnected); }
        if !self.0.published.load(Ordering::Acquire) { return Err(TryRecvError::Empty); }
        let result=take(&mut lock(&self.0.state));
        self.1= !matches!(result,Err(TryRecvError::Empty));result
    }
    pub fn recv_timeout(&mut self,timeout:Duration) -> Result<T,RecvTimeoutError> {
        let deadline=Instant::now().checked_add(timeout);
        self.recv_with_remaining(||deadline.map_or(timeout,|at|at.saturating_duration_since(Instant::now())))
    }
    pub fn recv_deadline(&mut self,deadline:Instant) -> Result<T,RecvTimeoutError> {
        self.recv_with_remaining(||deadline.saturating_duration_since(Instant::now()))
    }
    fn recv_with_remaining(&mut self,remaining:impl Fn()->Duration) -> Result<T,RecvTimeoutError> {
        if self.1 { return Err(RecvTimeoutError::Disconnected); }
        let mut state=lock(&self.0.state);
        loop {
            match take(&mut state) {
                Ok(value)=>{state.waiting=false;self.1=true;return Ok(value)},
                Err(TryRecvError::Disconnected)=>{state.waiting=false;self.1=true;return Err(RecvTimeoutError::Disconnected)},
                Err(TryRecvError::Empty)=>{}
            }
            let remaining=remaining();
            if remaining.is_zero(){state.waiting=false;return Err(RecvTimeoutError::Timeout);}
            state.waiting=true;
            state=self.0.ready.wait_timeout(state,remaining).unwrap_or_else(|e|e.into_inner()).0;
        }
    }
}
impl<T> Drop for Receiver<T> {
    fn drop(&mut self) {
        if !self.1 {
            self.0.abandoned.store(true,Ordering::Release);
            self.0.live.store(false,Ordering::Release);
            let value={let mut state=lock(&self.0.state);std::mem::replace(&mut state.value,Value::Closed)};
            // Values may release credit or other locks. Never run their Drop
            // while the completion mutex or a cache borrow is held.
            drop(value);
        }

    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn one_result_is_published_and_taken_once() {
        let (sender,mut receiver)=channel();let cell=receiver.cell();
        assert!(cell.load(Ordering::Acquire));assert!(matches!(receiver.try_recv(),Err(TryRecvError::Empty)));
        sender.try_send(42).unwrap();assert!(!cell.load(Ordering::Acquire));
        assert_eq!(receiver.try_recv().unwrap(),42);assert!(matches!(receiver.try_recv(),Err(TryRecvError::Disconnected)));
    }
    #[test] fn sender_drop_and_timeout_are_distinct() {
        let (sender,mut receiver)=channel::<u32>();
        assert!(matches!(receiver.recv_timeout(Duration::ZERO),Err(RecvTimeoutError::Timeout)));
        drop(sender);assert!(matches!(receiver.recv_timeout(Duration::from_secs(1)),Err(RecvTimeoutError::Disconnected)));
    }
    #[test] fn cancelled_receiver_returns_exact_unsent_value() {
        let (sender,receiver)=channel();let cell=receiver.cell();drop(receiver);
        let value=vec![7;100];let allocation=value.as_ptr();
        let returned=sender.try_send(value).unwrap_err();assert_eq!(returned.as_ptr(),allocation);assert!(!cell.load(Ordering::Acquire));
    }
    #[test] fn blocking_wait_cannot_lose_publication_or_close() {
        for publish in [true,false] {
            for _ in 0..32 {
                let (sender,mut receiver)=channel();
                let worker=std::thread::spawn(move||{if publish{sender.try_send(9).unwrap();}});
                let result=receiver.recv_timeout(Duration::from_secs(2));worker.join().unwrap();
                if publish{assert_eq!(result.unwrap(),9)}else{assert!(matches!(result,Err(RecvTimeoutError::Disconnected)))}
            }
        }
    }
    #[test] fn retained_completion_is_dropped_outside_the_slot_lock() {
        struct Reenter(std::sync::Weak<Cell<Reenter>>);
        impl Drop for Reenter { fn drop(&mut self) { let cell=self.0.upgrade().unwrap();assert!(cell.state.try_lock().is_ok()); } }
        let (sender,receiver)=channel();let cell=receiver.cell();
        assert!(sender.try_send(Reenter(Arc::downgrade(&cell))).is_ok());drop(receiver);
    }
}
