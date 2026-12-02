//! Performance benchmark for all 4 ETS-style tables in `ucell-table`:
//! - `SnapshotTable` (`set`): single-thread & 4-thread concurrent put/get/update_counter/scan
//! - `OrderedSetTable` (`ordered_set`): put/get/first/next/prefix/range
//! - `BagTable` (`bag` and `duplicate_bag`): insert/lookup/contains/delete_object

use std::sync::Arc;
use std::thread;
use std::time::Instant;
use ucell_table::bag::BagTable;
use ucell_table::ordered_set::OrderedSetTable;
use ucell_table::snapshots::{Condition, SnapshotTable};
mod ets_operations;

fn report(name: &str, ops: usize, elapsed_ns: u128) {
    let ns_per_op = elapsed_ns as f64 / ops as f64;
    let ops_per_sec = (ops as f64) / (elapsed_ns as f64 / 1e9);
    println!("{name:<42} {ops:>9} ops  {ns_per_op:>7.1} ns/op  {ops_per_sec:>12.0} ops/s");
}

fn bench_set_single() {
    let n = 100_000usize;
    let t = SnapshotTable::new(32, n + 1, 32 * 1024 * 1024);
    let keys: Vec<Box<[u8]>> = (0..n)
        .map(|i| format!("key:{i:08}").into_bytes().into_boxed_slice())
        .collect();
    let val: Box<[u8]> = b"payload-0123456789abcdef".to_vec().into_boxed_slice();

    let t0 = Instant::now();
    for k in &keys {
        t.put(k.clone(), val.clone(), Condition::Any).unwrap();
    }
    report("set::put (1T, 32 shards)", n, t0.elapsed().as_nanos());

    let t0 = Instant::now();
    let mut hits = 0usize;
    for k in &keys {
        if t.get(k).is_some() {
            hits += 1;
        }
    }
    assert_eq!(hits, n);
    report("set::get (1T, 32 shards)", n, t0.elapsed().as_nanos());

    t.put(
        b"counter".to_vec().into_boxed_slice(),
        Box::new(0i64.to_be_bytes()),
        Condition::Absent,
    )
    .unwrap();
    let c_ops = 200_000usize;
    let t0 = Instant::now();
    for _ in 0..c_ops {
        let _ = t.update_counter(b"counter", 1).unwrap();
    }
    report("set::update_counter (1T)", c_ops, t0.elapsed().as_nanos());

    let t0 = Instant::now();
    let mut cursor = 0u64;
    let mut scanned = 0usize;
    loop {
        let (next, page) = t.scan(cursor, 256, 512 * 1024).unwrap();
        scanned += page.len();
        if next == 0 {
            break;
        }
        cursor = next;
    }
    assert!(scanned >= n);
    report("set::scan (full table, 256/page)", scanned, t0.elapsed().as_nanos());
}

fn bench_set_concurrent() {
    let threads = std::thread::available_parallelism().map_or(2, |n| n.get().min(4));
    let per_thread = 100_000usize;
    let total = threads * per_thread;
    let t = Arc::new(SnapshotTable::new(32, total, 64 * 1024 * 1024));
    let all_keys: Vec<Vec<Box<[u8]>>> = (0..threads)
        .map(|tid| {
            (0..per_thread)
                .map(|i| format!("t{tid}:{i:07}").into_bytes().into_boxed_slice())
                .collect()
        })
        .collect();
    let val: Box<[u8]> = b"concurrent-value-1234567".to_vec().into_boxed_slice();

    let t0 = Instant::now();
    thread::scope(|s| {
        for keys in &all_keys {
            let t = Arc::clone(&t);
            let val = val.clone();
            s.spawn(move || {
                for key in keys {
                    t.put(key.clone(), val.clone(), Condition::Any).unwrap();
                }
            });
        }
    });
    report(
        &format!("set::put ({threads}T concurrent, atomic quota)"),
        total,
        t0.elapsed().as_nanos(),
    );

    let t0 = Instant::now();
    thread::scope(|s| {
        for keys in &all_keys {
            let t = Arc::clone(&t);
            s.spawn(move || {
                let mut hits = 0usize;
                for key in keys {
                    if t.get(key).is_some() {
                        hits += 1;
                    }
                }
                assert_eq!(hits, per_thread);
            });
        }
    });
    report(&format!("set::get ({threads}T concurrent)"), total, t0.elapsed().as_nanos());
}

