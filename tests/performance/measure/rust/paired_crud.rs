//! Native Rust implementations of the per-phase workloads in paired_crud.erl.
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::hint::black_box;
use std::ops::Bound::{Excluded, Unbounded};
use std::sync::{
    atomic::{AtomicU64, Ordering::SeqCst},
    RwLock,
};
use std::time::Instant;

const WARMUP: usize = 4;
const OPERATIONS: [&str; 5] = ["insert", "read", "update", "traverse", "delete"];
type Timings = [Option<u128>; OPERATIONS.len()];
type Binary = [u8; 8];

fn measure<S, T>(state: &mut S, run: impl FnOnce(&mut S) -> T) -> (u128, T) {
    let state = black_box(state);
    let start = Instant::now();
    let result = black_box(run(state));
    black_box(state);
    (start.elapsed().as_nanos(), result)
}

fn expected(n: u64) -> u64 {
    n * (n + 1) / 2
}

fn full(insert: u128, read: u128, update: u128, traverse: u128, delete: u128) -> Timings {
    [insert, read, update, traverse, delete].map(Some)
}

fn vector(n: u64) -> Timings {
    let mut values = Vec::<u64>::with_capacity(n as usize);
    let (i, ()) = measure(&mut values, |v| {
        for key in 1..=n {
            v.push(key);
        }
    });
    let (r, read) = measure(&mut values, |v| {
        (0..n as usize).map(|index| v[index]).sum::<u64>()
    });
    assert_eq!(read, expected(n));
    let (u, ()) = measure(&mut values, |v| {
        for (index, value) in v.iter_mut().enumerate() {
            *value = index as u64 + 2;
        }
    });
    let (t, traversed) = measure(&mut values, |v| v.iter().sum::<u64>());
    assert_eq!(traversed, expected(n) + n);
    let (d, ()) = measure(&mut values, |v| {
        for _ in 0..n {
            let _ = black_box(v.pop());
        }
    });
    assert!(values.is_empty());
    full(i, r, u, t, d)
}

struct BenchRecord {
    id: u64,
    value: u64,
    generation: u64,
}

fn record_digest(row: &BenchRecord) -> u64 {
    row.id + 3 * row.value + 11 * row.generation
}

fn record_vector(n: u64) -> Timings {
    let mut records = Vec::with_capacity(n as usize);
    let (i, ()) = measure(&mut records, |records| {
        for id in 1..=n {
            records.push(BenchRecord { id, value: 2 * id, generation: 0 });
        }
    });
    let (r, read) = measure(&mut records, |records| {
        (0..n as usize).map(|index| record_digest(&records[index])).sum::<u64>()
    });
    assert_eq!(records.len(), n as usize);
    assert_eq!(read, 7 * expected(n));
    let (u, ()) = measure(&mut records, |records| {
        for row in records {
            row.value += 5;
            row.generation += 1;
        }
    });
    let (t, traversed) = measure(&mut records, |records| records.iter().map(record_digest).sum::<u64>());
    assert_eq!(traversed, 7 * expected(n) + 26 * n);
    assert_eq!(records.len(), n as usize);
    for (index, row) in records.iter().enumerate() {
        let id = index as u64 + 1;
        assert_eq!((row.id, row.value, row.generation), (id, 2 * id + 5, 1));
    }
    let (d, ()) = measure(&mut records, |records| {
        for _ in 0..n {
            let _ = black_box(records.pop());
        }
    });
    assert!(records.is_empty());
    full(i, r, u, t, d)
}

type Link = Option<Box<Node>>;

struct Node {
    key: u64,
    value: u64,
    next: Link,
}

fn link_to(mut link: &mut Link, key: u64) -> &mut Link {
    while link.as_ref().expect("missing list key").key != key {
        link = &mut link.as_mut().unwrap().next;
    }
    link
}

