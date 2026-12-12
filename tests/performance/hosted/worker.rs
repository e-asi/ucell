//! One in-flight request through an actual VM scheduler and Actor mailbox.
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use ed25519_dalek::SigningKey;
use cel_cache::ImageCache;
use cel_code_lifetime::CodeImage;
use cel_nested_vm::actor::ActorPlan;
use cel_nested_vm::vm_actor_cooperative::CooperativeVmActor;
use cel_nested_vm::vm_actor_upgrade_batch::PausedCooperativeUpgradeBatch;
use cel_release::{prepare_signed_stackless, PreparedStacklessRelease};
use cel_runtime::Vm;
use cel_schema::Value as WireValue;
use celc_mir::sum_layout::Value;
mod common;
use common::{answers, measure, KEY, TARGET, TIMEOUT, WARMUP};

const STACKLESS_MODULE: &str = if cfg!(windows) { "native/actor-stackless.dll" } else { "native/actor-stackless.so" };

const SOURCE: &str = include_str!("worker.cer");
const QUANTUM: usize = 16_384;

fn request(actor: &CooperativeVmActor, n: u64, seed: u64) -> WireValue {
    actor
        .try_call(1, vec![Value::U64(n), Value::U64(seed)])
        .expect("admit request")
        .recv_timeout(TIMEOUT)
        .expect("request deadline")
        .expect("handler result")
}

fn completed(actor: &CooperativeVmActor, plan: &ActorPlan) -> Value {
    plan.contract().read_state_field(&actor.store().snapshot().1, 1).unwrap()
}

fn load(
    package: &Path,
    version: u32,
    plan: &ActorPlan,
    cache: &ImageCache,
) -> PreparedStacklessRelease {
    let trust = HashMap::from([(KEY.into(), SigningKey::from_bytes(&[83; 32]).verifying_key())]);
    let bytes = std::fs::read(package).expect("read locally built ARB");
    // Only the driver's local compiler output and disposable benchmark key
    // are loaded here. The signed metadata and layout are verified by the host.
    unsafe {
        prepare_signed_stackless(
            &bytes, &trust, version as u64, TARGET, STACKLESS_MODULE,
            version as u64, "Worker", plan, cache,
        )
    }
    .expect("load signed benchmark package")
}

// Each measured round admits two long native calls, then times a short mailbox
// message on the same worker from send to the first line of its handler.
fn mixed(vm: &Vm, actors: [&CooperativeVmActor; 2], n: u64, count: usize, answers: &[u64]) {
    let (tx, rx) = std::sync::mpsc::channel();
    let ping = vm.spawn(1, move |sent: Instant, _| {
        let queued = sent.elapsed();
        tx.send(queued).unwrap();
        cel_runtime::ActorDecision::Continue
    }).unwrap();
    let mut waits = Vec::with_capacity(count);
    let mut started = Instant::now();
    for i in 0..(WARMUP + count) {
        if i == WARMUP { started = Instant::now(); }
        let seed = i % answers.len();
        let before = actors[0].executed_slices();
        let replies = actors.map(|a| a.try_call(1, vec![Value::U64(n), Value::U64(37 + seed as u64)]).unwrap());
        let deadline = Instant::now() + TIMEOUT;
        while actors[0].executed_slices() == before {
            assert!(Instant::now() < deadline, "native work did not start");
            std::thread::yield_now();
        }
        ping.try_send(Instant::now()).unwrap();
        let wait = rx.recv_timeout(TIMEOUT).unwrap();
        for reply in replies {
            assert_eq!(reply.recv_timeout(TIMEOUT).unwrap().unwrap(), WireValue::U64(answers[seed]));
        }
        if i >= WARMUP { waits.push(wait.as_nanos()); }
    }
    let rate = 2.0 * count as f64 / started.elapsed().as_secs_f64();
    waits.sort_unstable();
    let us = |p: usize| waits[(p * count).div_ceil(100) - 1] as f64 / 1000.0;
    println!("items,short_calls,long_calls_per_second,short_queue_p50_us,short_queue_p95_us,short_queue_p99_us");
    println!("{n},{count},{rate:.3},{:.3},{:.3},{:.3}", us(50), us(95), us(99));
}

