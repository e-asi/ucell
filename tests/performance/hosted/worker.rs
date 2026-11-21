//! One in-flight request through an actual VM scheduler and Actor mailbox.
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use ed25519_dalek::SigningKey;
use ucell_cache::ImageCache;
use ucell_code_lifetime::CodeImage;
use ucell_nested_vm::actor::ActorPlan;
use ucell_nested_vm::vm_actor_cooperative::CooperativeVmActor;
use ucell_nested_vm::vm_actor_upgrade_batch::PausedCooperativeUpgradeBatch;
use ucell_release::{prepare_signed_stackless, PreparedStacklessRelease};
use ucell_runtime::Vm;
use ucell_schema::Value as WireValue;
use ucellc_mir::sum_layout::Value;
mod common;
use common::{answers, measure, KEY, TARGET, TIMEOUT, WARMUP};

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
            &bytes, &trust, version as u64, TARGET, "native/actor-stackless.dll",
            version as u64, "Worker", plan, cache,
        )
    }
    .expect("load signed benchmark package")
}

fn main() {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let [v1, v2, cache, n, count, budget] = args.as_slice() else {
        panic!("expected V1.arb V2.arb CACHE N CALLS SCHEDULER_BUDGET");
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
    measure("ucell_actor_vm", n, count, &answers, |n, seed| request(&interpreted, n, seed));
    assert_eq!(completed(&interpreted, &old), Value::U64((count + WARMUP) as u64));
    measure("ucell_actor_stackless_v1", n, count, &answers, |n, seed| request(&native, n, seed));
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
    measure("ucell_actor_stackless_v2", n, count, &answers, |n, seed| request(&native, n, seed));
    assert_eq!(completed(&native, &new), Value::U64((2 * (count + WARMUP) + 1) as u64));
    eprintln!("hot_update_us={elapsed} actor_address_and_state_verified=true");
    vm.shutdown();
}
