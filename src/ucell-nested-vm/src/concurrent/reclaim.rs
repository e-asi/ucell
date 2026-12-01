//! One lazily started destructor thread per Actor group. Each queued or
//! running table holds an existing resource slot and both of its group
//! reservations. The sender never waits for a queue slot on an Actor worker.
use std::sync::{mpsc, Mutex};
use std::thread::{self, JoinHandle};
use ucell_table::bag::BagTable;
use ucell_table::cache::CacheTable;
use ucell_table::zset::ZSetTable;
use ucell_table::ordered_set::OrderedSetTable;
use ucell_table::snapshots::SnapshotTable;

const INLINE_BUCKETS: usize = 1024;
const INLINE_BYTES: usize = 1024 * 1024;
// Even an empty table owns shard and revision arrays. Bound the number of
// these allocations an Actor worker destroys during a single owner exit.
const INLINE_TABLES: usize = 64;

pub(super) enum ManagedTable {
    Set(SnapshotTable),
    OrderedSet(OrderedSetTable),
    Bag(BagTable),
    DuplicateBag(BagTable),
    ZSet(ZSetTable),
    Cache(CacheTable),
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
        }
    }

    pub(super) fn live_usage(&self) -> (usize, usize) {
        match self {
            Self::Set(t) => (t.len(), t.used_bytes()),
            Self::OrderedSet(t) => (t.len(), t.used_bytes()),
            Self::Bag(t) | Self::DuplicateBag(t) => (t.len(), t.used_bytes()),
            Self::ZSet(t) => (t.len(), t.used_bytes()),
            Self::Cache(t) => (t.len(), t.used_bytes()),
        }
    }

    pub(super) fn limits(&self) -> (usize, usize) {
        match self {
            Self::Set(t) => t.limits(),
            Self::OrderedSet(t) => t.limits(),
            Self::Bag(t) | Self::DuplicateBag(t) => t.limits(),
            Self::ZSet(t) => t.limits(),
            Self::Cache(t) => t.limits(),
        }
    }

    pub(super) fn reclamation_size(&mut self) -> (usize, usize) {
        match self {
            Self::Set(t) => t.reclamation_size(),
            Self::OrderedSet(t) => t.reclamation_size(),
            Self::Bag(t) | Self::DuplicateBag(t) => t.reclamation_size(),
            Self::ZSet(t) => t.reclamation_size(),
            Self::Cache(t) => t.reclamation_size(),
        }
    }
}

pub(super) fn prepare_for(table: &ManagedTable) -> bool {
    let (rows, bytes) = table.limits();
    rows > 128 || bytes > INLINE_BYTES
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

    // Return credits only after the last contained value has been destroyed.
    pub(super) fn destroy(self) -> (usize, (usize, usize)) {
        match self {
            Self::One(table) => (1, table.limits()),
            Self::Batch(tables) => {
                let mut rows = 0;
                let mut bytes = 0;
                let count = tables.len();
                for table in tables {
                    let limits = table.limits();
                    rows += limits.0;
                    bytes += limits.1;
                }
                (count, (rows, bytes))
            }
        }
    }
}

#[derive(Default)]
enum Worker {
    #[default]
    Dormant,
    Running(mpsc::Sender<Tables>, JoinHandle<()>),
    Finished,
}

#[derive(Default)]
pub(super) struct Reclaimer(Mutex<Worker>);

impl Reclaimer {
    // Prewarm before admitting an individually large table, or start lazily
    // when an owner first retires a group of collectively large small tables.
    pub(super) fn prepare(
        &self,
        release: impl Fn(usize, (usize, usize)) + Send + 'static,
    ) -> Result<(), String> {
        let mut worker = self.0.lock().unwrap_or_else(|p| p.into_inner());
        match *worker {
            Worker::Running(..) => return Ok(()),
            Worker::Finished => return Err("shared table service closed".into()),
            Worker::Dormant => {}
        }
        let (send, receive) = mpsc::channel::<Tables>();
        let thread = thread::Builder::new()
            .name("ucell-table-reclaim".into())
            .spawn(move || {
                for tables in receive {
                    let (count, limits) = tables.destroy();
                    release(count, limits);
                }
            })
            .map_err(|e| format!("shared table reclamation thread: {e}"))?;
        *worker = Worker::Running(send, thread);
        Ok(())
    }

    pub(super) fn submit(&self, tables: Tables) -> Result<(), Tables> {
        let worker = self.0.lock().unwrap_or_else(|p| p.into_inner());
        match &*worker {
            Worker::Running(send, _) => send.send(tables).map_err(|e| e.0),
            Worker::Dormant | Worker::Finished => Err(tables),
        }
    }

    pub(super) fn finish(&self) {
        let previous = {
            let mut worker = self.0.lock().unwrap_or_else(|p| p.into_inner());
            std::mem::replace(&mut *worker, Worker::Finished)
        };
        if let Worker::Running(send, thread) = previous {
            drop(send);
            let _ = thread.join();
        }
    }
}