fn linked_list(n: u64) -> Timings {
    let mut head = None;
    let (i, ()) = measure(&mut head, |head| {
        for key in (1..=n).rev() {
            *head = Some(Box::new(Node {
                key,
                value: key,
                next: head.take(),
            }));
        }
    });
    let (r, read) = measure(&mut head, |head| {
        (1..=n)
            .rev()
            .map(|key| link_to(head, key).as_ref().unwrap().value)
            .sum::<u64>()
    });
    assert_eq!(read, expected(n));
    let (u, ()) = measure(&mut head, |head| {
        for key in (1..=n).rev() {
            link_to(head, key).as_mut().unwrap().value = key + 1;
        }
    });
    let (t, traversed) = measure(&mut head, |head| {
        std::iter::successors(head.as_deref(), |node| node.next.as_deref())
            .map(|node| node.value)
            .sum::<u64>()
    });
    assert_eq!(traversed, expected(n) + n);
    let (d, ()) = measure(&mut head, |head| {
        for key in (1..=n).rev() {
            let link = link_to(head, key);
            *link = link.take().unwrap().next;
        }
    });
    assert!(head.is_none());
    full(i, r, u, t, d)
}

fn hash_map(n: u64) -> Timings {
    let mut entries = HashMap::new();
    let (i, ()) = measure(&mut entries, |map| {
        for key in 1..=n {
            map.insert(key, key);
        }
    });
    let (r, read) = measure(&mut entries, |map| {
        (1..=n).map(|key| map[&key]).sum::<u64>()
    });
    assert_eq!(read, expected(n));
    let (u, ()) = measure(&mut entries, |map| {
        for key in 1..=n {
            *map.get_mut(&key).unwrap() = key + 1;
        }
    });
    let (t, traversed) = measure(&mut entries, |map| {
        black_box(map.values().copied().collect::<Vec<_>>())
            .into_iter()
            .sum::<u64>()
    });
    assert_eq!(traversed, expected(n) + n);
    let (d, ()) = measure(&mut entries, |map| {
        for key in 1..=n {
            map.remove(&key);
        }
    });
    assert!(entries.is_empty());
    full(i, r, u, t, d)
}

fn set<S>(
    n: u64,
    mut entries: S,
    insert: fn(&mut S, u64) -> bool,
    contains: impl Fn(&S, &u64) -> bool,
    snapshot: impl FnOnce(&S) -> Vec<u64>,
    remove: impl Fn(&mut S, &u64) -> bool,
) -> Timings {
    let (i, inserted) = measure(&mut entries, |set| {
        (1..=n).filter(|key| insert(set, *key)).count()
    });
    assert_eq!(inserted as u64, n);
    let (r, found) = measure(&mut entries, |set| {
        (1..=n).filter(|key| contains(set, key)).count()
    });
    assert_eq!(found as u64, n);
    let (t, traversed) = measure(&mut entries, |set| {
        black_box(snapshot(set)).into_iter().sum::<u64>()
    });
    assert_eq!(traversed, expected(n));
    let (d, removed) = measure(&mut entries, |set| {
        (1..=n).filter(|key| remove(set, key)).count()
    });
    assert_eq!(removed as u64, n);
    [Some(i), Some(r), None, Some(t), Some(d)]
}

fn fifo(n: u64) -> Timings {
    let mut queue = VecDeque::new();
    let (i, ()) = measure(&mut queue, |q| {
        for key in 1..=n {
            q.push_back(key);
        }
    });
    let (r, read) = measure(&mut queue, |q| {
        (0..n).map(|_| *black_box(q.front()).unwrap()).sum::<u64>()
    });
    assert_eq!(read, n);
    let (t, traversed) = measure(&mut queue, |q| {
        black_box(q.iter().copied().collect::<Vec<_>>())
            .into_iter()
            .sum::<u64>()
    });
    assert_eq!(traversed, expected(n));
    let (d, removed) = measure(&mut queue, |q| {
        (0..n)
            .map(|_| black_box(q.pop_front()).unwrap())
            .sum::<u64>()
    });
    assert_eq!(removed, expected(n));
    assert!(queue.is_empty());
    [Some(i), Some(r), None, Some(t), Some(d)]
}

