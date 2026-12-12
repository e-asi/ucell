//! One lazily started destructor thread per Actor group. Each queued or
//! running table holds an existing resource slot and both of its group
//! reservations. The sender never waits for a queue slot on an Actor worker.
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread::{self, JoinHandle};
use cel_table::bag::BagTable;
use cel_table::cache::CacheTable;
use cel_table::zset::ZSetTable;
use cel_table::ordered_set::OrderedSetTable;
use cel_table::ets::{EtsBag, EtsDuplicateBag, EtsOrderedSet, EtsSet};
use cel_table::snapshots::SnapshotTable;

const INLINE_BUCKETS: usize = 128;
const INLINE_BYTES: usize = 16 * 1024;
// Even an empty table owns shard and revision arrays. Bound the number of
// these allocations an Actor worker destroys during a single owner exit.
const INLINE_TABLES: usize = 4;

pub(super) enum ManagedTable {
    Set(SnapshotTable),
    OrderedSet(OrderedSetTable),
    Bag(BagTable),
    DuplicateBag(BagTable),
    ZSet(ZSetTable),
    Cache(CacheTable),
    EtsSet(EtsSet),
    EtsOrderedSet(EtsOrderedSet),
    EtsBag(EtsBag),
    EtsDuplicateBag(EtsDuplicateBag),
}

impl ManagedTable {
    pub(super) fn module(&self) -> &'static str {
        match self {
            Self::Set(_) => "table",
            Self::OrderedSet(_) => "ordered_set_table",
            Self::Bag(_) => "bag_table",
            Self::DuplicateBag(_) => "duplicate_bag_table",
            Self::ZSet(_) => "zset_table",
            Self::Cache(_) => "cache_table",
            Self::EtsSet(_) | Self::EtsOrderedSet(_) | Self::EtsBag(_) | Self::EtsDuplicateBag(_) => "ets",
        }
    }

    pub(super) fn live_usage(&self) -> (usize, usize) {
        match self {
            Self::Set(t) => (t.len(), t.used_bytes()),
            Self::OrderedSet(t) => (t.len(), t.used_bytes()),
            Self::Bag(t) | Self::DuplicateBag(t) => (t.len(), t.used_bytes()),
            Self::ZSet(t) => (t.len(), t.used_bytes()),
            Self::Cache(t) => (t.len(), t.used_bytes()),
            Self::EtsSet(t) => (t.len(), t.approx_bytes()),
            Self::EtsOrderedSet(t) => (t.len(), t.approx_bytes()),
            Self::EtsBag(t) => (t.len(), t.approx_bytes()),
            Self::EtsDuplicateBag(t) => (t.len(), t.approx_bytes()),
        }
    }

    pub(super) fn estimated_overhead_bytes(&self) -> usize {
        let (entries, _) = self.live_usage();
        let per_entry = match self {
            Self::Set(_) => 64,
            Self::OrderedSet(_) => 72,
            Self::Bag(_) | Self::DuplicateBag(_) => 48,
            Self::ZSet(_) => 96,
            Self::Cache(_) => 80,
            Self::EtsSet(_) | Self::EtsOrderedSet(_) | Self::EtsBag(_) | Self::EtsDuplicateBag(_) => 48,
        };
        4096usize.saturating_add(entries.saturating_mul(per_entry))
    }

    pub(super) fn limits(&self) -> (usize, usize) {
        match self {
            Self::Set(t) => t.limits(),
            Self::OrderedSet(t) => t.limits(),
            Self::Bag(t) | Self::DuplicateBag(t) => t.limits(),
            Self::ZSet(t) => t.limits(),
            Self::Cache(t) => t.limits(),
            Self::EtsSet(_) | Self::EtsOrderedSet(_) | Self::EtsBag(_) | Self::EtsDuplicateBag(_) => (usize::MAX, usize::MAX),
        }
    }

    pub(super) fn reservations(&self) -> (usize, usize) {
        match self.limits() {
            (usize::MAX, usize::MAX) => (0, 0),
            limits => limits,
        }
    }

    pub(super) fn reclamation_size(&mut self) -> (usize, usize) {
        match self {
            Self::Set(t) => t.reclamation_size(),
            Self::OrderedSet(t) => t.reclamation_size(),
            Self::Bag(t) | Self::DuplicateBag(t) => t.reclamation_size(),
            Self::ZSet(t) => t.reclamation_size(),
            Self::Cache(t) => t.reclamation_size(),
            Self::EtsSet(t) => (t.len(), t.approx_bytes()),
            Self::EtsOrderedSet(t) => (t.len(), t.approx_bytes()),
            Self::EtsBag(t) => (t.len(), t.approx_bytes()),
            Self::EtsDuplicateBag(t) => (t.len(), t.approx_bytes()),
        }
    }
}

pub(super) fn prepare_for(table: &ManagedTable) -> bool {
    let (rows, bytes) = table.limits();
    rows > 8 || bytes > INLINE_BYTES
}

pub(super) enum Tables {
    One(Box<ManagedTable>),
    Batch(Vec<ManagedTable>),
}

