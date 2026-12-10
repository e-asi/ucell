//! End-to-end UCell `.cer` Actor + Cranelift JIT benchmark for ETS row tables.
use cel_eval::resident::{Plan, Session};
use celc_mir::sum_layout::Value;
use std::time::{Duration, Instant};



fn call(session: &mut Session, id: u32, arguments: Vec<Value>) -> Value {
    let result = session
        .request_values(id, arguments, Instant::now() + Duration::from_secs(30))
        .unwrap()
        .outcome;
    assert_eq!(result.error, None, "handler error: {:?}", result.error);
    result.reply.unwrap()
}

fn fmt_rate(ops: u64, secs: f64) -> String {
    format!("{:.2}M/s ({:.2} ms)", ops as f64 / secs / 1e6, secs * 1e3)
}

fn main() {
    let n: u64 = 100_000;
    let program = std::fs::read_to_string("tests/performance/tables/ets_actor_jit.cer").unwrap();
    let plan = Plan::compile(&program, "EtsBench", Default::default()).expect("compile ets_actor_jit.cer");
    let mut session = plan.start().expect("start EtsBench actor");

    let find = |name: &str| {
        session
            .contract()
            .handlers
            .iter()
            .find(|h| h.name == name)
            .unwrap_or_else(|| panic!("missing handler {name}"))
            .id
    };
    let open = find("Open");
    let fill = find("Fill");
    let lookup_elem = find("LookupElem");
    let update_counter = find("UpdateCounter");
    let update_elem = find("UpdateElem");
    let member = find("Member");
    let select_count = find("SelectCount");
    let size = find("Size");

    let table = call(&mut session, open, vec![]);
    assert_ne!(table, Value::U64(0), "Open returned 0");

    // 1. Insert 100K rows via .cer loop
    let t0 = Instant::now();
    let inserted = call(&mut session, fill, vec![table.clone(), Value::U64(n)]);
    let dt_fill = t0.elapsed();
    assert_eq!(inserted, Value::U64(n));
    assert_eq!(call(&mut session, size, vec![table.clone()]), Value::U64(n));
    println!("CER+JIT EtsSet insert (100K rows):          {}", fmt_rate(n, dt_fill.as_secs_f64()));

    // 2. Lookup element u64 (100K ops, Cranelift JIT register fast path + #Player.score)
    let t0 = Instant::now();
    let acc = call(&mut session, lookup_elem, vec![table.clone(), Value::U64(n)]);
    let dt_le = t0.elapsed();
    assert_eq!(acc, Value::U64(n * (n - 1) / 2));
    println!("CER+JIT EtsSet lookup_element_u64 (100K):   {}", fmt_rate(n, dt_le.as_secs_f64()));

    // 3. Member u64 (100K ops, Cranelift JIT register fast path)
    let t0 = Instant::now();
    let hits = call(&mut session, member, vec![table.clone(), Value::U64(n)]);
    let dt_mem = t0.elapsed();
    assert_eq!(hits, Value::U64(n));
    println!("CER+JIT EtsSet member_u64 (100K):           {}", fmt_rate(n, dt_mem.as_secs_f64()));

    // 4. Update element u64 (100K ops, Cranelift JIT + lock-free AtomicU64 under read lock)
    let t0 = Instant::now();
    let upd = call(&mut session, update_elem, vec![table.clone(), Value::U64(n)]);
    let dt_ue = t0.elapsed();
    assert_eq!(upd, Value::U64(n));
    println!("CER+JIT EtsSet update_element_u64 (100K):   {}", fmt_rate(n, dt_ue.as_secs_f64()));

    // 5. Update counter u64 on 1024 hot keys (100K ops, Cranelift JIT + lock-free AtomicU64)
    let t0 = Instant::now();
    let _last = call(&mut session, update_counter, vec![table.clone(), Value::U64(n), Value::U64(1024)]);
    let dt_uc = t0.elapsed();
    println!("CER+JIT EtsSet update_counter_u64 (100K):   {}", fmt_rate(n, dt_uc.as_secs_f64()));

    // 6. Pushed-down select_count_filter (100K rows scanned under shard read locks)
    let t0 = Instant::now();
    let cnt = call(&mut session, select_count, vec![table.clone()]);
    let dt_sc = t0.elapsed();
    assert_eq!(cnt, Value::U64(50_000));
    println!("CER+JIT EtsSet select_count_filter (100K):  {}", fmt_rate(n, dt_sc.as_secs_f64()));
}
