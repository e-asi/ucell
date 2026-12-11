//! ETS OrderedSet random access, concurrent split/traversal, CAS, delete-recreate,
//! and batch counter consistency benchmark.
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Instant;
use cel_table::ets::{
    ColType, CounterOp, EtsError, EtsOrderedSet, EtsSet, KeyRef, RowPayload, RowSchema, ScalarKind,
};

fn make_row(schema: &RowSchema, key: u64, counter: i64, tag: u64) -> RowPayload {
    RowPayload::build(schema, &[key, counter as u64, tag], &[]).expect("build row")
}

fn row_key(schema: &RowSchema, row: &RowPayload) -> u64 {
    row.get_col(schema, 0).expect("key col").as_u64().expect("u64 key")
}

fn row_counter(schema: &RowSchema, row: &RowPayload) -> i64 {
    row.get_col(schema, 1).expect("counter col").as_i64().expect("i64 counter")
}

fn emit(case: &str, ops: u64, elapsed_s: f64, p50_us: f64, p95_us: f64) {
    let ops_per_sec = if elapsed_s > 0.0 { ops as f64 / elapsed_s } else { 0.0 };
    println!(
        "{{\"suite\":\"ets\",\"case\":\"{case}\",\"ops\":{ops},\"ops_per_sec\":{ops_per_sec:.1},\"p50_us\":{p50_us:.3},\"p95_us\":{p95_us:.3},\"verified\":true}}"
    );
}

fn percentile_us(samples: &mut [f64], pct: usize) -> f64 {
    if samples.is_empty() {
        return 0.0;
    }
    samples.sort_by(|a, b| a.total_cmp(b));
    let idx = ((samples.len() * pct).div_ceil(100)).saturating_sub(1).min(samples.len() - 1);
    samples[idx]
}

