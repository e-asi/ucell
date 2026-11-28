//! Wait-free multi-producer, single-consumer (MPSC) lock-free linked queue
//! (Vyukov intrusive stub-node algorithm) for Actor direct message delivery.
//!
//! - Idle Actors allocate only an 8-byte `NodeHeader` stub (no `T` payload).
//! - Producers push with a single `Box<DataNode<T>>` allocation and one
//!   `AtomicPtr::swap` without acquiring the target Actor's execution mutex.
//! - The single consumer (the Actor holding its own execution lock) pops and
//!   reclaims retired nodes directly without Hazard Pointers or Epoch GC.
//! - `capacity == 0` means unbounded on-demand growth; `capacity > 0` enforces
//!   explicit backpressure (`PushError::Full`) without silently dropping messages.
use std::cell::UnsafeCell;
use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicUsize, Ordering};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PushError {
    Full,
    Closed,
}

#[repr(C)]
struct NodeHeader {
    next: AtomicPtr<NodeHeader>,
}

#[repr(C)]
struct DataNode<T> {
    header: NodeHeader,
    value: Option<T>,
}

pub(crate) struct MpscInbox<T> {
    head: AtomicPtr<NodeHeader>,
    tail: UnsafeCell<*mut NodeHeader>,
    tail_is_stub: UnsafeCell<bool>,
    len: AtomicUsize,
    capacity: usize,
    closed: AtomicBool,
    _marker: std::marker::PhantomData<T>,
}

unsafe impl<T: Send> Send for MpscInbox<T> {}
unsafe impl<T: Send> Sync for MpscInbox<T> {}

impl<T> MpscInbox<T> {
    pub(crate) fn new(capacity: usize) -> Self {
        let stub = Box::into_raw(Box::new(NodeHeader {
            next: AtomicPtr::new(ptr::null_mut()),
        }));
        Self {
            head: AtomicPtr::new(stub),
            tail: UnsafeCell::new(stub),
            tail_is_stub: UnsafeCell::new(true),
            len: AtomicUsize::new(0),
            capacity,
            closed: AtomicBool::new(false),
            _marker: std::marker::PhantomData,
        }
    }

    pub(crate) fn len(&self) -> usize {
        self.len.load(Ordering::Acquire)
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub(crate) fn close(&self) {
        self.closed.store(true, Ordering::Release);
    }

    /// Wait-free enqueue from any producer thread. Never acquires Actor locks.
    pub(crate) fn push(&self, value: T) -> Result<(), (PushError, T)> {
        if self.closed.load(Ordering::Acquire) {
            return Err((PushError::Closed, value));
        }
        if self.capacity > 0 {
            if self
                .len
                .fetch_update(Ordering::AcqRel, Ordering::Acquire, |n| {
                    (n < self.capacity).then_some(n + 1)
                })
                .is_err()
            {
                return Err((PushError::Full, value));
            }
        } else {
            self.len.fetch_add(1, Ordering::AcqRel);
        }
        let node = Box::into_raw(Box::new(DataNode {
            header: NodeHeader {
                next: AtomicPtr::new(ptr::null_mut()),
            },
            value: Some(value),
        })) as *mut NodeHeader;
        let prev = self.head.swap(node, Ordering::AcqRel);
        // SAFETY: `prev` is owned by the queue until the consumer advances `tail`
        // past `prev`, which cannot happen until `prev.next` becomes non-null.
        unsafe {
            (*prev).next.store(node, Ordering::Release);
        }
        Ok(())
    }

    /// Single-consumer pop.
    ///
    /// # Safety
    /// Must only be called while the caller holds exclusive consumer access
    /// (e.g., the Actor's execution mutex or `&mut self` in `Drop`).
    pub(crate) unsafe fn pop(&self) -> Option<T> {
        // SAFETY: Exclusive consumer access guarantees no concurrent mutation of `tail`.
        let tail = unsafe { *self.tail.get() };
        let mut next = unsafe { (*tail).next.load(Ordering::Acquire) };
        if next.is_null() {
            if tail == self.head.load(Ordering::Acquire) {
                return None;
            }
            // A producer has swapped `head` and is about to publish `prev.next`.
            loop {
                next = unsafe { (*tail).next.load(Ordering::Acquire) };
                if !next.is_null() {
                    break;
                }
                std::hint::spin_loop();
            }
        }
        unsafe {
            let was_stub = *self.tail_is_stub.get();
            *self.tail.get() = next;
            *self.tail_is_stub.get() = false;
            let data = next as *mut DataNode<T>;
            let value = (*data).value.take();
            if was_stub {
                drop(Box::from_raw(tail));
            } else {
                drop(Box::from_raw(tail as *mut DataNode<T>));
            }
            self.len.fetch_sub(1, Ordering::AcqRel);
            value
        }
    }
}

impl<T> Drop for MpscInbox<T> {
    fn drop(&mut self) {
        while unsafe { self.pop() }.is_some() {}
        let tail = *self.tail.get_mut();
        if !tail.is_null() {
            unsafe {
                if *self.tail_is_stub.get_mut() {
                    drop(Box::from_raw(tail));
                } else {
                    drop(Box::from_raw(tail as *mut DataNode<T>));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn vyukov_mpsc_handles_multi_producer_stress_without_loss() {
        let inbox = Arc::new(MpscInbox::<u64>::new(0));
        let threads = 4u64;
        let per_thread = 10_000u64;
        std::thread::scope(|scope| {
            for t in 0..threads {
                let inbox = Arc::clone(&inbox);
                scope.spawn(move || {
                    for i in 0..per_thread {
                        inbox.push(t * per_thread + i).unwrap();
                    }
                });
            }
        });
        assert_eq!(inbox.len(), (threads * per_thread) as usize);
        let mut seen = Vec::with_capacity((threads * per_thread) as usize);
        while let Some(v) = unsafe { inbox.pop() } {
            seen.push(v);
        }
        assert_eq!(seen.len(), (threads * per_thread) as usize);
        seen.sort_unstable();
        for (i, &v) in seen.iter().enumerate() {
            assert_eq!(v, i as u64);
        }
        assert!(inbox.is_empty());
    }

    #[test]
    fn vyukov_mpsc_enforces_explicit_capacity_backpressure() {
        let inbox = MpscInbox::<u64>::new(2);
        assert!(inbox.push(1).is_ok());
        assert!(inbox.push(2).is_ok());
        assert_eq!(inbox.push(3), Err((PushError::Full, 3)));
        assert_eq!(unsafe { inbox.pop() }, Some(1));
        assert!(inbox.push(3).is_ok());
        assert_eq!(unsafe { inbox.pop() }, Some(2));
        assert_eq!(unsafe { inbox.pop() }, Some(3));
        assert_eq!(unsafe { inbox.pop() }, None);
    }
}
