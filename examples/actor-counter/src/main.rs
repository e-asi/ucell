use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc};
use std::thread;
use std::time::Duration;
use ucell_runtime::{ActorDecision, Runtime, SendError};

fn main() {
    let workers = thread::available_parallelism().map(|n| n.get()).unwrap_or(2);
    let runtime = Runtime::new(workers, 64).expect("runtime");
    let total = Arc::new(AtomicU64::new(0));
    let counter = Arc::clone(&total);
    let (done_tx, done_rx) = mpsc::sync_channel(1);
    let actor = runtime
        .spawn(256, move |value: u64, _ctx| {
            let sum = counter.fetch_add(value, Ordering::Relaxed) + value;
            if sum == 10_000 {
                done_tx.send(sum).expect("completion listener");
                ActorDecision::Stop
            } else {
                ActorDecision::Continue
            }
        })
        .expect("actor");

    for _ in 0..10_000 {
        let mut message = 1;
        loop {
            match actor.try_send(message) {
                Ok(()) => break,
                Err(SendError::Full(value)) => {
                    message = value;
                    thread::yield_now();
                }
                Err(_) => panic!("unexpected actor shutdown"),
            }
        }
    }

    let result = done_rx
        .recv_timeout(Duration::from_secs(10))
        .expect("counter completion");
    println!("actor {:?} total={result}, workers={workers}", actor.id());
    assert_eq!(result, 10_000);
}
