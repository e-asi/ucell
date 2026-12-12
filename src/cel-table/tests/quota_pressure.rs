use cel_table::snapshots::{Condition, Error, SnapshotTable};
use std::{borrow::Cow, sync::Barrier, thread, time::Instant};

fn put(t: &SnapshotTable, key: u64, v: &[u8]) -> Result<bool, Error> {
    t.put_bytes(Cow::Borrowed(&key.to_be_bytes()), v, Condition::Any)
}

#[test]
fn one_hot_key_can_reuse_the_byte_quota_after_other_shards_release_it() {
    const N: u64 = 256;
    const BYTES: usize = N as usize * 16;
    let t = SnapshotTable::new(32, N as usize, BYTES);
    for k in 0..N {
        assert_eq!(put(&t, k, &k.to_be_bytes()), Ok(true));
    }
    let key = 0u64.to_be_bytes();
    let before = t.get(&key).unwrap();
    assert_eq!(put(&t, 0, &[9; 9]), Err(Error::ByteLimit));
    assert_eq!(t.get(&key).unwrap().version, before.version);
    assert_eq!((t.len(), t.used_bytes()), (N as usize, BYTES));
    let start = Barrier::new(4);
    thread::scope(|s| {
        for lane in 0..4 {
            let (t, start) = (&t, &start);
            s.spawn(move || {
                start.wait();
                for k in ((lane + 1)..N).step_by(4) {
                    assert!(t.remove(&k.to_be_bytes(), None));
                }
            });
        }
    });
    assert_eq!((t.len(), t.used_bytes()), (1, 16));
    let big = vec![7; BYTES - key.len()];
    assert_eq!(put(&t, 0, &big), Ok(true));
    assert_eq!(before.bytes.as_slice(), &key);
    assert_eq!(t.get(&key).unwrap().bytes.as_slice(), big);
    assert_eq!(t.used_bytes(), BYTES);
    assert_eq!(t.clear(), 1);
    assert_eq!((t.len(), t.used_bytes()), (0, 0));
}

// Diagnostic only. Release timings never determine pass/fail on a shared CI host.
#[test]
#[ignore = "release diagnostic for full-table admission cost by shard count"]
fn full_table_admission_cost() {
    const N: u64 = 256;
    const OPS: u64 = 8192;
    for shards in [1, 8, 64] {
        let t = SnapshotTable::new(shards, N as usize, usize::MAX);
        for k in 0..N {
            put(&t, k, &[0; 8]).unwrap();
        }
        let time = |reject, count| {
            let start = Instant::now();
            for i in 0..count {
                if reject {
                    assert_eq!(put(&t, i + N, &[1; 8]), Err(Error::Full));
                } else {
                    assert_eq!(put(&t, i % N, &i.to_be_bytes()), Ok(true));
                }
            }
            start.elapsed().as_nanos() as f64 / count as f64
        };
        for reject in [false, true] {
            time(reject, N);
        }
        for trial in 0..6 {
            for reject in [trial % 2 == 1, trial % 2 == 0] {
                let ns = time(reject, OPS);
                println!("QUOTA_ROW {shards} {trial} {reject} {ns:.2}");
            }
        }
        assert_eq!((t.len(), t.used_bytes()), (N as usize, N as usize * 16));
    }
}
