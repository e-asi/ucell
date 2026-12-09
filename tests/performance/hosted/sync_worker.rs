//! Compare a whole synchronous Handler with the stackless native profile.
use std::collections::HashMap;
use std::path::Path;
use std::time::Instant;

use ed25519_dalek::SigningKey;
use sha2::{Digest, Sha256};
use cel_app::VersionedActorRef;
use cel_release::{ReleaseManager, RoutedActorMessage};
use cel_runtime::Runtime;
use cel_schema::{Field, Kind, Schema, Value, decode};

mod common;
use common::{answers, measure, KEY, TARGET, TIMEOUT, WARMUP};

const SYNC_MODULE: &str = if cfg!(windows) { "native/actor.dll" } else { "native/actor.so" };

fn schema(version: u32) -> Schema {
    let digest = Sha256::digest(b"cel.Actor.type_id.v1\0\0Worker");
    Schema {
        type_id: u128::from_le_bytes(digest[..16].try_into().unwrap()),
        version,
        fields: vec![Field { id: 1, name: "completed".into(), kind: Kind::U64, default: Some(Value::U64(0)) }],
    }
}

fn request(n: u64, seed: u64) -> Value {
    Value::Record([(0, Value::U64(1)), (1, Value::U64(n)), (2, Value::U64(seed))].into())
}

fn completed(actor: &VersionedActorRef) -> Value {
    let Value::Record(mut state) = decode(&actor.snapshot().unwrap()).unwrap() else {
        panic!("expected state record");
    };
    state.remove(&1).unwrap()
}

fn main() {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let [v1, v2, cache, n, count] = args.as_slice() else {
        panic!("expected V1.arb V2.arb CACHE N CALLS");
    };
    let n: u64 = n.to_str().unwrap().parse().unwrap();
    let count: usize = count.to_str().unwrap().parse().unwrap();
    let trust = HashMap::from([(KEY.into(), SigningKey::from_bytes(&[83; 32]).verifying_key())]);
    let releases = ReleaseManager::open(Path::new(cache), trust, TARGET.into(), 1, 4).unwrap();
    let prepare = |path, version| {
        let bytes = std::fs::read(path).unwrap();
        releases.prepare(&bytes, SYNC_MODULE, u64::from(version), schema(version)).unwrap()
    };
    let previous = prepare(v1, 1);
    let next = prepare(v2, 2);
    let program = releases.activate(previous).unwrap();
    let mut runtime = Runtime::new(2, 16).unwrap();
    let actor = cel_app::spawn(&runtime, 8, program, Value::Record([(1, Value::U64(0))].into())).unwrap();
    let bound = releases.bind_actor(&actor);
    let submit = |n, seed| {
        let RoutedActorMessage::Synchronous(receipt) = bound.send(request(n, seed)).unwrap() else {
            panic!("expected synchronous Handler");
        };
        receipt
    };
    let call = |n, seed| submit(n, seed).wait(TIMEOUT).unwrap();
    let answers = answers(n);
    measure("cel_actor_sync_v1", n, count, &answers, call);
    assert_eq!(completed(&actor), Value::U64((count + WARMUP) as u64));
    let identity = actor.id();
    let pending = submit(n, 37);
    releases.activate(next).unwrap();
    let upgrade_start = Instant::now();
    releases.migrate_actor_group(&[&actor], next, TIMEOUT).unwrap();
    let elapsed = upgrade_start.elapsed().as_micros();
    assert_eq!(actor.id(), identity);
    assert_eq!(actor.version(), 2);
    assert_eq!(pending.wait(TIMEOUT).unwrap(), Value::U64(answers[0]));
    assert_eq!(completed(&actor), Value::U64((count + WARMUP + 1) as u64));
    measure("cel_actor_sync_v2", n, count, &answers, call);
    assert_eq!(completed(&actor), Value::U64((2 * (count + WARMUP) + 1) as u64));
    eprintln!("sync_hot_update_us={elapsed} actor_address_and_state_verified=true");
    runtime.shutdown();
}
