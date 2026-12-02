use std::time::Instant;
use ucell_table::bag::BagTable;
use ucell_table::ordered_set::OrderedSetTable;
use ucell_table::snapshots::{Condition, SnapshotTable};

fn emit(phase: &str, start: Instant, operations: usize) {
    let mops = operations as f64 / start.elapsed().as_secs_f64() / 1e6;
    println!("{{\"phase\":\"{phase}\",\"operations\":{operations},\"mops\":{mops:.8}}}");
}

pub fn run(n: usize) {
    assert!(n > 0 && n <= usize::MAX / 16);
    let set = SnapshotTable::new(32, n, 16 * n);
    let counter = 0u64.to_be_bytes();
    set.put(
        Box::new(counter),
        Box::new(0i64.to_be_bytes()),
        Condition::Any,
    )
    .unwrap();
    let start = Instant::now();
    for expected in 1..=n {
        assert_eq!(set.update_counter(&counter, 1).unwrap(), expected as i64);
    }
    emit("Counter", start, n);

    for id in 0..n {
        let key = (id as u64).to_be_bytes();
        set.put(Box::new(key), Box::new(key), Condition::Any)
            .unwrap();
    }
    let start = Instant::now();
    let (mut cursor, mut seen, mut sum) = (0, 0, 0u128);
    loop {
        let (next, page) = set.scan(cursor, 256, 512 * 1024).unwrap();
        for (key, row) in page {
            assert_eq!(&*key, &*row.bytes);
            sum += u64::from_be_bytes(key.as_ref().try_into().unwrap()) as u128;
            seen += 1;
        }
        cursor = next;
        if cursor == 0 {
            break;
        }
    }
    assert_eq!((seen, sum), (n, n as u128 * (n - 1) as u128 / 2));
    emit("Scan", start, n);
    drop(set);

    let ordered = OrderedSetTable::new(n, 16 * n);
    for id in 0..n {
        let key = (id as u64).to_be_bytes();
        ordered
            .put(Box::new(key), Box::new(key), Condition::Any)
            .unwrap();
    }
    let start = Instant::now();
    let mut entry = ordered.first();
    let mut index = 0u64;
    while let Some((key, row)) = entry {
        assert_eq!(&*key, &index.to_be_bytes());
        assert_eq!(&*key, &*row.bytes);
        index += 1;
        entry = ordered.next(&key);
    }
    assert_eq!(index, n as u64);
    emit("OrderedWalk", start, n);
    drop(ordered);

    let bag = BagTable::new_bag(32, n, 16 * n);
    for id in 0..n {
        let k = Box::new((id as u64 / 8).to_be_bytes());
        let v = Box::new((id as u64).to_be_bytes());
        assert!(bag.insert(k.clone(), v.clone()).unwrap());
        assert!(!bag.insert(k, v).unwrap());
    }
    let groups = n.div_ceil(8);
    let start = Instant::now();
    for group in 0..groups {
        let values = bag
            .lookup(&(group as u64).to_be_bytes(), 512 * 1024)
            .unwrap();
        assert_eq!(values.len(), (n - group * 8).min(8));
    }
    emit("BagLookup", start, groups);
    drop(bag);

    let duplicate = BagTable::new_duplicate_bag(32, n, 16 * n);
    let start = Instant::now();
    for id in 0..n {
        let k = (id as u64 / 8).to_be_bytes();
        assert!(duplicate.insert(Box::new(k), Box::new(k)).unwrap());
    }
    assert_eq!(duplicate.len(), n);
    emit("DuplicateInsert", start, n);
    for group in 0..groups {
        let k = (group as u64).to_be_bytes();
        assert_eq!(duplicate.delete_object(&k, &k), (n - group * 8).min(8));
    }
    assert_eq!(duplicate.len(), 0);
}