fn bench_ordered_set() {
    let n = 50_000usize;
    let t = OrderedSetTable::new(n, 32 * 1024 * 1024);
    let keys: Vec<Box<[u8]>> = (0..n)
        .map(|i| format!("ord:{:03}:{:05}", i % 100, i).into_bytes().into_boxed_slice())
        .collect();
    let val: Box<[u8]> = b"ordered-payload-01234567".to_vec().into_boxed_slice();

    let t0 = Instant::now();
    for k in &keys {
        t.put(k.clone(), val.clone(), Condition::Any).unwrap();
    }
    report("ordered_set::put (BTreeMap)", n, t0.elapsed().as_nanos());

    let t0 = Instant::now();
    let mut hits = 0usize;
    for k in &keys {
        if t.get(k).is_some() {
            hits += 1;
        }
    }
    assert_eq!(hits, n);
    report("ordered_set::get (BTreeMap)", n, t0.elapsed().as_nanos());

    let prefix_ops = 2_000usize;
    let t0 = Instant::now();
    let mut rows = 0usize;
    for i in 0..prefix_ops {
        let p = format!("ord:{:03}:", i % 100);
        rows += t.prefix(p.as_bytes(), 64, 512 * 1024).unwrap().len();
    }
    assert!(rows > 0);
    report("ordered_set::prefix (limit=64)", prefix_ops, t0.elapsed().as_nanos());
}

fn bench_bags() {
    let n = 50_000usize;
    let bag_keys: Vec<Box<[u8]>> = (0..1000)
        .map(|i| format!("k:{i:04}").into_bytes().into_boxed_slice())
        .collect();
    let bag_vals: Vec<Box<[u8]>> = (0..n)
        .map(|i| format!("v:{i:06}").into_bytes().into_boxed_slice())
        .collect();

    let bag = BagTable::new_bag(32, n, 32 * 1024 * 1024);
    let t0 = Instant::now();
    for i in 0..n {
        assert!(bag.insert(bag_keys[i % 1000].clone(), bag_vals[i].clone()).unwrap());
    }
    report("bag::insert (50 vals/key, dedup)", n, t0.elapsed().as_nanos());

    let dup = BagTable::new_duplicate_bag(32, n, 32 * 1024 * 1024);
    let t0 = Instant::now();
    for i in 0..n {
        assert!(dup.insert(bag_keys[i % 1000].clone(), bag_vals[i % 10].clone()).unwrap());
    }
    report("duplicate_bag::insert (50 vals/key)", n, t0.elapsed().as_nanos());

    let lookups = 20_000usize;
    let t0 = Instant::now();
    let mut total = 0usize;
    for i in 0..lookups {
        total += bag.lookup(&bag_keys[i % 1000], 512 * 1024).unwrap().len();
    }
    assert_eq!(total, lookups * 50);
    report("bag::lookup (50 vals/key)", lookups, t0.elapsed().as_nanos());
}

fn main() {
    if std::env::args().nth(1).as_deref() == Some("--paired-ops") {
        let n = std::env::args().nth(2).expect("row count").parse().unwrap();
        ets_operations::run(n);
        return;
    }
    if std::env::args().nth(1).as_deref() == Some("--hot-bag") {
        let n: usize = std::env::args().nth(2).map_or(20_000, |s| s.parse().unwrap());
        let table = BagTable::new_bag(32, n, 8 * n + 3);
        for i in 0..n {
            assert!(table.insert(Box::from(&b"hot"[..]), Box::new((i as u64).to_be_bytes())).unwrap());
        }
        let start = Instant::now();
        for i in 0..n {
            assert_eq!(table.delete_object(b"hot", &(i as u64).to_be_bytes()), 1);
        }
        assert_eq!((table.len(), table.used_bytes()), (0, 0));
        let elapsed = start.elapsed();
        if std::env::args().any(|s| s == "--json") {
            println!("{{\"phase\":\"Delete\",\"mops\":{:.6}}}", n as f64 / elapsed.as_secs_f64() / 1e6);
        } else {
            report("bag::delete_object (one shared key)", n, elapsed.as_nanos());
        }
        return;
    }
    println!("=== UCell ETS Table Performance Benchmark ===");
    bench_set_single();
    bench_set_concurrent();
    bench_ordered_set();
    bench_bags();
}