fn lifo(n: u64) -> Timings {
    let mut stack = Vec::new();
    let (i, ()) = measure(&mut stack, |s| {
        for key in 1..=n {
            s.push(key);
        }
    });
    let (d, removed) = measure(&mut stack, |s| {
        (0..n).map(|_| black_box(s.pop()).unwrap()).sum::<u64>()
    });
    assert_eq!(removed, expected(n));
    assert!(stack.is_empty());
    [Some(i), None, None, None, Some(d)]
}

fn shared_table<M: Default>(
    n: u64,
    put: impl Fn(&mut M, Binary, Binary) -> Option<Binary>,
    get: impl Fn(&M, &Binary) -> Option<Binary>,
    walk: impl FnOnce(&RwLock<M>) -> u64,
    remove: impl Fn(&mut M, &Binary) -> Option<Binary>,
) -> Timings {
    let mut table = RwLock::new(M::default());
    let (i, ()) = measure(&mut table, |table| {
        for key in 1..=n {
            let key = key.to_be_bytes();
            put(&mut table.write().unwrap(), key, key);
        }
    });
    let (r, read) = measure(&mut table, |table| {
        (1..=n)
            .map(|k| u64::from_be_bytes(get(&table.read().unwrap(), &k.to_be_bytes()).unwrap()))
            .sum::<u64>()
    });
    assert_eq!(read, expected(n));
    let (u, ()) = measure(&mut table, |table| {
        for key in 1..=n {
            put(
                &mut table.write().unwrap(),
                key.to_be_bytes(),
                (key + 1).to_be_bytes(),
            );
        }
    });
    let (t, traversed) = measure(&mut table, |table| walk(table));
    assert_eq!(traversed, expected(n) + n);
    let (d, removed) = measure(&mut table, |table| {
        (1..=n)
            .filter(|key| remove(&mut table.write().unwrap(), &key.to_be_bytes()).is_some())
            .count()
    });
    assert_eq!(removed as u64, n);
    full(i, r, u, t, d)
}

fn table(n: u64) -> Timings {
    shared_table(
        n,
        HashMap::insert,
        |map: &HashMap<Binary, Binary>, key| map.get(key).copied(),
        |table| {
            let read = table.read().unwrap();
            let mut values = read.values().copied();
            let mut total = 0;
            loop {
                let page = black_box(values.by_ref().take(256).collect::<Vec<_>>());
                if page.is_empty() {
                    break;
                }
                total += page.into_iter().map(u64::from_be_bytes).sum::<u64>();
            }
            total
        },
        HashMap::remove,
    )
}

fn ordered_table(n: u64) -> Timings {
    shared_table(
        n,
        BTreeMap::insert,
        |map: &BTreeMap<Binary, Binary>, key| map.get(key).copied(),
        |table| {
            let mut row = table
                .read()
                .unwrap()
                .first_key_value()
                .map(|(&k, &v)| (k, v));
            let mut total = 0;
            while let Some((key, value)) = row {
                total += u64::from_be_bytes(value);
                row = table
                    .read()
                    .unwrap()
                    .range((Excluded(key), Unbounded))
                    .next()
                    .map(|(&k, &v)| (k, v));
            }
            total
        },
        BTreeMap::remove,
    )
}

fn atomic(n: u64) -> Timings {
    assert!(n <= 4096);
    let mut counters: Vec<_> = (0..n).map(|_| AtomicU64::new(0)).collect();
    let (i, ()) = measure(&mut counters, |cells| {
        for (i, cell) in cells.iter().enumerate() {
            cell.store(i as u64 + 1, SeqCst);
        }
    });
    let sum = |cells: &mut Vec<AtomicU64>| cells.iter().map(|cell| cell.load(SeqCst)).sum::<u64>();
    let (r, read) = measure(&mut counters, sum);
    assert_eq!(read, expected(n));
    let (u, ()) = measure(&mut counters, |cells| {
        for cell in cells {
            cell.fetch_add(1, SeqCst);
        }
    });
    let (t, traversed) = measure(&mut counters, sum);
    assert_eq!(traversed, expected(n) + n);
    [Some(i), Some(r), Some(u), Some(t), None]
}