fn main() {
    let mut keys: u64 = 20_000;
    let mut ops: u64 = 40_000;
    let mut threads: usize = 4;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--quick" => {
                keys = 4_000;
                ops = 8_000;
                threads = 2;
            }
            "--keys" => keys = args.next().expect("--keys").parse().expect("u64"),
            "--ops" => ops = args.next().expect("--ops").parse().expect("u64"),
            "--threads" => threads = args.next().expect("--threads").parse().expect("usize"),
            other => panic!("unknown argument: {other}"),
        }
    }

    let schema = Arc::new(RowSchema::new(
        &[
            ColType::Fixed(ScalarKind::U64),
            ColType::Fixed(ScalarKind::I64),
            ColType::Fixed(ScalarKind::U64),
        ],
        0,
    ));
    let table = Arc::new(EtsOrderedSet::new(Arc::clone(&schema)));

    for k in 0..keys {
        assert!(table.insert(make_row(&schema, k, 0, k * 3)));
    }
    assert_eq!(table.len(), keys as usize);
    assert_eq!(row_key(&schema, &table.first().expect("first")), 0);
    assert_eq!(row_key(&schema, &table.last().expect("last")), keys - 1);

    // 1. Sequential next()
    let mut seq_lat = Vec::with_capacity(256);
    let seq_stride = (keys / 256).max(1);
    let t0 = Instant::now();
    let mut seq_count = 0u64;
    let mut cur = table.first();
    let mut prev_k: Option<u64> = None;
    while let Some(row) = cur {
        let k = row_key(&schema, &row);
        if let Some(pk) = prev_k {
            assert_eq!(k, pk + 1, "sequential next key gap");
        }
        prev_k = Some(k);
        seq_count += 1;
        let s0 = if seq_count.is_multiple_of(seq_stride) { Some(Instant::now()) } else { None };
        cur = table.next(KeyRef::U64(k));
        if let Some(s) = s0 {
            seq_lat.push(s.elapsed().as_secs_f64() * 1e6);
        }
    }
    assert_eq!(seq_count, keys);
    let seq_s = t0.elapsed().as_secs_f64();
    emit("ordered_next_sequential", seq_count, seq_s, percentile_us(&mut seq_lat, 50), percentile_us(&mut seq_lat, 95));

    // 2. Random next()
    let mut rng = 0x9E37_79B9_7F4A_7C15u64;
    let mut rand_lat = Vec::with_capacity(256);
    let t0 = Instant::now();
    for i in 0..ops {
        rng = rng.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        let q = rng % (keys - 1);
        let s0 = if i % (ops / 256).max(1) == 0 { Some(Instant::now()) } else { None };
        let next_row = table.next(KeyRef::U64(q)).expect("random next must exist");
        if let Some(s) = s0 {
            rand_lat.push(s.elapsed().as_secs_f64() * 1e6);
        }
        assert_eq!(row_key(&schema, &next_row), q + 1);
    }
    let rand_s = t0.elapsed().as_secs_f64();
    emit("ordered_next_random", ops, rand_s, percentile_us(&mut rand_lat, 50), percentile_us(&mut rand_lat, 95));

    // 3. Hot-repeated next()
    let hot_key = keys / 2;
    let mut hot_lat = Vec::with_capacity(256);
    let t0 = Instant::now();
    for i in 0..ops {
        let s0 = if i % (ops / 256).max(1) == 0 { Some(Instant::now()) } else { None };
        let next_row = table.next(KeyRef::U64(hot_key)).expect("hot next");
        if let Some(s) = s0 {
            hot_lat.push(s.elapsed().as_secs_f64() * 1e6);
        }
        assert_eq!(row_key(&schema, &next_row), hot_key + 1);
    }
    let hot_s = t0.elapsed().as_secs_f64();
    emit("ordered_next_hot", ops, hot_s, percentile_us(&mut hot_lat, 50), percentile_us(&mut hot_lat, 95));

    // 4. CAS, delete-and-recreate, and batch counter failure semantics
    let cas_key = keys / 3;
    let (v0, _) = table.lookup_versioned(KeyRef::U64(cas_key)).expect("lookup_versioned");
    assert!(table.compare_exchange(v0, make_row(&schema, cas_key, 10, 1)));
    assert!(!table.compare_exchange(v0, make_row(&schema, cas_key, 20, 2)), "stale CAS must fail");
    let (v1, r1) = table.lookup_versioned(KeyRef::U64(cas_key)).expect("lookup_versioned v1");
    assert!(v1 > v0);
    assert_eq!(row_counter(&schema, &r1), 10);

    // Delete & recreate: recreated version must stay strictly above prior versions (no ABA)
    assert!(table.delete(KeyRef::U64(cas_key)));
    assert!(table.lookup(KeyRef::U64(cas_key)).is_none());
    assert!(!table.compare_exchange(v1, make_row(&schema, cas_key, 30, 3)), "CAS on deleted key must fail");
    assert!(table.insert(make_row(&schema, cas_key, 42, 4)));
    let (v_recreated, r_recreated) = table.lookup_versioned(KeyRef::U64(cas_key)).expect("recreated");
    assert!(v_recreated > v1, "recreated version {v_recreated} must exceed deleted version {v1}");
    assert!(!table.compare_exchange(v0, make_row(&schema, cas_key, 99, 9)), "stale v0 CAS after recreate must fail");
    assert!(!table.compare_exchange(v1, make_row(&schema, cas_key, 99, 9)), "stale v1 CAS after recreate must fail");
    assert_eq!(row_counter(&schema, &r_recreated), 42);

    // Multi-op batch counter rollback: [valid, invalid] must leave row untouched
    let ok_vals = table
        .update_counters_default(
            KeyRef::U64(cas_key),
            &[CounterOp::add(1, 8)],
            Some(make_row(&schema, cas_key, 0, 0)),
        )
        .expect("valid counter update");
    assert_eq!(ok_vals, vec![50]);
    let err = table.update_counters_default(
        KeyRef::U64(cas_key),
        &[CounterOp::add(1, 7), CounterOp::add(0, 1)],
        Some(make_row(&schema, cas_key, 0, 0)),
    );
    assert!(matches!(err, Err(EtsError::ImmutableKeyColumn(0))));
    assert_eq!(row_counter(&schema, &table.lookup(KeyRef::U64(cas_key)).expect("unchanged")), 50);

    // Same delete+recreate & multi-op rollback invariants on EtsSet
    let hash_table = EtsSet::new(Arc::clone(&schema));
    assert!(hash_table.insert(make_row(&schema, cas_key, 10, 1)));
    let (hv0, _) = hash_table.lookup_versioned(KeyRef::U64(cas_key)).expect("hash v0").expect("hash v0 some");
    assert!(hash_table.delete(KeyRef::U64(cas_key)).expect("hash delete"));
    assert!(hash_table.insert(make_row(&schema, cas_key, 42, 2)));
    let (hv1, _) = hash_table.lookup_versioned(KeyRef::U64(cas_key)).expect("hash v1").expect("hash v1 some");
    assert!(hv1 > hv0, "EtsSet recreated version {hv1} must exceed {hv0}");
    assert!(!hash_table.compare_exchange(hv0, make_row(&schema, cas_key, 99, 9)));
    let herr = hash_table.update_counters_default(
        KeyRef::U64(cas_key),
        &[CounterOp::add(1, 7), CounterOp::add(0, 1)],
        Some(make_row(&schema, cas_key, 0, 0)),
    );
    assert!(matches!(herr, Err(EtsError::ImmutableKeyColumn(0))));
    assert_eq!(row_counter(&schema, &hash_table.lookup(KeyRef::U64(cas_key)).expect("hash unchanged").expect("hash unchanged some")), 42);

    // 5. Concurrent insert + partition split + traversal
    let extra_per_writer = keys / 2;
    let writers = (threads / 2).max(1);
    let readers = (threads - writers).max(1);
    let done = Arc::new(AtomicBool::new(false));
    let total_reads = Arc::new(AtomicU64::new(0));
    let t0 = Instant::now();
    let mut handles = Vec::new();
    for w in 0..writers {
        let t = Arc::clone(&table);
        let s = Arc::clone(&schema);
        handles.push(thread::spawn(move || {
            let base = keys + (w as u64) * extra_per_writer;
            for i in 0..extra_per_writer {
                assert!(t.insert(make_row(&s, base + i, i as i64, w as u64)));
            }
        }));
    }
    for _ in 0..readers {
        let t = Arc::clone(&table);
        let s = Arc::clone(&schema);
        let done_flag = Arc::clone(&done);
        let reads = Arc::clone(&total_reads);
        handles.push(thread::spawn(move || {
            let mut steps = 0u64;
            while !done_flag.load(Ordering::Relaxed) {
                let mut cur = t.first();
                let mut prev: Option<u64> = None;
                let mut hop = 0u32;
                while let Some(row) = cur {
                    let k = row_key(&s, &row);
                    if let Some(pk) = prev {
                        assert!(k > pk, "concurrent next must be strictly increasing: {pk} -> {k}");
                    }
                    prev = Some(k);
                    steps += 1;
                    hop += 1;
                    if hop >= 512 {
                        break;
                    }
                    cur = t.next(KeyRef::U64(k));
                }
            }
            reads.fetch_add(steps, Ordering::Relaxed);
        }));
    }
    for h in handles.drain(..writers) {
        h.join().expect("writer thread");
    }
    done.store(true, Ordering::Relaxed);
    for h in handles {
        h.join().expect("reader thread");
    }
    let conc_s = t0.elapsed().as_secs_f64();
    let expected_total = keys + (writers as u64) * extra_per_writer;
    assert_eq!(table.len(), expected_total as usize);
    assert_eq!(row_key(&schema, &table.first().expect("final first")), 0);
    assert_eq!(row_key(&schema, &table.last().expect("final last")), expected_total - 1);
    let total_ops = (writers as u64) * extra_per_writer + total_reads.load(Ordering::Relaxed);
    emit("ordered_concurrent_split_traverse", total_ops, conc_s, (conc_s * 1e6) / total_ops.max(1) as f64, (conc_s * 1e6) / total_ops.max(1) as f64);
}
