//! Isolate directory lookup and generation replacement from table operations and the actor runtime.
use serde_json::json;
use std::collections::{HashMap, HashSet};
use std::hint::black_box;
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Barrier, Mutex, OnceLock, RwLock,
};
use std::time::{Duration, Instant};

mod affinity;
#[allow(dead_code)]
#[path = "../../../src/cel-nested-vm/src/concurrent/slot_dir.rs"]
mod current;

const MAX_RESOURCES: usize = 65_536;
const KEYS: usize = 1024;
const BATCH: usize = 100;

trait Directory: Default + Sync {
    const SLOTS: u64;

    fn first_id(slot: usize) -> u64 {
        Self::SLOTS + slot as u64
    }

    fn install(&self, slot: usize, id: u64);
    fn read(&self, id: u64) -> Option<u64>;
    fn rotate(&self, ids: &[AtomicU64], slot: usize, lock: &Mutex<()>);
    fn drain(&self) {}
}

// Directory writers are serialized. Reclamation (and any deferred callback)
// happens after the writer lock is released, as in Registry. One logical write
// replaces a live generation. Readers retry stale observations.
macro_rules! rotation {
    ($dir:expr, $ids:ident, $slot:ident, $lock:ident, $slots:expr) => {{
        let (entry, old) = {
            let _guard = $lock.lock().unwrap();
            let old = $ids[$slot].load(Ordering::Relaxed);
            let entry = $dir.detach_slot($slot, old);
            let new = old + $slots;
            $dir.install($slot, new, 1, new);
            $ids[$slot].store(new, Ordering::Release);
            (entry, old)
        };
        if let Some(v) = $dir.retire_detached(entry, move |v| assert_eq!(v, old)) {
            assert_eq!(v, old);
        }
    }};
}

macro_rules! fixed_directory {
    ($vis:vis $name:ident, $module:ident, $lookup:ident) => {
        #[derive(Default)]
        $vis struct $name($module::SlotDirectory<u64>);
        impl Directory for $name {
            const SLOTS: u64 = $module::MAX_SLOTS as u64;

            fn install(&self, slot: usize, id: u64) {
                self.0.install(slot, id, 1, id);
            }
            fn read(&self, id: u64) -> Option<u64> {
                Some(*self.0.$lookup(id)?.value())
            }
            fn rotate(&self, ids: &[AtomicU64], slot: usize, lock: &Mutex<()>) {
                rotation!(self.0, ids, slot, lock, Self::SLOTS);
            }
            fn drain(&self) {
                self.0.drain_all();
            }
        }
    };
}
fixed_directory!(Scoped, current, read);

// The archived fixtures still encode the slot in 12 bits. Keep their source and
// limit intact while using the production directory's layout for Scoped.
#[path = "."]
mod legacy {
    use super::{AtomicU64, Directory, Mutex, Ordering};

    const MAX_RESOURCES: usize = 4096;
    #[allow(dead_code)]
    #[path = "before_quota_fix.rs"]
    mod before;
    #[allow(dead_code)]
    #[path = "before_scoped_read.rs"]
    mod strong;

    #[derive(Default)]
    pub(super) struct Epoch(before::SlotDirectory<u64>);
    impl Directory for Epoch {
        const SLOTS: u64 = before::MAX_SLOTS as u64;

        fn install(&self, slot: usize, id: u64) {
            self.0.install(slot, id, 1, id);
        }
        fn read(&self, id: u64) -> Option<u64> {
            let pin = self.0.pin();
            Some(self.0.get(&pin, id)?.value)
        }
        fn rotate(&self, ids: &[AtomicU64], slot: usize, lock: &Mutex<()>) {
            rotation!(self.0, ids, slot, lock, Self::SLOTS);
        }
        fn drain(&self) {
            self.0.drain_all();
        }
    }

    fixed_directory!(pub(super) Strong, strong, get);
}
use legacy::{Epoch, Strong};

// Additional reference for the roadmap's original read target. This isolates
// the RwLock + HashMap lookup shape at c74e9f21, not the complete old Registry.
#[derive(Default)]
struct Locked(RwLock<HashMap<u64, (u64, u64)>>);
impl Directory for Locked {
    const SLOTS: u64 = Strong::SLOTS;

    fn install(&self, _: usize, id: u64) {
        assert!(self.0.write().unwrap().insert(id, (1, id)).is_none());
    }
    fn read(&self, id: u64) -> Option<u64> {
        Some(self.0.read().unwrap().get(&id)?.1)
    }
    fn rotate(&self, _: &[AtomicU64], _: usize, _: &Mutex<()>) {
        unreachable!("read-only reference");
    }
}

fn schedule(cpu: usize, hot: bool, writes: usize) -> Vec<(usize, bool)> {
    let mut seed = 0x6a09e667f3bcc909u64 ^ cpu as u64;
    let mut rand = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed as usize
    };
    let mut ops = Vec::new();
    for _ in 0..64 {
        let mut batch: Vec<_> = (0..BATCH)
            .map(|i| {
                let k = rand() % KEYS;
                (if hot { 0 } else { k }, i < writes)
            })
            .collect();
        for i in (1..BATCH).rev() {
            batch.swap(i, rand() % (i + 1));
        }
        ops.extend(batch);
    }
    ops
}