impl Tables {
    pub(super) fn offload(&mut self) -> bool {
        let tables = match self {
            Self::One(table) => std::slice::from_mut(table.as_mut()),
            Self::Batch(tables) => tables.as_mut_slice(),
        };
        if tables.len() > INLINE_TABLES {
            return true;
        }
        if matches!(tables, [one] if !prepare_for(one)) {
            return false;
        }
        let (mut buckets, mut bytes) = (0, 0);
        tables.iter_mut().any(|table| {
            let (slots, size) = table.reclamation_size();
            buckets += slots;
            bytes += size;
            buckets > INLINE_BUCKETS || bytes > INLINE_BYTES
        })
    }

    pub(super) fn table_count(&self) -> usize {
        match self {
            Self::One(_) => 1,
            Self::Batch(tables) => tables.len(),
        }
    }

    // Return credits only after the last contained value has been destroyed.
    pub(super) fn destroy(self) -> (usize, (u128, u128)) {
        match self {
            Self::One(table) => { let (rows, bytes) = table.reservations(); (1, (rows as u128, bytes as u128)) },
            Self::Batch(tables) => {
                let mut rows = 0;
                let mut bytes = 0;
                let count = tables.len();
                for table in tables {
                    let limits = table.reservations();
                    rows += limits.0 as u128;
                    bytes += limits.1 as u128;
                }
                (count, (rows, bytes))
            }
        }
    }
}

pub(super) enum ReclaimWork {
    Tables(Tables),
    /// Large cleared table storage dropped asynchronously off Actor worker threads (`AUD-05`).
    Detached(Vec<Box<dyn std::any::Any + Send>>),
}

pub(super) const INLINE_DETACHED_ENTRIES: usize = INLINE_BUCKETS;

#[derive(Default)]
enum Worker {
    #[default]
    Dormant,
    Running(mpsc::Sender<ReclaimWork>, JoinHandle<()>),
    Finished,
}

#[derive(Default)]
pub(super) struct Reclaimer {
    worker: Mutex<Worker>,
    pending_tables: Arc<AtomicUsize>,
    detached_busy: Arc<AtomicBool>,
}

impl Reclaimer {
    pub(super) fn pending_tables(&self) -> usize {
        self.pending_tables.load(Ordering::Relaxed)
    }

    // Prewarm before admitting an individually large table, or start lazily
    // when an owner first retires a group of collectively large small tables.
    pub(super) fn prepare(
        &self,
        release: impl Fn(usize, (u128, u128)) + Send + 'static,
    ) -> Result<(), String> {
        let mut worker = self.worker.lock().unwrap_or_else(|p| p.into_inner());
        match *worker {
            Worker::Running(..) => return Ok(()),
            Worker::Finished => return Err("shared table service closed".into()),
            Worker::Dormant => {}
        }
        let (send, receive) = mpsc::channel::<ReclaimWork>();
        let pending = Arc::clone(&self.pending_tables);
        let busy = Arc::clone(&self.detached_busy);
        let thread = thread::Builder::new()
            .name("cel-table-reclaim".into())
            .spawn(move || {
                for work in receive {
                    match work {
                        ReclaimWork::Tables(tables) => {
                            let (count, limits) = tables.destroy();
                            pending.fetch_sub(count, Ordering::Relaxed);
                            release(count, limits);
                        }
                        ReclaimWork::Detached(payloads) => {
                            drop(payloads);
                            busy.store(false, Ordering::Release);
                        }
                    }
                }
            })
            .map_err(|e| format!("shared table reclamation thread: {e}"))?;
        *worker = Worker::Running(send, thread);
        Ok(())
    }

    pub(super) fn submit(&self, tables: Tables) -> Result<(), Tables> {
        let worker = self.worker.lock().unwrap_or_else(|p| p.into_inner());
        match &*worker {
            Worker::Running(send, _) => {
                let count = tables.table_count();
                self.pending_tables.fetch_add(count, Ordering::Relaxed);
                match send.send(ReclaimWork::Tables(tables)) {
                    Ok(()) => Ok(()),
                    Err(e) => {
                        self.pending_tables.fetch_sub(count, Ordering::Relaxed);
                        match e.0 {
                            ReclaimWork::Tables(t) => Err(t),
                            ReclaimWork::Detached(_) => unreachable!(),
                        }
                    }
                }
            }
            Worker::Dormant | Worker::Finished => Err(tables),
        }
    }

    /// Offload detached bulk storage (`clear_detached`) to the background destructor thread (`AUD-05`).
    /// Falls back to synchronous drop if the worker is dormant or shutting down.
    pub(super) fn submit_detached(&self, payloads: Vec<Box<dyn std::any::Any + Send>>) {
        if payloads.is_empty() {
            return;
        }
        let fallback = {
            let worker = self.worker.lock().unwrap_or_else(|p| p.into_inner());
            match &*worker {
                Worker::Running(send, _) if self.detached_busy.compare_exchange(
                    false, true, Ordering::AcqRel, Ordering::Relaxed).is_ok() => {
                    send.send(ReclaimWork::Detached(payloads)).err().map(|e| {
                        self.detached_busy.store(false, Ordering::Release);
                        e.0
                    })
                }
                _ => Some(ReclaimWork::Detached(payloads)),
            }
        };
        drop(fallback);
    }

    pub(super) fn finish(&self) {
        let previous = {
            let mut worker = self.worker.lock().unwrap_or_else(|p| p.into_inner());
            std::mem::replace(&mut *worker, Worker::Finished)
        };
        if let Worker::Running(send, thread) = previous {
            drop(send);
            let _ = thread.join();
        }
    }
}
