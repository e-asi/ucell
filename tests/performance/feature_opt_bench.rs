use std::{
    hint::black_box,
    sync::{Arc, Barrier},
    thread,
    time::{Duration, Instant},
};
use cel_code_lifetime::CodeImage;
use cel_eval::{Mode, Options, PreparedSyncProgram, evaluate};
use cel_nested_vm::wait_registry::{WaitRegistry, WaitSource};
use cel_scheduler::{Runnable, Scheduler};
use celc_mir::sum_layout::Value;

#[global_allocator]
static ALLOCATOR: cel_allocator::RuntimeAllocator = cel_allocator::RuntimeAllocator;

struct NoopTask;
impl Runnable for NoopTask {
    fn run(&self, _budget: usize) -> bool {
        false
    }
}

fn bench_options() -> Options {
    Options::default()
}

fn median(mut values: Vec<f64>) -> f64 {
    values.sort_by(f64::total_cmp);
    values[values.len() / 2]
}

fn bench_compiled(name: &str, source: &str, ops_per_run: u64, expected: i64) -> f64 {
    const WARMUP: usize = 2;
    const SAMPLES: usize = 7;

    let t_compile = Instant::now();
    let compiled = PreparedSyncProgram::compile_standalone(source, "<bench>")
        .unwrap_or_else(|e| panic!("{name} compile failed: {e:?}"))
        .unwrap_or_else(|| panic!("{name} did not produce a compiled program"));
    let compile_ms = t_compile.elapsed().as_secs_f64() * 1e3;

    let mut samples_us = Vec::with_capacity(SAMPLES);
    for trial in 0..WARMUP + SAMPLES {
        let start = Instant::now();
        let exec = black_box(
            compiled
                .run_entry("main", bench_options())
                .unwrap_or_else(|e| panic!("{name} run failed: {e:?}")),
        );
        let us = start.elapsed().as_secs_f64() * 1e6;
        assert_eq!(exec.outcome.error, None, "{name}: {:?}", exec.outcome);
        assert_eq!(exec.outcome.reply, Some(Value::I64(expected)), "{name}");
        if trial >= WARMUP {
            samples_us.push(us);
        }
    }
    let med_us = median(samples_us);
    let ns_per_op = (med_us * 1e3) / (ops_per_run as f64);
    let mops = (ops_per_run as f64) / med_us;
    println!(
        "{name:<40} | {med_us:>9.1} us | {ns_per_op:>8.2} ns/op | {mops:>7.2} Mops/s | compile {compile_ms:>5.1} ms"
    );
    ns_per_op
}

fn bench_eval(name: &str, source: &str, ops_per_run: u64, expected: i64) -> f64 {
    const WARMUP: usize = 1;
    const SAMPLES: usize = 5;

    let mut samples_us = Vec::with_capacity(SAMPLES);
    for trial in 0..WARMUP + SAMPLES {
        let start = Instant::now();
        let exec = black_box(
            evaluate(source, Mode::Program, bench_options())
                .unwrap_or_else(|e| panic!("{name} eval failed: {e:?}")),
        );
        let us = start.elapsed().as_secs_f64() * 1e6;
        assert_eq!(exec.outcome.error, None, "{name}: {:?}", exec.outcome);
        assert_eq!(exec.outcome.reply, Some(Value::I64(expected)), "{name}");
        if trial >= WARMUP {
            samples_us.push(us);
        }
    }
    let med_us = median(samples_us);
    let ns_per_op = (med_us * 1e3) / (ops_per_run as f64);
    let mops = (ops_per_run as f64) / med_us;
    println!(
        "{name:<40} | {med_us:>9.1} us | {ns_per_op:>8.2} ns/op | {mops:>7.2} Mops/s | (includes eval)"
    );
    ns_per_op
}

