//! Wait-free multi-producer, single-consumer (MPSC) lock-free linked queue
//! (Vyukov intrusive stub-node algorithm) for Actor direct message delivery.
//!
//! - Idle Actors allocate only an 8-byte `NodeHeader` stub (no `T` payload).
//! - Producer (`head`) and consumer (`tail`) live on separate 64-byte cache
//!   lines to prevent false sharing during concurrent send/receive bursts.
//! - Unbounded inboxes (`capacity == 0`) skip the shared `len` atomic counter
//!   completely on both `push` and `pop`.
//! - Retired `DataNode<T>` allocations are recycled through a bounded
//!   thread-local freelist (up to 64 nodes per thread) to avoid per-message
//!   allocator round-trips on the hot path.
//! - `capacity > 0` enforces explicit backpressure (`PushError::Full`) without
//!   silently dropping messages.
use std::alloc::{Layout, alloc, dealloc, handle_alloc_error};
use std::cell::{RefCell, UnsafeCell};
use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicUsize, Ordering};

const NODE_POOL_CAP: usize = 64;

struct NodePool {
    entries: Vec<(*mut u8, Layout)>,
}
impl Drop for NodePool {
    fn drop(&mut self) {
        for (ptr, layout) in self.entries.drain(..) {
            unsafe { dealloc(ptr, layout) };
        }
    }
}

thread_local! {
    static NODE_POOL: RefCell<NodePool> = const { RefCell::new(NodePool { entries: Vec::new() }) };
}

#[inline]
fn alloc_data_node<T>(value: T) -> *mut DataNode<T> {
    let layout = Layout::new::<DataNode<T>>();
    let raw = NODE_POOL
        .try_with(|pool| {
            let mut pool = pool.borrow_mut();
            pool.entries
                .iter()
                .rposition(|(_, l)| *l == layout)
                .map(|i| pool.entries.swap_remove(i).0)
        })
        .ok()
        .flatten();
    let ptr = match raw {
        Some(p) => p as *mut DataNode<T>,
        None => {
            let p = unsafe { alloc(layout) };
            if p.is_null() {
                handle_alloc_error(layout);
            }
            p as *mut DataNode<T>
        }
    };
    unsafe {
        ptr.write(DataNode {
            header: NodeHeader {
                next: AtomicPtr::new(ptr::null_mut()),
            },
            value: Some(value),
        });
    }
    ptr
}

#[inline]
unsafe fn free_data_node<T>(ptr: *mut DataNode<T>) {
    // Drop any remaining value (usually already `None` after `pop()`).
    unsafe { ptr::drop_in_place(&mut (*ptr).value) };
    let layout = Layout::new::<DataNode<T>>();
    let recycled = NODE_POOL
        .try_with(|pool| {
            let mut pool = pool.borrow_mut();
            if pool.entries.len() < NODE_POOL_CAP {
                pool.entries.push((ptr as *mut u8, layout));
                true
            } else {
                false
            }
        })
        .unwrap_or(false);
    if !recycled {
        unsafe { dealloc(ptr as *mut u8, layout) };
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PushError {
    Full,
    Closed,
}

#[repr(align(64))]
struct CachePadded<T>(T);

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
    // Producer-hot cache line
    head: CachePadded<AtomicPtr<NodeHeader>>,
    // Consumer-hot cache line (separated from `head`)
    tail: UnsafeCell<*mut NodeHeader>,
    tail_is_stub: UnsafeCell<bool>,
    // Cold / bounded-only metadata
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
            head: CachePadded(AtomicPtr::new(stub)),
            tail: UnsafeCell::new(stub),
            tail_is_stub: UnsafeCell::new(true),
            len: AtomicUsize::new(0),
            capacity,
            closed: AtomicBool::new(false),
            _marker: std::marker::PhantomData,
        }
    }

    /// Single-consumer emptiness check. Avoids touching any shared `len` atomic.
    ///
    /// # Safety
    /// Must only be called while the caller holds exclusive consumer access.
    #[inline]
    pub(crate) unsafe fn is_empty_consumer(&self) -> bool {
        let tail = unsafe { *self.tail.get() };
        let next_null = unsafe { (*tail).next.load(Ordering::Acquire).is_null() };
        next_null && tail == self.head.0.load(Ordering::Acquire)
    }

    #[inline]
    pub(crate) unsafe fn pending_consumer(&self) -> usize {
        if self.capacity > 0 {
            self.len.load(Ordering::Acquire)
        } else {
            usize::from(!unsafe { self.is_empty_consumer() })
        }
    }

    pub(crate) fn close(&self) {
        self.closed.store(true, Ordering::Release);
    }

    /// Wait-free enqueue from any producer thread. Never acquires Actor locks.
    #[inline]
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
        }
        let node = alloc_data_node(value) as *mut NodeHeader;
        let prev = self.head.0.swap(node, Ordering::AcqRel);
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
    #[inline]
    pub(crate) unsafe fn pop(&self) -> Option<T> {
        // SAFETY: Exclusive consumer access guarantees no concurrent mutation of `tail`.
        let tail = unsafe { *self.tail.get() };
        let mut next = unsafe { (*tail).next.load(Ordering::Acquire) };
        if next.is_null() {
            if tail == self.head.0.load(Ordering::Acquire) {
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
                free_data_node(tail as *mut DataNode<T>);
            }
            if self.capacity > 0 {
                self.len.fetch_sub(1, Ordering::AcqRel);
            }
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
                    free_data_node(tail as *mut DataNode<T>);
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
        let mut seen = Vec::with_capacity((threads * per_thread) as usize);
        while let Some(v) = unsafe { inbox.pop() } {
            seen.push(v);
        }
        assert_eq!(seen.len(), (threads * per_thread) as usize);
        seen.sort_unstable();
        for (i, &v) in seen.iter().enumerate() {
            assert_eq!(v, i as u64);
        }
        assert!(unsafe { inbox.is_empty_consumer() });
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
        assert!(unsafe { inbox.is_empty_consumer() });
    }
}
