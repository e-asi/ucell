//! Bounded multiple-producer, single-consumer handoff. The waiter belongs to
//! this inbox, so blocking receives do not register a general channel select.
use super::{lock, Arc, Mutex, Instant, VecDeque};
use std::thread::{self,Thread};
use std::sync::mpsc::{TrySendError, TryRecvError, RecvTimeoutError};
use std::marker::PhantomData;
use std::cell::Cell;

struct State<T> { queue: VecDeque<T>, closed: bool, waiter: Option<Thread> }
struct Shared<T> { state: Mutex<State<T>>, capacity: usize }
pub(super) struct Sender<T>(Arc<Shared<T>>);
// Match std mpsc's single-consumer contract even though its storage is locked.
pub(super) struct Receiver<T>(Arc<Shared<T>>, PhantomData<Cell<()>>);
pub(super) fn channel<T>(capacity: usize) -> (Sender<T>, Receiver<T>) {
    assert!(capacity > 0);
    let shared=Arc::new(Shared { state: Mutex::new(State { queue: VecDeque::with_capacity(capacity), closed: false, waiter: None }), capacity });
    (Sender(Arc::clone(&shared)), Receiver(shared,PhantomData))
}
impl<T> Sender<T> {
    pub fn pending(&self)->bool {let state=lock(&self.0.state);state.closed||!state.queue.is_empty()}
    pub fn try_send(&self,value:T)->Result<(),TrySendError<T>> {
        let mut state=lock(&self.0.state);
        if state.closed { return Err(TrySendError::Disconnected(value)); }
        if state.queue.len()==self.0.capacity { return Err(TrySendError::Full(value)); }
        state.queue.push_back(value);
        let waiter=state.waiter.take();drop(state);
        if let Some(waiter)=waiter { waiter.unpark();crate::perf::Marker::new().record(crate::perf::Stage::BusinessWake); }
        Ok(())
    }
    pub fn close(&self) {
        let mut state=lock(&self.0.state);state.closed=true;let waiter=state.waiter.take();drop(state);
        if let Some(waiter)=waiter { waiter.unpark(); }
    }
}
impl<T> Drop for Sender<T> { fn drop(&mut self){self.close();} }
impl<T> Receiver<T> {
    pub fn try_recv(&self)->Result<T,TryRecvError> {
        let mut state=lock(&self.0.state);
        state.queue.pop_front().ok_or(if state.closed { TryRecvError::Disconnected } else { TryRecvError::Empty })
    }
    pub fn recv_deadline(&self,deadline:Instant)->Result<T,RecvTimeoutError> {
        self.recv_with(deadline, |queue| queue.pop_front())
    }
    pub fn recv_batch_deadline(&self,deadline:Instant,output:&mut Vec<T>,limit:usize)->Result<(),RecvTimeoutError> {
        debug_assert!(output.capacity()-output.len()>=limit);
        self.recv_with(deadline, |queue| {
            let count=queue.len().min(limit);
            if count==0{return None;}
            output.extend(queue.drain(..count));
            Some(())
        })
    }
    fn recv_with<R>(&self,deadline:Instant,mut receive:impl FnMut(&mut VecDeque<T>)->Option<R>)->Result<R,RecvTimeoutError> {
        loop {
            let mut state=lock(&self.0.state);state.waiter=None;
            if let Some(value)=receive(&mut state.queue){return Ok(value);}
            if state.closed {return Err(RecvTimeoutError::Disconnected);}
            let remaining=deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero(){return Err(RecvTimeoutError::Timeout);}
            // Register under the same lock as publication. unpark's retained
            // token covers a send racing with the subsequent park; spurious
            // tokens only recheck the predicate and the original deadline.
            state.waiter=Some(thread::current());drop(state);
            thread::park_timeout(remaining);
        }
    }
}
impl<T> Drop for Receiver<T> {
    fn drop(&mut self) {
        let queue={let mut state=lock(&self.0.state);state.closed=true;std::mem::take(&mut state.queue)};
        // Incoming drops may release credit and reenter other runtime locks.
        drop(queue);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread;
    use std::time::Duration;
    fn recv_timeout<T>(rx:&Receiver<T>,timeout:Duration)->Result<T,RecvTimeoutError>{
        rx.recv_deadline(Instant::now()+timeout)
    }
    #[test]
    fn batch_reads_ready_prefix_and_drains_after_close() {
        let (tx,rx)=channel(4);
        for value in 0..4 { tx.try_send(value).unwrap(); }
        tx.close();
        let mut output=Vec::with_capacity(3);
        rx.recv_batch_deadline(Instant::now(),&mut output,3).unwrap();
        assert_eq!(output,[0,1,2]);
        output.clear();
        rx.recv_batch_deadline(Instant::now(),&mut output,3).unwrap();
        assert_eq!(output,[3]);
        output.clear();
        assert_eq!(rx.recv_batch_deadline(Instant::now(),&mut output,3),Err(RecvTimeoutError::Disconnected));
    }
    #[test]
    fn full_queue_returns_ownership_and_preserves_fifo() {
        let (tx,rx)=channel(2);
        tx.try_send(vec![1]).unwrap();tx.try_send(vec![2]).unwrap();
        let value=vec![3];let ptr=value.as_ptr();
        let Err(TrySendError::Full(value))=tx.try_send(value) else{panic!("bounded inbox")};
        assert_eq!(value.as_ptr(),ptr);assert_eq!(rx.try_recv().unwrap(),vec![1]);
        tx.try_send(value).unwrap();tx.close();
        assert_eq!(rx.try_recv().unwrap(),vec![2]);assert_eq!(rx.try_recv().unwrap(),vec![3]);
        assert!(matches!(rx.try_recv(),Err(TryRecvError::Disconnected)));
    }
    #[test]
    fn publication_timeout_and_close_cannot_lose_wakes() {
        for close in [false,true] {
            for _ in 0..32 {
                let (tx,rx)=channel::<u32>(1);
                let state=Arc::clone(&tx.0);
                assert!(matches!(recv_timeout(&rx,Duration::ZERO),Err(RecvTimeoutError::Timeout)));
                let worker=thread::spawn(move||recv_timeout(&rx,Duration::from_secs(2)));
                let deadline=Instant::now()+Duration::from_secs(1);
                while lock(&state.state).waiter.is_none() {assert!(Instant::now()<deadline);thread::yield_now();}
                if close {tx.close();}else{tx.try_send(17).unwrap();}
                let result=worker.join().unwrap();
                if close {assert!(matches!(result,Err(RecvTimeoutError::Disconnected)));}else{assert_eq!(result.unwrap(),17);}
            }
        }
    }
    #[test]
    fn unrelated_wakes_keep_the_original_deadline() {
        let(_tx,rx)=channel::<u32>(1);
        let worker=thread::spawn(move||recv_timeout(&rx,Duration::from_millis(20)));
        let deadline=Instant::now()+Duration::from_secs(2);
        while !worker.is_finished(){assert!(Instant::now()<deadline);worker.thread().unpark();thread::yield_now();}
        assert!(matches!(worker.join().unwrap(),Err(RecvTimeoutError::Timeout)));
    }
    #[test]
    fn concurrent_producers_preserve_each_fifo_without_overfilling() {
        let(tx,rx)=channel(8);let tx=Arc::new(tx);
        let workers=(0..4).map(|producer|{
            let tx=Arc::clone(&tx);thread::spawn(move||{
                for sequence in 0..200 {
                    let deadline=Instant::now()+Duration::from_secs(3);let mut value=(producer,sequence);
                    loop {match tx.try_send(value){Ok(())=>break,Err(TrySendError::Full(back))=>{value=back;assert!(Instant::now()<deadline);thread::yield_now();},Err(_)=>panic!("receiver closed")}}
                }
            })
        }).collect::<Vec<_>>();
        let mut expected=[0;4];
        for _ in 0..800 {let(p,s)=recv_timeout(&rx,Duration::from_secs(3)).unwrap();assert_eq!(s,expected[p]);expected[p]+=1;}
        for worker in workers {worker.join().unwrap();}
        assert_eq!(expected,[200;4]);
    }
    #[test]
    fn receiver_drop_releases_values_outside_the_queue_lock() {
        struct Reenter(std::sync::Weak<Shared<Reenter>>);
        impl Drop for Reenter {fn drop(&mut self){assert!(self.0.upgrade().unwrap().state.try_lock().is_ok());}}
        let(tx,rx)=channel(1);let weak=Arc::downgrade(&tx.0);
        assert!(tx.try_send(Reenter(weak.clone())).is_ok());drop(rx);
        assert!(matches!(tx.try_send(Reenter(weak)),Err(TrySendError::Disconnected(_))));
    }
}