fn bench_wait_registry(threads: usize, ops_per_thread: u64, sharded_timers: bool) {
    let mut scheduler = Scheduler::new(threads.max(1), 64);
    let registry = Arc::new(WaitRegistry::new(scheduler.handle(), 262_144).unwrap());
    if sharded_timers {
        registry.enable_sharded_timers(threads.max(2));
    }
    let code = Arc::new(CodeImage::new(1, [0u8; 32], 1, ()));
    let task: Arc<dyn Runnable> = Arc::new(NoopTask);
    let barrier = Arc::new(Barrier::new(threads));

    let start = Instant::now();
    thread::scope(|s| {
        for tid in 0..threads {
            let registry = Arc::clone(&registry);
            let code = Arc::clone(&code);
            let task = Arc::clone(&task);
            let barrier = Arc::clone(&barrier);
            s.spawn(move || {
                let base = (tid as u64) * 1_000_000 + 1;
                barrier.wait();
                let deadline = Instant::now() + Duration::from_secs(60);
                for i in 0..ops_per_thread {
                    let id = base + i;
                    let ticket = if sharded_timers {
                        registry
                            .register_timer(id, Arc::clone(&code), Arc::clone(&task), deadline, None)
                            .unwrap()
                    } else {
                        registry
                            .register(
                                WaitSource::Rpc(id as u128),
                                Arc::clone(&code),
                                Arc::clone(&task),
                                Some(deadline),
                            )
                            .unwrap()
                    };
                    let _ = registry.cancel(ticket).unwrap();
                    let _ = registry.take_ready(ticket);
                }
            });
        }
    });
    let elapsed_s = start.elapsed().as_secs_f64();
    let total_ops = (threads as u64) * ops_per_thread;
    let mops = (total_ops as f64) / (elapsed_s * 1e6);
    let ns_per_op = (elapsed_s * 1e9) / (total_ops as f64);
    let label = format!(
        "p1_wait_reg_{}t_{}",
        threads,
        if sharded_timers { "sharded_timer" } else { "rpc_shard" }
    );
    println!(
        "{label:<40} | {:>9.1} us | {ns_per_op:>8.2} ns/op | {mops:>7.2} Mops/s | {total_ops} ops",
        elapsed_s * 1e6
    );
    registry.close();
    scheduler.shutdown();
}

