use super::*;
use ucell_table::{
    bag::BagTable,
    cache::CacheTable,
    ordered_set::OrderedSetTable,
    snapshots::{Condition, SnapshotTable},
    zset::ZSetTable,
};

#[test]
fn observer_sparse_rows_and_table_directory_use_continuations() {
    let pool = Registry::default();
    for _ in 0..1000 {
        let table = ManagedTable::Set(SnapshotTable::new(1, usize::MAX, usize::MAX));
        pool.insert(1, Resource::Table(Box::new(TableEntry::new(table))))
            .unwrap();
    }
    let mut cursor = None;
    let mut count = 0;
    loop {
        let (total, rows) = pool.observer_tables(cursor, 48).unwrap();
        assert_eq!(total, 1000);
        for row in &rows {
            assert!(cursor.is_none_or(|c| row.id > c));
            cursor = Some(row.id);
        }
        count += rows.len();
        if rows.len() < 48 {
            break;
        }
    }
    assert_eq!(count, 1000);
    for table in [
        ManagedTable::Set(SnapshotTable::new(256, 100, 100)),
        ManagedTable::Cache(CacheTable::new(256, 100, 100)),
    ] {
        let Value::U64(id) = pool
            .insert(1, Resource::Table(Box::new(TableEntry::new(table))))
            .unwrap()
        else {
            panic!()
        };
        let (next, rows) = pool.observer_rows(id, 0, 4, None).unwrap().unwrap();
        assert!(rows.is_empty());
        assert_eq!(next, Some(8));
    }
}

#[test]
fn pages_across_all_table_kinds_and_private_access() {
    let pool = Registry::default();
    let set = SnapshotTable::new(4, 512, 65536);
    let ordered = OrderedSetTable::new(512, 65536);
    let zset = ZSetTable::new(512, 65536);
    let bag = BagTable::new(4, 512, 65536, false);
    let duplicate = BagTable::new(4, 512, 65536, true);
    let cache = CacheTable::new(4, 512, 65536);
    for i in 0..127u8 {
        let value = [i; 40];
        let k = vec![i].into_boxed_slice();
        set.put(k.clone(), value.to_vec().into(), Condition::Any)
            .unwrap();
        ordered
            .put(k.clone(), value.to_vec().into(), Condition::Any)
            .unwrap();
        zset.zadd(&k, i.into()).unwrap();
        cache.put(&k, &value).unwrap();
        for b in [&bag, &duplicate] {
            b.insert(vec![0].into(), value.to_vec().into()).unwrap();
        }
    }
    let mut ids = Vec::new();
    for t in [
        ManagedTable::Set(set),
        ManagedTable::OrderedSet(ordered),
        ManagedTable::ZSet(zset),
        ManagedTable::Cache(cache),
        ManagedTable::Bag(bag),
        ManagedTable::DuplicateBag(duplicate),
    ] {
        let Value::U64(id) = pool
            .insert(3, Resource::Table(Box::new(TableEntry::new(t))))
            .unwrap()
        else {
            panic!()
        };
        ids.push(id);
    }
    assert_eq!(pool.observer_tables(None, 2).unwrap().1.len(), 2);
    for id in ids {
        let mut count = 0;
        let mut cursor = 0;
        let mut unique = std::collections::HashSet::new();
        loop {
            let (next, rows) = pool
                .observer_rows(id, cursor, 7, Some(&[0]))
                .unwrap()
                .unwrap();
            assert!(rows.len() <= 7);
            count += rows.len();
            for r in rows {
                assert!(r.key.len() <= 32 && r.value.len() <= 32);
                assert!(unique.insert((r.key, r.value)));
            }
            if let Some(n) = next {
                assert_ne!(n, cursor);
                cursor = n;
            } else {
                break;
            }
        }
        assert_eq!(count, 127);
        {
            let state = pool.resources.read().unwrap();
            let (_, Resource::Table(entry)) = &state.entries[&id] else {
                panic!()
            };
            entry.set_access("private").unwrap();
        }
        assert!(pool.observer_rows(id, 0, 1, None).is_err());
    }
    pool.retire(3);
    assert_eq!(pool.observer_tables(None, 1).unwrap().0, 0);
}
