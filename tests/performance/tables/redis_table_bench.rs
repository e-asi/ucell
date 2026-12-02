//! Release micro-benchmark for Redis-style `CacheTable` (TTL + sampled LRU) and `ZSetTable`.
//! Run: `cargo run --release --locked -p ucell-table --example redis_table_bench`

use std::sync::Arc;
use std::thread;
use std::time::Instant;
use ucell_table::cache::CacheTable;
use ucell_table::zset::ZSetTable;

fn main() {
    let n = 100_000usize;
    let keys: Vec<Vec<u8>> = (0..n).map(|i| format!("key:{i:08}").into_bytes()).collect();
    let val = b"payload_value_32_bytes_benchmark";

    // 1. CacheTable single-thread put & get
    let cache = Arc::new(CacheTable::new(32, n * 2, 64 * 1024 * 1024));
    let t0 = Instant::now();
    for k in &keys {
        assert!(cache.put_ex(k, val, 60_000).unwrap());
    }
    let dt_put = t0.elapsed();
    assert!(matches!(cache.ttl(&keys[0]), Some(1..=60_000)));
    let t1 = Instant::now();
    let mut hits = 0usize;
    for k in &keys {
        if cache.get(k).is_some() {
            hits += 1;
        }
    }
    let dt_get = t1.elapsed();
    assert_eq!(hits, n);
    println!(
        "cache::put_ex (1T, {} ops): {:.2}M ops/s ({:.2?})",
        n,
        (n as f64 / dt_put.as_secs_f64()) / 1e6,
        dt_put
    );
    println!(
        "cache::get    (1T, {} ops): {:.2}M ops/s ({:.2?})",
        n,
        (n as f64 / dt_get.as_secs_f64()) / 1e6,
        dt_get
    );

    // 2. CacheTable 2-thread concurrent get (read-lock-only LRU)
    let keys_arc = Arc::new(keys.clone());
    let t2 = Instant::now();
    let handles: Vec<_> = (0..2)
        .map(|_| {
            let c = Arc::clone(&cache);
            let ks = Arc::clone(&keys_arc);
            thread::spawn(move || {
                let mut h = 0usize;
                for k in ks.iter() {
                    if c.get(k).is_some() {
                        h += 1;
                    }
                }
                h
            })
        })
        .collect();
    let total_hits: usize = handles.into_iter().map(|h| h.join().unwrap()).sum();
    let dt_get_2t = t2.elapsed();
    assert_eq!(total_hits, n * 2);
    println!(
        "cache::get    (2T, {} ops): {:.2}M ops/s ({:.2?})",
        n * 2,
        ((n * 2) as f64 / dt_get_2t.as_secs_f64()) / 1e6,
        dt_get_2t
    );

    // 3. CacheTable LRU eviction steady-state (cap = 4096, 100k inserts)
    let lru = CacheTable::new(32, 4096, 16 * 1024 * 1024);
    let t3 = Instant::now();
    for k in &keys {
        assert!(lru.put(k, val).unwrap());
    }
    let dt_lru = t3.elapsed();
    assert!(lru.len() <= 4096);
    assert_eq!(lru.stats().evictions, (n - lru.len()) as u64);
    println!(
        "cache::lru_evict (1T, {} ops, cap=4096): {:.2}M ops/s ({:.2?}, evictions={})",
        n,
        (n as f64 / dt_lru.as_secs_f64()) / 1e6,
        dt_lru,
        lru.stats().evictions
    );

    // 4. ZSetTable zadd + zscore + zrevrange top-10
    let zset = ZSetTable::new(n * 2, 64 * 1024 * 1024);
    let t4 = Instant::now();
    for (i, k) in keys.iter().enumerate() {
        assert!(zset.zadd(k, (i % 10_000) as f64).unwrap());
    }
    let dt_zadd = t4.elapsed();
    let t5 = Instant::now();
    let mut zhits = 0usize;
    for k in &keys {
        if zset.zscore(k).is_some() {
            zhits += 1;
        }
    }
    let dt_zscore = t5.elapsed();
    assert_eq!(zhits, n);
    let top10 = zset.zrevrange(0, 9, 10);
    assert_eq!(top10.len(), 10);
    println!(
        "zset::zadd    (1T, {} ops): {:.2}M ops/s ({:.2?})",
        n,
        (n as f64 / dt_zadd.as_secs_f64()) / 1e6,
        dt_zadd
    );
    println!(
        "zset::zscore  (1T, {} ops): {:.2}M ops/s ({:.2?})",
        n,
        (n as f64 / dt_zscore.as_secs_f64()) / 1e6,
        dt_zscore
    );

    let t6 = Instant::now();
    for (i, k) in keys.iter().enumerate() {
        let ascending = (i % 10_000) * (n / 10_000) + i / 10_000;
        assert_eq!(zset.zrevrank(k), Some(n - 1 - ascending));
    }
    let dt_zrank = t6.elapsed();
    println!(
        "zset::zrevrank(1T, {} ops, N={}): {:.2}M ops/s ({:.2?})",
        n,
        n,
        (n as f64 / dt_zrank.as_secs_f64()) / 1e6,
        dt_zrank
    );
}
