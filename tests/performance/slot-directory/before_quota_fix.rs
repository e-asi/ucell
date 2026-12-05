//! Lock-free generational slot directory with thread-local Epoch-Based Reclamation (EBR).
//!
//! Readers pin a thread-private epoch counter (`local_epoch`) before loading the slot pointer
//! and unpin on guard drop. Reclaimers swap the slot to null, advance `GLOBAL_EPOCH` with a
//! `SeqCst` Dekker fence, and defer deallocation + cleanup until all pinned readers have
//! advanced past the retirement epoch.

use std::cell::Cell;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU64, Ordering};
use std::sync::Mutex;

pub(super) const MAX_SLOTS: usize = super::MAX_RESOURCES;
const SLOT_MASK: u64 = (MAX_SLOTS as u64) - 1;
const SLOT_BITS: u32 = 12;

const _: () = assert!(MAX_SLOTS == (1 << SLOT_BITS));

#[repr(align(64))]
struct AlignedEpoch(AtomicU64);

static GLOBAL_EPOCH: AlignedEpoch = AlignedEpoch(AtomicU64::new(1));

#[repr(align(64))]
struct ThreadSlot {
    in_use: AtomicBool,
    local_epoch: AtomicU64,
    next: AtomicPtr<ThreadSlot>,
}

impl ThreadSlot {
    const fn new() -> Self {
        Self {
            in_use: AtomicBool::new(true),
            local_epoch: AtomicU64::new(0),
            next: AtomicPtr::new(std::ptr::null_mut()),
        }
    }
}

static PARTICIPANTS: AtomicPtr<ThreadSlot> = AtomicPtr::new(std::ptr::null_mut());

struct LocalState {
    slot: &'static ThreadSlot,
    depth: Cell<u32>,
}

impl LocalState {
    fn acquire() -> Self {
        // Try recycling a slot left behind by an exited OS thread.
        let mut cur = PARTICIPANTS.load(Ordering::Acquire);
        while !cur.is_null() {
            // SAFETY: ThreadSlot nodes are `'static` (Box::leak) and never freed.
            let node = unsafe { &*cur };
            if node
                .in_use
                .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
            {
                node.local_epoch.store(0, Ordering::Release);
                return Self {
                    slot: node,
                    depth: Cell::new(0),
                };
            }
            cur = node.next.load(Ordering::Acquire);
        }

        let leaked: &'static mut ThreadSlot = Box::leak(Box::new(ThreadSlot::new()));
        let ptr = leaked as *mut ThreadSlot;
        let mut head = PARTICIPANTS.load(Ordering::Acquire);
        loop {
            leaked.next.store(head, Ordering::Relaxed);
            match PARTICIPANTS.compare_exchange_weak(
                head,
                ptr,
                Ordering::Release,
                Ordering::Acquire,
            ) {
                Ok(_) => break,
                Err(actual) => head = actual,
            }
        }
        Self {
            slot: leaked,
            depth: Cell::new(0),
        }
    }
}

impl Drop for LocalState {
    fn drop(&mut self) {
        self.slot.local_epoch.store(0, Ordering::Release);
        self.slot.in_use.store(false, Ordering::Release);
    }
}

thread_local! {
    static LOCAL_EBR: LocalState = LocalState::acquire();
}

pub(super) struct PinGuard {
    slot: Option<&'static ThreadSlot>,
    outermost: bool,
}

impl Drop for PinGuard {
    #[inline]
    fn drop(&mut self) {
        if self.outermost {
            if let Some(slot) = self.slot {
                slot.local_epoch.store(0, Ordering::Release);
            }
        }
        let _ = LOCAL_EBR.try_with(|state| {
            let d = state.depth.get();
            if d > 0 {
                state.depth.set(d - 1);
            }
        });
    }
}

#[inline]
pub(super) fn encode_handle(slot: usize, gen_tag: u64) -> u64 {
    debug_assert!(slot < MAX_SLOTS);
    debug_assert!(gen_tag != 0);
    (gen_tag << SLOT_BITS) | (slot as u64 & SLOT_MASK)
}

#[inline]
pub(super) fn slot_index(id: u64) -> usize {
    (id & SLOT_MASK) as usize
}

fn min_active_epoch() -> u64 {
    let mut min_epoch = u64::MAX;
    let mut cur = PARTICIPANTS.load(Ordering::Acquire);
    while !cur.is_null() {
        let node = unsafe { &*cur };
        if node.in_use.load(Ordering::Acquire) {
            let ep = node.local_epoch.load(Ordering::Acquire);
            if ep != 0 && ep < min_epoch {
                min_epoch = ep;
            }
        }
        cur = node.next.load(Ordering::Acquire);
    }
    min_epoch
}

pub(super) struct SlotEntry<T> {
    pub(super) id: u64,
    pub(super) owner: AtomicU64,
    pub(super) value: T,
}

struct RetiredEntry<T> {
    retire_epoch: u64,
    ptr: *mut SlotEntry<T>,
    on_reclaim: Box<dyn FnOnce(T) + Send>,
}