fn run<D: Directory>(cpus: &[usize], hot: bool, pct: usize, ms: u64) -> serde_json::Value {
    let dir = D::default();
    let n = if hot { 1 } else { KEYS };
    let ids: Vec<_> = (0..n)
        .map(|slot| {
            let id = D::first_id(slot);
            dir.install(slot, id);
            AtomicU64::new(id)
        })
        .collect();
    let writer = Mutex::new(());
    let ready = Barrier::new(cpus.len());
    let starts: [OnceLock<Instant>; 5] = std::array::from_fn(|_| OnceLock::new());
    let workers = std::thread::scope(|s| {
        let workers: Vec<_> = cpus
            .iter()
            .map(|&cpu| {
                let (dir, ids, ready, starts, writer) = (&dir, &ids, &ready, &starts, &writer);
                s.spawn(move || {
                    affinity::pin(cpu);
                    let ops = schedule(cpu, hot, pct);
                    let mut all_writes = 0u64;
                    let mut final_sample = None;
                    for (phase, clock) in starts.iter().enumerate() {
                        affinity::verify(cpu);
                        ready.wait();
                        let start = *clock.get_or_init(Instant::now);
                        let entered = start.elapsed().as_nanos() as u64;
                        let deadline =
                            start + Duration::from_millis(if phase == 4 { ms } else { 20 });
                        let (mut reads, mut writes, mut retries) = (0u64, 0u64, 0u64);
                        let mut offset = 0;
                        let end = loop {
                            for &(slot, write) in &ops[offset..offset + BATCH] {
                                if write {
                                    dir.rotate(ids, slot, writer);
                                    writes += 1;
                                } else {
                                    loop {
                                        let id = if pct == 0 {
                                            D::first_id(slot)
                                        } else {
                                            ids[slot].load(Ordering::Acquire)
                                        };
                                        if let Some(value) = dir.read(black_box(id)) {
                                            assert_eq!(value, id);
                                            reads += 1;
                                            break;
                                        }
                                        assert_ne!(pct, 0, "miss on a stable slot");
                                        retries += 1;
                                    }
                                }
                            }
                            offset = (offset + BATCH) % ops.len();
                            let now = Instant::now();
                            if now >= deadline {
                                break now;
                            }
                        };
                        affinity::verify(cpu);
                        all_writes += writes;
                        if phase == 4 {
                            final_sample = Some((
                                reads,
                                writes,
                                retries,
                                (end - start).as_nanos() as u64,
                                entered,
                            ));
                        }
                    }
                    (all_writes, final_sample.unwrap())
                })
            })
            .collect();
        workers
            .into_iter()
            .map(|h| h.join().unwrap())
            .collect::<Vec<_>>()
    });
    dir.drain();
    let mut generations = 0;
    for (slot, id) in ids.iter().enumerate() {
        let id = id.load(Ordering::Acquire);
        assert_eq!(dir.read(id), Some(id));
        assert_eq!(id % D::SLOTS, slot as u64);
        let replaced = id / D::SLOTS - 1;
        if replaced > 0 {
            assert_eq!(dir.read(id - D::SLOTS), None);
        }
        generations += replaced;
    }
    assert_eq!(generations, workers.iter().map(|w| w.0).sum::<u64>());
    let reads = workers.iter().map(|w| w.1 .0).sum::<u64>();
    let writes = workers.iter().map(|w| w.1 .1).sum::<u64>();
    let retries = workers.iter().map(|w| w.1 .2).sum::<u64>();
    let ns = workers.iter().map(|w| w.1 .3).max().unwrap();
    assert_eq!(writes * 100, (reads + writes) * pct as u64);
    json!({"cpus":cpus,"mask":format!("{:#x}",affinity::mask()),"reads":reads,"writes":writes,"retries":retries,"ns":ns,
        "max_start_lag_ns":workers.iter().map(|w|w.1.4).max(),"verified":true})
}

fn main() {
    let a: Vec<_> = std::env::args().skip(1).collect();
    let topology = affinity::topology();
    if a.as_slice() == ["topology"] {
        println!("{topology}");
        return;
    }
    assert_eq!(
        a.len(),
        5,
        "variant csv-cpus hot|uniform write-percent duration-ms"
    );
    let cpus: Vec<usize> = a[1].split(',').map(|s| s.parse().unwrap()).collect();
    let mut cores = HashSet::new();
    for &cpu in &cpus {
        let c = topology["cpus"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["cpu"] == cpu && c["eligible"] == true)
            .unwrap();
        assert!(
            cores.insert((c["group"].as_u64().unwrap(), c["core"].as_u64().unwrap())),
            "SMT sibling reused"
        );
    }
    affinity::restrict(&cpus);
    let hot = match a[2].as_str() {
        "hot" => true,
        "uniform" => false,
        _ => panic!("layout"),
    };
    let pct = a[3].parse::<usize>().unwrap();
    let ms = a[4].parse::<u64>().unwrap();
    assert!(pct <= 100 && ms > 0);
    let row = match a[0].as_str() {
        // Historical EBR failed generation/value validation under concurrent
        // rotation. Keep only its stable-slot read reference.
        "epoch" if pct == 0 => run::<Epoch>(&cpus, hot, pct, ms),
        "strong" => run::<Strong>(&cpus, hot, pct, ms),
        "scoped" => run::<Scoped>(&cpus, hot, pct, ms),
        "locked" if pct == 0 => run::<Locked>(&cpus, hot, pct, ms),
        _ => panic!("variant / workload"),
    };
    println!("{row}");
}
