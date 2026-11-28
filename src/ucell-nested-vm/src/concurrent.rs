//! Local Actor resources. The registry belongs to the scheduler domain and
//! is independent of the Shared cell tracer. Never acquire an Actor lock here.
mod atomic;
mod mutex;
mod reclaim;
mod table;

use crate::{scheduled_actor::Effect, Fault};
use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasher, RandomState};
use std::sync::OnceLock;
use std::sync::{
    atomic::{AtomicBool, AtomicU64, Ordering},
    Arc, RwLock, Weak,
};
use ucell_table::snapshots::SnapshotTable;
use ucellc_mir::sum_layout::{Value, ValueShape};

const MAX_RESOURCES: usize = 4096;
const MAX_ROWS: usize = 1_048_576;
const MAX_BYTES: usize = 256 * 1024 * 1024;

enum Resource {
    Table(SnapshotTable),
    Atomic(atomic::Atomic),
    Mutex(Arc<mutex::ActorMutex>),
}
impl Resource {
    fn module(&self) -> &'static str {
        match self {
            Self::Table(_) => "table",
            Self::Atomic(_) => "atomic",
            Self::Mutex(_) => "mutex",
        }
    }
    fn limits(&self) -> (usize, usize) {
        match self {
            Self::Table(table) => table.limits(),
            _ => (0, 0),
        }
    }
    fn close(&self) {
        if let Self::Mutex(lock) = self {
            lock.close();
        }
    }
}
#[derive(Default)]
struct Resources {
    entries: HashMap<u64, (u64, Resource)>,
    // Reverse ownership index, maintained under the same write guard as
    // entries. Actor retirement visits only that owner's live handles.
    by_owner: HashMap<u64, HashSet<u64>>,
    reserved: usize,
    rows: usize,
    bytes: usize,
}
impl Resources {
    fn release(&mut self, count: usize, (rows, bytes): (usize, usize)) {
        self.reserved -= count;
        self.rows -= rows;
        self.bytes -= bytes;
    }
}
#[derive(Default)]
pub(crate) struct Registry {
    resources: Arc<RwLock<Resources>>,
    waiters: mutex::Waiters,
    reclaimer: reclaim::Reclaimer,
}

pub(crate) enum Action {
    Reply(Value),
    Wait,
}

/// Check the declared effect reply before an operation can mutate shared state.
pub(crate) fn accepts(output: &str, shape: Option<&ValueShape>) -> bool {
    use ValueShape as S;
    let Some(S::Result(ok, err)) = shape else {
        return false;
    };
    if **err != S::HeapText {
        return false;
    }
    match (output, ok.as_ref()) {
        ("u64", S::U64) | ("bool", S::Bool) | ("i64", S::I64) => true,
        ("Option<Binary>", S::Option(s)) => **s == S::Binary,
        ("Option<i64>", S::Option(s)) => **s == S::I64,
        ("Vec<Option<Binary>>", S::Vector(s)) => {
            matches!(s.as_ref(), S::Option(item) if **item == S::Binary)
        }
        ("Option<{u64, Binary}>", S::Option(s)) => matches!(s.as_ref(), S::Struct{fields,..}
            if s.is_tuple() && fields.len()==2 && fields[0].1==S::U64 && fields[1].1==S::Binary),
        _ => false,
    }
}