// SAFETY: `ptr` points to a heap-allocated `SlotEntry<T>` detached from the directory
// whose ownership transfers exclusively to the reclaimer once `min_active_epoch() > retire_epoch`.
unsafe impl<T: Send> Send for RetiredEntry<T> {}

pub(super) struct SlotDirectory<T: Send> {
    slots: Box<[AtomicPtr<SlotEntry<T>>]>,
    deferred: Mutex<VecDeque<RetiredEntry<T>>>,
}

impl<T: Send> Default for SlotDirectory<T> {
    fn default() -> Self {
        let mut slots = Vec::with_capacity(MAX_SLOTS);
        slots.resize_with(MAX_SLOTS, || AtomicPtr::new(std::ptr::null_mut()));
        Self {
            slots: slots.into_boxed_slice(),
            deferred: Mutex::new(VecDeque::new()),
        }
    }
}

impl<T: Send> SlotDirectory<T> {
    #[inline]
    pub(super) fn pin(&self) -> PinGuard {
        LOCAL_EBR
            .try_with(|state| {
                let d = state.depth.get();
                state.depth.set(d + 1);
                let outermost = d == 0;
                if outermost {
                    let ep = GLOBAL_EPOCH.0.load(Ordering::Relaxed);
                    // SeqCst fence (xchg on thread-private cache line) orders local_epoch write
                    // before any subsequent slot pointer load in this critical section.
                    state.slot.local_epoch.swap(ep, Ordering::SeqCst);
                }
                PinGuard {
                    slot: Some(state.slot),
                    outermost,
                }
            })
            .unwrap_or(PinGuard {
                slot: None,
                outermost: false,
            })
    }

    #[inline]
    pub(super) fn get<'g>(&self, _guard: &'g PinGuard, id: u64) -> Option<&'g SlotEntry<T>> {
        let ptr = self.slots[slot_index(id)].load(Ordering::Acquire);
        if ptr.is_null() {
            return None;
        }
        // SAFETY: `_guard` holds a nonzero `local_epoch` pinned before `ptr` was loaded,
        // so EBR guarantees `ptr` remains valid for `'g`.
        let entry = unsafe { &*ptr };
        (entry.id == id).then_some(entry)
    }

    pub(super) fn install(&self, slot: usize, id: u64, owner: u64, value: T) {
        let entry = Box::new(SlotEntry {
            id,
            owner: AtomicU64::new(owner),
            value,
        });
        let ptr = Box::into_raw(entry);
        let prev = self.slots[slot].swap(ptr, Ordering::Release);
        debug_assert!(prev.is_null(), "installing into occupied slot {slot}");
    }

    pub(super) fn update_owner(&self, id: u64, new_owner: u64) {
        let guard = self.pin();
        if let Some(entry) = self.get(&guard, id) {
            entry.owner.store(new_owner, Ordering::Release);
        }
    }

    #[inline]
    pub(super) fn detach_slot(&self, slot: usize, id: u64) -> *mut SlotEntry<T> {
        let ptr = self.slots[slot].swap(std::ptr::null_mut(), Ordering::AcqRel);
        assert!(!ptr.is_null(), "retiring empty slot {slot}");
        // SAFETY: Exclusive owner removes the entry from `slots` under `Resources` write lock.
        debug_assert_eq!(unsafe { &*ptr }.id, id);
        ptr
    }

    /// Finishes retirement for a detached entry pointer outside any `Resources` lock.
    /// Returns `Some(value)` immediately if no reader is pinned in an older epoch;
    /// otherwise defers `on_defer` until `min_active_epoch()` advances.
    pub(super) fn retire_detached(
        &self,
        ptr: *mut SlotEntry<T>,
        on_defer: impl FnOnce(T) + Send + 'static,
    ) -> Option<T> {
        let retire_epoch = GLOBAL_EPOCH.0.fetch_add(1, Ordering::SeqCst);
        if min_active_epoch() > retire_epoch {
            // SAFETY: No reader observed `ptr` before null swap, and `min_active_epoch() > retire_epoch`.
            let entry = unsafe { Box::from_raw(ptr) };
            self.try_reclaim();
            return Some(entry.value);
        }
        {
            let mut queue = self.deferred.lock().unwrap_or_else(|e| e.into_inner());
            queue.push_back(RetiredEntry {
                retire_epoch,
                ptr,
                on_reclaim: Box::new(on_defer),
            });
        }
        self.try_reclaim();
        None
    }

    /// Detaches `(slot, id)` from the lock-free directory. If no reader is active
    /// in an earlier epoch, returns `Some(value)` immediately so callers can batch-reclaim;
    /// otherwise defers cleanup until `min_active_epoch()` advances past retirement.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(super) fn take_or_defer(
        &self,
        slot: usize,
        id: u64,
        on_defer: impl FnOnce(T) + Send + 'static,
    ) -> Option<T> {
        let ptr = self.detach_slot(slot, id);
        self.retire_detached(ptr, on_defer)
    }

    pub(super) fn try_reclaim(&self) {
        let min_ep = min_active_epoch();
        let ready = {
            let mut queue = self.deferred.lock().unwrap_or_else(|e| e.into_inner());
            if queue.front().is_none_or(|e| e.retire_epoch >= min_ep) {
                return;
            }
            let mut ready = Vec::new();
            let mut keep = VecDeque::new();
            while let Some(item) = queue.pop_front() {
                if item.retire_epoch < min_ep {
                    ready.push(item);
                } else {
                    keep.push_back(item);
                }
            }
            *queue = keep;
            ready
        };
        for item in ready {
            // SAFETY: `min_active_epoch() > item.retire_epoch`, so no pinned reader retains `ptr`.
            let entry = unsafe { Box::from_raw(item.ptr) };
            (item.on_reclaim)(entry.value);
        }
    }

    pub(super) fn drain_all(&self) {
        loop {
            self.try_reclaim();
            let empty = self
                .deferred
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .is_empty();
            if empty {
                break;
            }
            std::thread::yield_now();
        }
    }
}

