//! One lazily started destructor thread per Actor group. Each queued or
//! running table holds an existing resource slot and both of its group
//! reservations. The sender never waits for a queue slot on an Actor worker.
use std::sync::{mpsc, Mutex};
use std::thread::{self, JoinHandle};
use ucell_table::snapshots::SnapshotTable;

const INLINE_BUCKETS: usize = 1024;
const INLINE_BYTES: usize = 1024 * 1024;
// Even an empty table owns shard and revision arrays. Bound the number of
// these allocations an Actor worker destroys during a single owner exit.
const INLINE_TABLES: usize = 64;

pub(super) fn prepare_for(table: &SnapshotTable) -> bool {
    let (rows, bytes) = table.limits();
    rows > 128 || bytes > INLINE_BYTES
}

pub(super) enum Tables {
    One(SnapshotTable),
    Batch(Vec<SnapshotTable>),
}

impl Tables {
    pub(super) fn offload(&mut self) -> bool {
        let tables = match self {
            Self::One(table) => std::slice::from_mut(table),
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

    // Moving the table into the channel transfers the caller's outstanding
    // admission reservation. At most MAX_RESOURCES such messages can exist.
    pub(super) fn submit(&self, table: Tables) -> Result<(), Tables> {
        let worker = self.0.lock().unwrap_or_else(|p| p.into_inner());
        match &*worker {
            Worker::Running(send, _) => send.send(table).map_err(|err| err.0),
            _ => Err(table),
        }
    }

    pub(super) fn finish(&self) {
        let worker = {
            let mut worker = self.0.lock().unwrap_or_else(|p| p.into_inner());
            std::mem::replace(&mut *worker, Worker::Finished)
        };
        if let Worker::Running(send, thread) = worker {
            drop(send);
            let _ = thread.join();
        }
    }
}

impl Drop for Reclaimer {
    fn drop(&mut self) {
        self.finish();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::concurrent::{Registry, Resource};
    use ucell_table::snapshots::Condition;

    #[test]
    fn owner_exit_starts_a_worker_only_for_collectively_large_batches() {
        // All individual tables fit both the declaration and actual inline
        // thresholds. Exercise the count, bucket and byte thresholds separately.
        for (tables, rows, value_bytes, offload) in [
            (INLINE_TABLES, 0, 0, false),
            (INLINE_TABLES + 1, 0, 0, true),
            (12, 100, 0, true),
            (3, 1, 400_000, true),
        ] {
            let pool = Registry::default();
            for _ in 0..tables {
                let table = SnapshotTable::new(32, 128, INLINE_BYTES);
                for i in 0..rows as u64 {
                    table
                        .put(
                            i.to_be_bytes().into(),
                            vec![1; value_bytes].into(),
                            Condition::Absent,
                        )
                        .unwrap();
                }
                pool.insert(42, Resource::Table(table)).unwrap();
            }
            pool.insert(43, Resource::Table(SnapshotTable::new(1, 1, 1)))
                .unwrap();
            assert!(matches!(*pool.reclaimer.0.lock().unwrap(), Worker::Dormant));
            pool.retire(42);
            assert_eq!(
                matches!(*pool.reclaimer.0.lock().unwrap(), Worker::Running(..)),
                offload
            );
            pool.finish();
            let state = pool.resources.read().unwrap();
            assert_eq!(state.entries.len(), 1);
            assert_eq!((state.reserved, state.rows, state.bytes), (1, 1, 1));
        }
    }

    #[test]
    fn batch_disposal_without_a_worker_returns_all_three_credits() {
        let pool = Registry::default();
        for _ in 0..=INLINE_TABLES {
            pool.insert(42, Resource::Table(SnapshotTable::new(1, 1, 1)))
                .unwrap();
        }
        pool.finish();
        pool.retire(42);
        let state = pool.resources.read().unwrap();
        assert!(state.entries.is_empty());
        assert_eq!((state.reserved, state.rows, state.bytes), (0, 0, 0));
    }

    #[test]
    fn batch_holds_reservations_for_every_queued_table() {
        use std::sync::Arc;
        use std::time::Duration;

        let pool = Registry::default();
        let resources = Arc::clone(&pool.resources);
        let (observed, dropped) = mpsc::channel();
        let (release, blocked) = mpsc::channel();
        pool.reclaimer
            .prepare(move |count, limits| {
                observed.send((count, limits)).unwrap();
                let _ = blocked.recv();
                resources.write().unwrap().release(count, limits);
            })
            .unwrap();
        let mut ids = Vec::new();
        for _ in 0..=INLINE_TABLES {
            let handle = pool
                .insert(42, Resource::Table(SnapshotTable::new(1, 1, 8)))
                .unwrap();
            let ucellc_mir::sum_layout::Value::U64(id) = handle else {
                panic!("expected table handle");
            };
            ids.push(id);
        }
        pool.retire(42);
        let count = ids.len();
        let credits = dropped.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(credits, (count, (count, 8 * count)));
        for id in ids {
            assert_eq!(
                pool.remove(42, "table", id).unwrap(),
                ucellc_mir::sum_layout::Value::Bool(false)
            );
        }
        {
            let state = pool.resources.read().unwrap();
            assert!(state.entries.is_empty());
            assert_eq!((state.reserved, (state.rows, state.bytes)), credits);
        }
        release.send(()).unwrap();
        pool.finish();
        let state = pool.resources.read().unwrap();
        assert_eq!((state.reserved, state.rows, state.bytes), (0, 0, 0));
    }
}
