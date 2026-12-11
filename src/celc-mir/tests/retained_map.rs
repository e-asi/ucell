//! Public MIR value path. The native JIT has its own map representation.
use celc_mir::{ordered_map::OrderedMap, sum_layout::Value};
use std::time::{Duration, Instant};

fn lookup(map: &OrderedMap, key: &Value) -> u64 {
    match map.get(key) {
        Some(Value::U64(v)) => *v,
        _ => panic!("missing scalar value"),
    }
}

fn sample(n: u64, updates: u64, retained: bool) -> (Duration, u64) {
    let mut m = OrderedMap::default();
    for i in 0..n {
        m.put(Value::U64(i), Value::U64(i));
    }
    let mut checksum = 0;
    let start = Instant::now();
    for i in 0..updates {
        let k = Value::U64(i % n);
        let value = Value::U64(i + n + 1);
        let old = if retained {
            let previous = m.clone();
            m.put(k.clone(), value);
            lookup(&previous, &k)
        } else {
            let old = lookup(&m, &k);
            m.put(k.clone(), value);
            old
        };
        checksum += old + lookup(&m, &k);
    }
    let elapsed = start.elapsed();
    let expected: u64 = (0..updates)
        .map(|i| (if i < n { i } else { i + 1 }) + i + n + 1)
        .sum();
    assert_eq!(checksum, expected);
    assert_eq!(m.len(), n as usize);
    for k in 0..n {
        let want = if k >= updates {
            k
        } else {
            k + ((updates - 1 - k) / n) * n + n + 1
        };
        assert_eq!(lookup(&m, &Value::U64(k)), want);
    }
    (elapsed, checksum)
}

#[test]
fn live_snapshots_and_unique_updates_agree() {
    for n in [1, 7, 8, 9, 64, 256] {
        for count in [n - 1, 3 * n + 1] {
            assert_eq!(sample(n, count, true).1, sample(n, count, false).1);
        }
    }
}

#[test]
#[ignore = "timing fixture for the paired retained-map runner"]
fn timed_retained_map() {
    let trial: usize = std::env::var("UCELL_MAP_TRIAL").unwrap().parse().unwrap();
    let sizes = [64, 256, 1024];
    for j in 0..sizes.len() {
        let n = sizes[(j + trial) % sizes.len()];
        for retained in [!trial.is_multiple_of(2), trial.is_multiple_of(2)] {
            sample(n, 2 * n, retained);
            let updates = 16_384;
            let (elapsed, checksum) = sample(n, updates, retained);
            println!(
                "MAP_ROW {n} {} {updates} {checksum} {}",
                u8::from(retained),
                elapsed.as_nanos()
            );
        }
    }
}