fn main() {
    println!("=== Cel Feature & Optimization Microbenchmark Suite (Release) ===");
    println!(
        "{:<40} | {:>12} | {:>14} | {:>14} | Notes",
        "Benchmark", "Median Time", "Latency", "Throughput"
    );
    println!("{}", "-".repeat(108));

    // 1. P0: MapString::Const vs dynamic string keys
    let map_const_ns = bench_compiled(
        "p0_map_const_key_lookup (100k)",
        r#"
fn main() -> i64 {
    m: Map<String, i64> = #{"alpha" => 1, "beta" => 2, "gamma" => 3, "delta" => 4};
    acc = 0;
    i = 0;
    while i < 100000 {
        acc = acc + case map_get(m, "gamma") of Some(v) -> v; None -> 0 end;
        i = i + 1;
    }
    return acc;
}
"#,
        100_000,
        300_000,
    );
    let map_dyn_ns = bench_compiled(
        "p0_map_dynamic_key_lookup (100k)",
        r#"
fn main() -> i64 {
    m: Map<String, i64> = #{"alpha" => 1, "beta" => 2, "gamma" => 3, "delta" => 4};
    p1 = "gam";
    p2 = "ma";
    acc = 0;
    i = 0;
    while i < 100000 {
        k = str_concat(p1, p2);
        acc = acc + case map_get(m, k) of Some(v) -> v; None -> 0 end;
        i = i + 1;
    }
    return acc;
}
"#,
        100_000,
        300_000,
    );
    println!(
        "  -> P0 MapString::Const speedup vs dynamic concat key: {:.2}x",
        map_dyn_ns / map_const_ns
    );

    // 2. P1.1: 16-shard WaitRegistry + ShardedTimerService scaling
    bench_wait_registry(1, 50_000, false);
    bench_wait_registry(4, 50_000, false);
    bench_wait_registry(8, 50_000, false);
    bench_wait_registry(1, 50_000, true);
    bench_wait_registry(4, 50_000, true);
    bench_wait_registry(8, 50_000, true);

    // 3. P1.2: Flat scalar Vec<f64> hot loop
    bench_compiled(
        "p1_vec_f64_push_sum (100k)",
        r#"
fn main() -> i64 {
    v: Vec<f64> = vec_new();
    i = 0;
    while i < 100000 {
        vec_push(v, 1.5);
        i = i + 1;
    }
    s = 0.0;
    j = 0;
    while j < 100000 {
        s = s + v[j];
        j = j + 1;
    }
    if s > 149999.0 andalso s < 150001.0 -> begin return 150000; end end;
    return 0;
}
"#,
        200_000,
        150_000,
    );

    // 4. P2.1: Auto read-only borrows (no clone) vs explicit clone
    let ro_no_clone = bench_compiled(
        "p2_readonly_auto_borrow_no_clone (100k)",
        r#"
fn inspect_len(s: String) -> u64 { return len(s); }
fn main() -> i64 {
    doc = "abcdefghijklmnopqrstuvwxyz0123456789abcdefghijklmnopqrstuvwxyz0123456789";
    acc: u64 = 0;
    i = 0;
    while i < 100000 {
        acc = acc + inspect_len(doc);
        i = i + 1;
    }
    if acc == 7200000 -> begin return 7200000; end end;
    return 0;
}
"#,
        100_000,
        7_200_000,
    );
    let ro_with_clone = bench_compiled(
        "p2_readonly_explicit_clone (100k)",
        r#"
fn inspect_len(s: String) -> u64 { return len(s); }
fn main() -> i64 {
    doc = "abcdefghijklmnopqrstuvwxyz0123456789abcdefghijklmnopqrstuvwxyz0123456789";
    acc: u64 = 0;
    i = 0;
    while i < 100000 {
        acc = acc + inspect_len(clone(doc));
        i = i + 1;
    }
    if acc == 7200000 -> begin return 7200000; end end;
    return 0;
}
"#,
        100_000,
        7_200_000,
    );
    println!(
        "  -> P2.1 Auto read-only borrow speedup vs clone(): {:.2}x",
        ro_with_clone / ro_no_clone
    );

    // 4b. P2.1: Auto read-only borrows on Vec<i64> (1000 elems) vs explicit clone(v)
    let vec_ro_no_clone = bench_compiled(
        "p2_vec_readonly_no_clone (10k x 1k)",
        r#"
fn inspect_vec(v: Vec<i64>) -> u64 { return len(v); }
fn main() -> i64 {
    v: Vec<i64> = vec_new();
    k = 0;
    while k < 1000 { vec_push(v, k); k = k + 1; }
    acc: u64 = 0;
    i = 0;
    while i < 10000 {
        acc = acc + inspect_vec(v);
        i = i + 1;
    }
    if acc == 10000000 -> begin return 10000000; end end;
    return 0;
}
"#,
        10_000,
        10_000_000,
    );
    let vec_ro_with_clone = bench_compiled(
        "p2_vec_readonly_explicit_clone (10k x 1k)",
        r#"
fn inspect_vec(v: Vec<i64>) -> u64 { return len(v); }
fn main() -> i64 {
    v: Vec<i64> = vec_new();
    k = 0;
    while k < 1000 { vec_push(v, k); k = k + 1; }
    acc: u64 = 0;
    i = 0;
    while i < 10000 {
        acc = acc + inspect_vec(clone(v));
        i = i + 1;
    }
    if acc == 10000000 -> begin return 10000000; end end;
    return 0;
}
"#,
        10_000,
        10_000_000,
    );
    println!(
        "  -> P2.1 Vec<i64>(1k) Auto read-only borrow speedup vs clone(): {:.2}x",
        vec_ro_with_clone / vec_ro_no_clone
    );

    // 5. Phase 4: Disjoint struct field partial move (no clone) vs clone
    let field_no_clone = bench_compiled(
        "p4_disjoint_field_move_no_clone (50k)",
        r#"
struct Pair { left: String, right: String }
fn take_len(s: String) -> u64 { return len(s); }
fn main() -> i64 {
    acc: u64 = 0;
    i = 0;
    while i < 50000 {
        p = Pair { left: "hello_world_payload_left", right: "hello_world_payload_right" };
        acc = acc + take_len(p.left) + take_len(p.right);
        i = i + 1;
    }
    if acc == 2450000 -> begin return 2450000; end end;
    return 0;
}
"#,
        50_000,
        2_450_000,
    );
    let field_with_clone = bench_compiled(
        "p4_disjoint_field_move_with_clone (50k)",
        r#"
struct Pair { left: String, right: String }
fn take_len(s: String) -> u64 { return len(s); }
fn main() -> i64 {
    acc: u64 = 0;
    i = 0;
    while i < 50000 {
        p = Pair { left: "hello_world_payload_left", right: "hello_world_payload_right" };
        acc = acc + take_len(clone(p.left)) + take_len(clone(p.right));
        i = i + 1;
    }
    if acc == 2450000 -> begin return 2450000; end end;
    return 0;
}
"#,
        50_000,
        2_450_000,
    );
    println!(
        "  -> Phase 4 Field-level partial move speedup vs clone(): {:.2}x",
        field_with_clone / field_no_clone
    );

    // 6. P2.4 + Phase 2: Auto-captured Fn vs Explicit-captured Fn in Vec dispatch
    let fn_auto_ns = bench_compiled(
        "p2_fn_auto_capture_vec_dispatch (200k)",
        r#"
fn main() -> i64 {
    offset = 7;
    factor = 2;
    f0 = fn (x: i64) -> i64 { return x + offset; };
    f1 = fn (x: i64) -> i64 { return x * factor; };
    table: Vec<Fn<i64, i64>> = vec_from([f0, f1]);
    acc = 0;
    i = 0;
    while i < 100000 {
        g0 = table[0];
        g1 = table[1];
        acc = acc + g0(1) + g1(2);
        i = i + 1;
    }
    return acc;
}
"#,
        200_000,
        1_200_000,
    );
    let fn_explicit_ns = bench_compiled(
        "p2_fn_explicit_capture_vec_disp (200k)",
        r#"
fn main() -> i64 {
    offset = 7;
    factor = 2;
    f0 = fn [offset: i64](x: i64) -> i64 { return x + offset; };
    f1 = fn [factor: i64](x: i64) -> i64 { return x * factor; };
    table: Vec<Fn<i64, i64>> = vec_from([f0, f1]);
    acc = 0;
    i = 0;
    while i < 100000 {
        g0 = table[0];
        g1 = table[1];
        acc = acc + g0(1) + g1(2);
        i = i + 1;
    }
    return acc;
}
"#,
        200_000,
        1_200_000,
    );
    println!(
        "  -> Phase 2 Auto-capture vs Explicit-capture ratio: {:.2}x (1.00x = zero overhead)",
        fn_auto_ns / fn_explicit_ns
    );

    // 7. Phase 3: Turbofish generic call & fn_ref(id::<i64>) vs direct concrete fn
    let turbo_ns = bench_compiled(
        "p3_turbofish_call_and_fn_ref (200k)",
        r#"
fn id<T>(x: T) -> T { return x; }
fn main() -> i64 {
    f = fn_ref(id::<i64>);
    acc = 0;
    i = 0;
    while i < 100000 {
        acc = acc + id::<i64>(1) + f(2);
        i = i + 1;
    }
    return acc;
}
"#,
        200_000,
        300_000,
    );
    let direct_ns = bench_compiled(
        "p3_nongeneric_direct_and_fn_ref (200k)",
        r#"
fn id_i64(x: i64) -> i64 { return x; }
fn main() -> i64 {
    f = fn_ref(id_i64);
    acc = 0;
    i = 0;
    while i < 100000 {
        acc = acc + id_i64(1) + f(2);
        i = i + 1;
    }
    return acc;
}
"#,
        200_000,
        300_000,
    );
    println!(
        "  -> Phase 3 Turbofish vs Non-generic ratio: {:.2}x (1.00x = zero overhead)",
        turbo_ns / direct_ns
    );

    // 8. Phase 1: const Range pattern vs literal Range pattern
    let const_range_ns = bench_compiled(
        "p1_const_range_pattern (200k)",
        r#"
const LOW = 10;
const HIGH = 20;
const SPECIAL = 42;
fn main() -> i64 {
    acc = 0;
    i = 0;
    while i < 200000 {
        n = i % 50;
        acc = acc + case n of
            SPECIAL -> 3;
            LOW..=HIGH -> 2;
            0..LOW -> 1;
            _ -> 0
        end;
        i = i + 1;
    }
    return acc;
}
"#,
        200_000,
        140_000,
    );
    let lit_range_ns = bench_compiled(
        "p1_literal_range_pattern (200k)",
        r#"
fn main() -> i64 {
    acc = 0;
    i = 0;
    while i < 200000 {
        n = i % 50;
        acc = acc + case n of
            42 -> 3;
            10..=20 -> 2;
            0..10 -> 1;
            _ -> 0
        end;
        i = i + 1;
    }
    return acc;
}
"#,
        200_000,
        140_000,
    );
    println!(
        "  -> Phase 1 const Range vs literal Range ratio: {:.2}x (1.00x = zero overhead)",
        const_range_ns / lit_range_ns
    );

    // 9. P2 + Phase 3: Direct variable Map pattern #{k := v}, Zero-field struct, Trait generic method where
    bench_compiled(
        "p2_direct_var_map_pattern (100k)",
        r#"
fn main() -> i64 {
    k = "k2";
    acc = 0;
    i = 0;
    while i < 100000 {
        m: Map<String, i64> = #{"k1" => 10, "k2" => 20};
        acc = acc + case m of #{k := v} -> v; _ -> 0 end;
        i = i + 1;
    }
    return acc;
}
"#,
        100_000,
        2_000_000,
    );

    bench_compiled(
        "p3_zero_struct_and_trait_where (200k)",
        r#"
struct Marker {}
trait Score { fn score(self: Self) -> i64; }
impl Score for i64 { fn score(self: Self) -> i64 { return self; } }
trait Combine { fn combine<U>(self: Self, item: U) -> i64 where U: Score; }
impl Combine for Marker {
    fn combine<U>(self: Self, item: U) -> i64 where U: Score {
        return Score::score(item);
    }
}
fn main() -> i64 {
    m = Marker {};
    acc = 0;
    i = 0;
    while i < 200000 {
        acc = acc + Combine::combine(m, 2);
        i = i + 1;
    }
    return acc;
}
"#,
        200_000,
        400_000,
    );

    // 10. P2.2: Actor constructor spawn(Counter(a, b)) + 5k calls
    bench_eval(
        "p2_actor_ctor_spawn_and_5k_calls",
        r#"
actor Counter(base: i64, step: i64) {
    state { value: i64 = base, step: i64 = step }
    on Add(n: i64) -> i64 {
        state.value = state.value + n * state.step;
        return state.value;
    }
}
async fn main() -> i64 {
    c = spawn(Counter(10, 1));
    i = 0;
    last = 0;
    while i < 5000 {
        last = await call(c, Counter::Add(1));
        i = i + 1;
    }
    return last;
}
"#,
        5_000,
        5_010,
    );

    // 11. Phase 4: Large 70-slot (560-byte) Owned async frame across 1k awaits
    let mut lets = String::new();
    let mut adds = String::new();
    for i in 0..70 {
        lets.push_str(&format!("    v{i}: i64 = 1;\n"));
        adds.push_str(&format!("    sum = sum + v{i};\n"));
    }
    let large_async_src = format!(
        "async fn ping() -> i64 {{ return 1; }}\nasync fn main() -> i64 {{\n{lets}    total = 0;\n    k = 0;\n    while k < 1000 {{\n        total = total + await ping();\n        k = k + 1;\n    }}\n    sum = 0;\n{adds}    return total + sum;\n}}\n"
    );
    bench_eval("p4_large_async_frame_70_slots (1k await)", &large_async_src, 1_000, 1_070);
}