impl Registry {
    fn insert(&self, owner: u64, resource: Resource) -> Result<Value, String> {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        static NAMESPACE: OnceLock<u64> = OnceLock::new();
        if matches!(&resource,Resource::Table(t) if reclaim::prepare_for(t)) {
            self.prepare_reclaimer()?;
        }
        let mut state = self.resources.write().unwrap_or_else(|e| e.into_inner());
        let (rows, bytes) = resource.limits();
        if state.reserved >= MAX_RESOURCES
            || rows > MAX_ROWS - state.rows
            || bytes > MAX_BYTES - state.bytes
        {
            return Err("Actor group shared resource limit reached".into());
        }
        // Randomize the starting namespace across process restarts. The odd
        // multiplier permutes all u64s, keeping IDs unique within the process.
        let stride =
            NAMESPACE.get_or_init(|| RandomState::new().hash_one("ucell local resources") | 1);
        let id = NEXT
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
            .map_err(|_| "shared resource identities exhausted")?
            .wrapping_mul(*stride);
        state.entries.insert(id, (owner, resource));
        state.by_owner.entry(owner).or_default().insert(id);
        state.reserved += 1;
        state.rows += rows;
        state.bytes += bytes;
        Ok(Value::U64(id))
    }
    fn remove(&self, owner: u64, module: &str, id: u64) -> Result<Value, String> {
        let mut state = self.resources.write().unwrap_or_else(|e| e.into_inner());
        let Some((creator, resource)) = state.entries.get(&id) else {
            return Ok(Value::Bool(false));
        };
        if resource.module() != module || *creator != owner {
            return Err("only the owner can close a matching resource".into());
        }
        let (_, resource) = state.entries.remove(&id).unwrap();
        let handles = state.by_owner.get_mut(&owner).expect("indexed owner");
        let indexed = handles.remove(&id);
        debug_assert!(indexed);
        if handles.is_empty() {
            state.by_owner.remove(&owner);
        }
        drop(state);
        match resource {
            Resource::Table(table) => self.dispose_tables(reclaim::Tables::One(table)),
            resource => {
                resource.close();
                drop(resource);
                self.resources
                    .write()
                    .unwrap_or_else(|p| p.into_inner())
                    .release(1, (0, 0));
            }
        }
        Ok(Value::Bool(true))
    }
    pub(crate) fn retire(&self, owner: u64) {
        let mut state = self.resources.write().unwrap_or_else(|e| e.into_inner());
        let Some(handles) = state.by_owner.remove(&owner) else {
            return;
        };
        let mut other = Vec::new();
        let mut tables = Vec::new();
        for id in handles {
            let (creator, resource) = state.entries.remove(&id).expect("indexed resource");
            debug_assert_eq!(creator, owner);
            match resource {
                Resource::Table(table) => tables.push(table),
                resource => other.push(resource),
            }
        }
        drop(state);
        if !other.is_empty() {
            let count = other.len();
            for resource in other {
                resource.close();
            }
            self.resources
                .write()
                .unwrap_or_else(|p| p.into_inner())
                .release(count, (0, 0));
        }
        if !tables.is_empty() {
            self.dispose_tables(reclaim::Tables::Batch(tables));
        }
    }
    fn prepare_reclaimer(&self) -> Result<(), String> {
        let resources = Arc::clone(&self.resources);
        self.reclaimer.prepare(move |count, limits| {
            resources
                .write()
                .unwrap_or_else(|p| p.into_inner())
                .release(count, limits)
        })
    }
    fn dispose_tables(&self, mut tables: reclaim::Tables) {
        if tables.offload() && self.prepare_reclaimer().is_ok() {
            tables = match self.reclaimer.submit(tables) {
                Ok(()) => return,
                Err(tables) => tables,
            }
        }
        // If the thread cannot start or the service is already shutting down,
        // destroy synchronously so no allocations or reservations leak.
        let (count, limits) = tables.destroy();
        self.resources
            .write()
            .unwrap_or_else(|p| p.into_inner())
            .release(count, limits);
    }
    pub(crate) fn finish(&self) {
        self.reclaimer.finish();
    }
    pub(crate) fn execute(
        &self,
        owner: u64,
        scope: &Weak<AtomicBool>,
        module: &str,
        op: &str,
        args: &mut [Value],
        owns_resources: &mut bool,
    ) -> Result<Action, String> {
        if op == "new" || op.starts_with("new_") {
            let resource = match module {
                "table" => Resource::Table(table::create(args)?),
                "atomic" => Resource::Atomic(atomic::create(op, args)?),
                "mutex" if args.is_empty() => Resource::Mutex(Arc::default()),
                _ => return Err("invalid shared resource constructor".into()),
            };
            let handle = self.insert(owner, resource)?;
            *owns_resources = true;
            return Ok(Action::Reply(handle));
        }
        let Some((Value::U64(id), args)) = args.split_first_mut() else {
            return Err("expected a shared resource handle".into());
        };
        if op == "close" && args.is_empty() {
            return self.remove(owner, module, *id).map(Action::Reply);
        }
        let state = self.resources.read().unwrap_or_else(|e| e.into_inner());
        let (_, resource) = state
            .entries
            .get(id)
            .filter(|(_, r)| r.module() == module)
            .ok_or("closed, foreign or incorrect shared resource handle")?;
        let value = match resource {
            Resource::Atomic(cell) => cell.execute(op, args)?,
            Resource::Table(table) => table::execute(table, op, args)?,
            Resource::Mutex(lock) => match (op, args) {
                ("try_lock", []) => Value::Bool(lock.try_lock(scope)?),
                ("unlock", []) => Value::Bool(lock.unlock(scope)?),
                ("lock_timeout", [Value::U64(ms)]) if *ms <= mutex::MAX_TIMEOUT_MS => {
                    if lock.try_lock(scope)? {
                        Value::Bool(true)
                    } else if *ms == 0 {
                        Value::Bool(false)
                    } else {
                        return Ok(Action::Wait);
                    }
                }
                _ => return Err("invalid mutex operation or timeout (maximum 24 hours)".into()),
            },
        };
        Ok(Action::Reply(value))
    }
    pub(crate) fn poll(&self) {
        self.waiters.poll();
    }
    pub(crate) fn wait_mutex(&self, effect: Effect) -> Result<(), Fault> {
        let lock = match effect.request().arguments.as_slice() {
            [Value::U64(id), Value::U64(_)] => {
                let state = self.resources.read().unwrap_or_else(|e| e.into_inner());
                state.entries.get(id).and_then(|(_, r)| match r {
                    Resource::Mutex(lock) => Some(Arc::clone(lock)),
                    _ => None,
                })
            }
            _ => None,
        };
        self.waiters.submit(lock, effect)
    }
}