fn main() {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let [v1, v2, cache, n, count, budget, extra @ ..] = args.as_slice() else {
        panic!("expected V1.arb V2.arb CACHE N CALLS SCHEDULER_BUDGET [mixed|native STEPS]");
    };
    let n: u64 = n.to_str().unwrap().parse().unwrap();
    let count: usize = count.to_str().unwrap().parse().unwrap();
    let budget: usize = budget.to_str().unwrap().parse().unwrap();
    assert!(n > 0 && count > 0 && budget > 0);
    let plan = |version| Arc::new(
        ActorPlan::compile_source(SOURCE, "worker.cer", "Worker", version).unwrap()
    );
    let old = plan(1);
    let new = plan(2);
    let cache = ImageCache::open(&PathBuf::from(cache)).unwrap();
    let v1 = load(Path::new(v1), 1, &old, &cache);
    let v2 = load(Path::new(v2), 2, &new, &cache);
    let answers = answers(n);
    if let [mode, steps] = extra {
        let mode = mode.to_str().unwrap();
        assert!(matches!(mode, "mixed" | "native"));
        let steps = std::num::NonZeroUsize::new(steps.to_str().unwrap().parse().unwrap());
        let mut vm = Vm::new(if mode == "mixed" { 1 } else { 2 }, budget).unwrap();
        let spawn = || {
            let actor = unsafe { v1.spawn_actor_all(&vm, 8, Arc::clone(&old), old.contract().state_initial.clone(), QUANTUM) }.unwrap();
            actor.set_native_slice_budget(steps);
            actor
        };
        let first = spawn();
        if mode == "mixed" {
            let second = spawn();
            mixed(&vm, [&first, &second], n, count, &answers);
            assert_eq!(completed(&second, &old), Value::U64((count + WARMUP) as u64));
        } else {
            println!("backend,items,calls,requests_per_second,p50_us,p95_us,p99_us");
            measure("cel_actor_stackless_v1", n, count, &answers, |n, seed| request(&first, n, seed));
        }
        assert_eq!(completed(&first, &old), Value::U64((count + WARMUP) as u64));
        vm.shutdown();
        return;
    }
    assert!(extra.is_empty(), "expected mode and native step budget");
    let mut vm = Vm::new(2, budget).unwrap();
    let interpreted = CooperativeVmActor::spawn(
        &vm, 8, Arc::clone(&old), Arc::new(CodeImage::new(1, [1; 32], 1, ())),
        old.contract().state_initial.clone(), QUANTUM,
    ).unwrap();
    // The signed release descriptor binds the verified function entry points
    // to the same layout and CodeImage used by the Actor.
    let native = unsafe {
        v1.spawn_actor_all(&vm, 8, Arc::clone(&old), old.contract().state_initial.clone(), QUANTUM)
    }.unwrap();
    println!("backend,items,calls,requests_per_second,p50_us,p95_us,p99_us");
    measure("cel_actor_vm", n, count, &answers, |n, seed| request(&interpreted, n, seed));
    assert_eq!(completed(&interpreted, &old), Value::U64((count + WARMUP) as u64));
    measure("cel_actor_stackless_v1", n, count, &answers, |n, seed| request(&native, n, seed));
    assert_eq!(completed(&native, &old), Value::U64((count + WARMUP) as u64));
    let requests = (count + WARMUP) as f64;
    eprintln!("budget={budget} vm_slices_per_request={:.2} stackless_slices_per_request={:.2}",
        interpreted.executed_slices() as f64 / requests, native.executed_slices() as f64 / requests);

    let identity = native.actor().id();
    let reply = native.try_call(1, vec![Value::U64(n), Value::U64(37)]).unwrap();
    let upgrade_start = Instant::now();
    let mut paused = PausedCooperativeUpgradeBatch::acquire_preserving_mailboxes(&[&native]).unwrap();
    while !paused.all_quiescent() {
        assert!(upgrade_start.elapsed() < TIMEOUT, "upgrade safepoint deadline");
        std::thread::yield_now();
    }
    // The replacement has the same Handler ABI and an authenticated v2 image.
    assert_eq!(unsafe { v2.upgrade_paused_group_all(&mut paused, Arc::clone(&new)) }.unwrap().len(), 1);
    assert_eq!(paused.resume_all().map_err(|(error, _)| error).unwrap(), 1);
    let elapsed = upgrade_start.elapsed().as_micros();
    assert_eq!(native.actor().id(), identity);
    assert_eq!(native.current_code_image().version, 2);
    assert_eq!(reply.recv_timeout(TIMEOUT).unwrap().unwrap(), WireValue::U64(answers[0]));
    assert_eq!(completed(&native, &new), Value::U64((count + WARMUP + 1) as u64));
    measure("cel_actor_stackless_v2", n, count, &answers, |n, seed| request(&native, n, seed));
    assert_eq!(completed(&native, &new), Value::U64((2 * (count + WARMUP) + 1) as u64));
    eprintln!("hot_update_us={elapsed} actor_address_and_state_verified=true");
    vm.shutdown();
}