fn process_dict(n: u64) -> Timings {
    assert!(n <= 4096);
    let mut entries = HashMap::new();
    let (i, ()) = measure(&mut entries, |map| {
        for key in 1..=n {
            let key = key.to_be_bytes();
            assert_eq!(map.insert(key, key), None);
        }
    });
    let (r, read) = measure(&mut entries, |map| {
        (1..=n)
            .map(|key| u64::from_be_bytes(map[&key.to_be_bytes()]))
            .sum::<u64>()
    });
    assert_eq!(read, expected(n));
    let (u, ()) = measure(&mut entries, |map| {
        for key in 1..=n {
            let bytes = key.to_be_bytes();
            assert_eq!(map.insert(bytes, (key + 1).to_be_bytes()), Some(bytes));
        }
    });
    let (t, traversed) = measure(&mut entries, |map| {
        let snapshot = black_box(map.iter().map(|(&k, &v)| (k, v)).collect::<Vec<_>>());
        snapshot
            .into_iter()
            .map(|(_, value)| u64::from_be_bytes(value))
            .sum::<u64>()
    });
    assert_eq!(traversed, expected(n) + n);
    let (d, ()) = measure(&mut entries, |map| {
        for key in 1..=n {
            assert_eq!(
                map.remove(&key.to_be_bytes()),
                Some((key + 1).to_be_bytes())
            );
        }
    });
    assert!(entries.is_empty());
    full(i, r, u, t, d)
}

fn print_stats(operation: &str, samples: &mut [u128]) {
    samples.sort_unstable();
    let count = samples.len();
    let sum: u128 = samples.iter().sum();
    let percentile = |p: usize| samples[(count * p).div_ceil(100) - 1];
    let rate = (1_000_000_000 * count as u128)
        .checked_div(sum)
        .map_or_else(|| "null".to_owned(), |n| n.to_string());
    println!(
        concat!(
            "{{\"operation\":\"{}\",\"count\":{},\"wall_ns\":{},\"min_ns\":{},\"max_ns\":{},",
            "\"sum_ns\":{},\"avg_ns\":{},\"p50_ns\":{},\"p90_ns\":{},\"p95_ns\":{},",
            "\"p99_ns\":{},\"ops_per_second\":{}}}"
        ),
        operation,
        count,
        sum,
        samples[0],
        samples[count - 1],
        sum,
        sum / count as u128,
        percentile(50),
        percentile(90),
        percentile(95),
        percentile(99),
        rate,
    );
}

fn main() {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let [kind, repetitions, size] = args.as_slice() else {
        panic!("expected DATA_STRUCTURE REPETITIONS SIZE");
    };
    let repetitions: usize = repetitions.parse().expect("invalid repetition count");
    let size: u64 = size.parse().expect("invalid size");
    assert!((1..=10000).contains(&repetitions) && (1..=65536).contains(&size));
    let job: fn(u64) -> Timings = match kind.as_str() {
        "vector" => vector,
        "struct" => record_vector,
        "list" => linked_list,
        "map" => hash_map,
        "set" => |n| {
            set(
                n,
                HashSet::new(),
                HashSet::insert,
                HashSet::contains,
                |set| set.iter().copied().collect(),
                HashSet::remove,
            )
        },
        "ordset" => |n| {
            set(
                n,
                BTreeSet::new(),
                BTreeSet::insert,
                BTreeSet::contains,
                |set| set.iter().copied().collect(),
                BTreeSet::remove,
            )
        },
        "queue" => fifo,
        "stack" => lifo,
        "table" => table,
        "ordered_table" => ordered_table,
        "atomic" => atomic,
        "process_dict" => process_dict,
        _ => panic!("unknown data structure {kind}"),
    };
    for _ in 0..WARMUP {
        black_box(job(size));
    }
    let mut samples: [Vec<u128>; OPERATIONS.len()] =
        std::array::from_fn(|_| Vec::with_capacity(repetitions));
    for _ in 0..repetitions {
        for (slot, duration) in samples.iter_mut().zip(job(size)) {
            if let Some(duration) = duration {
                slot.push(duration);
            }
        }
    }
    for (operation, durations) in OPERATIONS.into_iter().zip(&mut samples) {
        if !durations.is_empty() {
            print_stats(operation, durations);
        }
    }
}