#[cfg(test)]
mod reclaim_tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::Duration;
    use ucell_table::snapshots::Condition;

    #[test]
    fn owner_index_retirement_preserves_foreign_handles_and_exact_reservations() {
        let pool = Registry::default();
        let new_cell = |owner| {
            let Value::U64(id) = pool.insert(owner, Resource::Atomic(
                atomic::create("new_u64", &[Value::U64(1)]).unwrap(),
            )).unwrap() else { panic!("atomic handle") };
            id
        };
        let new_table = |owner| {
            let Value::U64(id) = pool.insert(owner, Resource::Table(
                SnapshotTable::new(1, 2, 8),
            )).unwrap() else { panic!("table handle") };
            id
        };
        let a = new_cell(1);
        let b = new_table(1);
        let c = new_table(2);
        let foreign: Vec<_> = (10..138).map(new_cell).collect();
        assert!(pool.remove(2, "atomic", a).is_err());
        assert!(pool.remove(1, "table", a).is_err());
        assert_eq!(pool.remove(1, "atomic", a).unwrap(), Value::Bool(true));
        assert_eq!(pool.remove(1, "atomic", a).unwrap(), Value::Bool(false));
        {
            let state = pool.resources.read().unwrap();
            assert_eq!(state.by_owner[&1], HashSet::from([b]));
            assert_eq!(state.by_owner[&2], HashSet::from([c]));
            assert_eq!((state.reserved, state.rows, state.bytes), (130, 4, 16));
        }
        pool.retire(1);
        pool.retire(1);
        pool.retire(999);
        {
            let state = pool.resources.read().unwrap();
            assert!(!state.by_owner.contains_key(&1));
            assert!(!state.entries.contains_key(&b));
            assert!(state.entries.contains_key(&c));
            assert!(foreign.iter().all(|id| state.entries.contains_key(id)));
            assert_eq!((state.reserved, state.rows, state.bytes), (129, 2, 8));
        }
        for (owner, id) in (10..138).zip(foreign) {
            assert_eq!(pool.remove(owner, "atomic", id).unwrap(), Value::Bool(true));
        }
        pool.retire(2);
        pool.finish();
        let state = pool.resources.read().unwrap();
        assert!(state.entries.is_empty());
        assert!(state.by_owner.is_empty());
        assert_eq!((state.reserved, state.rows, state.bytes), (0, 0, 0));
    }

    #[test]
    fn empty_but_allocated_table_holds_quotas_until_background_reclamation_finishes() {
        let pool = Registry::default();
        let resources = Arc::clone(&pool.resources);
        let (dropped, observed) = mpsc::channel();
        let (allow, blocked) = mpsc::channel();
        // Freeze the worker just after destruction. This makes the in-flight
        // reservation observable independent of machine or scheduler speed.
        pool.reclaimer
            .prepare(move |count, limits| {
                dropped.send(()).unwrap();
                let _ = blocked.recv();
                resources.write().unwrap().release(count, limits);
            })
            .unwrap();
        let table = SnapshotTable::new(32, MAX_ROWS, 64 * 1024 * 1024);
        for i in 0..8192u64 {
            table
                .put(i.to_be_bytes().into(), Box::new([]), Condition::Absent)
                .unwrap();
        }
        for i in 0..8192u64 {
            assert!(table.remove(&i.to_be_bytes(), None));
        }
        let Value::U64(id) = pool.insert(23, Resource::Table(table)).unwrap() else {
            panic!("table handle")
        };
        assert_eq!(pool.remove(23, "table", id).unwrap(), Value::Bool(true));
        assert_eq!(pool.remove(23, "table", id).unwrap(), Value::Bool(false));
        observed.recv_timeout(Duration::from_secs(5)).unwrap();
        {
            let state = pool.resources.read().unwrap();
            assert!(state.entries.is_empty());
            assert_eq!(
                (state.rows, state.bytes, state.reserved),
                (MAX_ROWS, 64 * 1024 * 1024, 1)
            );
        }
        assert!(pool
            .insert(23, Resource::Table(SnapshotTable::new(1, 1, 1)))
            .is_err());
        std::thread::scope(|threads| {
            let (started, starting) = mpsc::channel();
            let (finished, stopped) = mpsc::channel();
            let pool = &pool;
            threads.spawn(move || {
                started.send(()).unwrap();
                pool.finish();
                finished.send(()).unwrap();
            });
            starting.recv().unwrap();
            let still_draining = stopped.recv_timeout(Duration::from_millis(20)).is_err();
            allow.send(()).unwrap();
            stopped.recv_timeout(Duration::from_secs(5)).unwrap();
            assert!(still_draining);
        });
        let state = pool.resources.read().unwrap();
        assert_eq!((state.rows, state.bytes, state.reserved), (0, 0, 0));
    }
}