impl<T: Send> Drop for SlotDirectory<T> {
    fn drop(&mut self) {
        let queue = self.deferred.get_mut().unwrap_or_else(|e| e.into_inner());
        while let Some(item) = queue.pop_front() {
            let entry = unsafe { Box::from_raw(item.ptr) };
            (item.on_reclaim)(entry.value);
        }
        for slot in self.slots.iter_mut() {
            let ptr = *slot.get_mut();
            if !ptr.is_null() {
                drop(unsafe { Box::from_raw(ptr) });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;
    use std::sync::Arc;

    #[test]
    fn slot_directory_defers_reclamation_while_reader_pinned() {
        let dir = SlotDirectory::<Arc<AtomicUsize>>::default();
        let dropped = Arc::new(AtomicUsize::new(0));
        let id = encode_handle(3, 7);
        dir.install(3, id, 42, Arc::clone(&dropped));

        let guard = dir.pin();
        let entry = dir.get(&guard, id).unwrap();
        assert_eq!(entry.owner.load(Ordering::Acquire), 42);

        let flag = Arc::clone(&dropped);
        let immediate = dir.take_or_defer(3, id, move |val| {
            assert!(Arc::ptr_eq(&val, &flag));
            flag.fetch_add(1, Ordering::Relaxed);
        });
        assert!(immediate.is_none(), "must defer while reader guard is active");
        assert_eq!(dropped.load(Ordering::Relaxed), 0);
        // Existing pinned reference remains readable safely until guard drops.
        assert_eq!(entry.id, id);

        drop(guard);
        dir.drain_all();
        assert_eq!(dropped.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn slot_directory_concurrent_reads_and_close_never_uaf_or_aba() {
        let dir = Arc::new(SlotDirectory::<(u64, Arc<AtomicUsize>)>::default());
        let reclaimed = Arc::new(AtomicUsize::new(0));
        let active_ids: Vec<AtomicU64> = (0..16).map(|_| AtomicU64::new(0)).collect();
        let done = Arc::new(AtomicBool::new(false));
        let writers_done = Arc::new(AtomicUsize::new(0));

        std::thread::scope(|s| {
            for r in 0..4 {
                let dir = &dir;
                let active_ids = &active_ids;
                let done = &done;
                s.spawn(move || {
                    let mut idx = r;
                    while !done.load(Ordering::Acquire) {
                        let slot = idx % 16;
                        let id = active_ids[slot].load(Ordering::Acquire);
                        if id != 0 {
                            let guard = dir.pin();
                            if let Some(entry) = dir.get(&guard, id) {
                                assert_eq!(entry.id, id);
                                assert_eq!(entry.value.0, id);
                            }
                        }
                        idx = idx.wrapping_add(1);
                    }
                });
            }

            for w in 0..2 {
                let dir = &dir;
                let active_ids = &active_ids;
                let reclaimed = &reclaimed;
                let done = &done;
                let writers_done = &writers_done;
                s.spawn(move || {
                    let mut gen = 1u64;
                    for round in 0..1000usize {
                        let slot = (w * 8) + (round % 8);
                        gen += 1;
                        let id = encode_handle(slot, gen);
                        dir.install(slot, id, w as u64, (id, Arc::clone(reclaimed)));
                        active_ids[slot].store(id, Ordering::Release);
                        std::thread::yield_now();
                        active_ids[slot].store(0, Ordering::Release);
                        let flag = Arc::clone(reclaimed);
                        if let Some((v_id, _)) = dir.take_or_defer(slot, id, move |(v_id, f)| {
                            assert_eq!(v_id, id);
                            f.fetch_add(1, Ordering::Relaxed);
                        }) {
                            assert_eq!(v_id, id);
                            flag.fetch_add(1, Ordering::Relaxed);
                        }
                    }
                    if writers_done.fetch_add(1, Ordering::AcqRel) + 1 == 2 {
                        done.store(true, Ordering::Release);
                    }
                });
            }
        });
        dir.drain_all();
        assert_eq!(reclaimed.load(Ordering::Relaxed), 2000);
    }
}
