use std::sync::Arc;
use std::time::{Duration, Instant};
use ucell_nested_vm::scheduled_actor::ScheduledActor;
use ucell_schema::Value as Reply;
use ucellc_mir::sum_layout::Value;

fn call(actor: &ScheduledActor, handler: u32, args: Vec<Value>) -> u64 {
    let ticket = actor.try_call(handler, args).unwrap();
    match ticket
        .receiver()
        .recv_timeout(Duration::from_secs(60))
        .unwrap()
        .unwrap()
    {
        Reply::U64(n) => n,
        other => panic!("unexpected reply {other:?}"),
    }
}

#[derive(Copy, Clone, PartialEq, Eq)]
enum Phase {
    Fill,
    Ping,
    Codec,
    PreparedGet,
    Get,
    Update,
    Verify,
}

impl Phase {
    fn handler(self) -> &'static str {
        match self {
            Self::Fill => "Fill",
            Self::Ping => "Ping",
            Self::Codec => "Codec",
            Self::PreparedGet => "PreparedGet",
            Self::Get | Self::Verify => "Get",
            Self::Update => "Update",
        }
    }
}

fn run(
    actors: &[Arc<ScheduledActor>],
    id: u32,
    table: u64,
    rows: usize,
    phase: Phase,
    batch: usize,
) {
    let lanes: Vec<_> = (0..actors.len())
        .map(|lane| {
            let range = rows * lane / actors.len()..rows * (lane + 1) / actors.len();
            let mut keys = Vec::new();
            if phase == Phase::PreparedGet {
                for first in range.clone().step_by(batch) {
                    let end = range.end.min(first + batch);
                    let elements = (first..end)
                        .map(|i| Value::bytes((i as u64).to_be_bytes().to_vec()))
                        .collect();
                    keys.push(Value::Vector {
                        capacity: end - first,
                        elements,
                    });
                }
            }
            (range, keys)
        })
        .collect();
    let start = Instant::now();
    let mut latency = std::thread::scope(|scope| {
        let mut tasks = Vec::new();
        for (actor, (lane, keys)) in actors.iter().zip(lanes) {
            tasks.push(scope.spawn(move || {
                let mut keys = keys.into_iter();
                let mut latency = if phase == Phase::Ping {
                    Vec::with_capacity(lane.len())
                } else {
                    Vec::new()
                };
                let end = lane.end;
                for first in lane.step_by(batch) {
                    let last = end.min(first + batch);
                    let (a, b, t) = (
                        Value::U64(first as u64),
                        Value::U64(last as u64),
                        Value::U64(table),
                    );
                    let args = match phase {
                        Phase::Ping => Vec::new(),
                        Phase::Codec => vec![a, b],
                        Phase::PreparedGet => vec![t, keys.next().unwrap()],
                        Phase::Get | Phase::Verify => vec![
                            t,
                            a,
                            b,
                            Value::U64(if phase == Phase::Verify { 16777217 } else { 0 }),
                        ],
                        Phase::Fill | Phase::Update => vec![t, a, b],
                    };
                    let sent = (phase == Phase::Ping).then(Instant::now);
                    let n = call(actor, id, args);
                    if let Some(sent) = sent {
                        latency.push(sent.elapsed().as_nanos() as u64);
                    }
                    assert_eq!(n, (last - first) as u64);
                }
                assert!(keys.next().is_none());
                latency
            }));
        }
        tasks
            .into_iter()
            .flat_map(|task| task.join().unwrap())
            .collect::<Vec<_>>()
    });
    let seconds = start.elapsed().as_secs_f64();
    if matches!(phase, Phase::Fill | Phase::Verify) {
        return;
    }
    let mut percentiles = String::new();
    if !latency.is_empty() {
        assert_eq!(latency.len(), rows);
        latency.sort_unstable();
        let rank = |percent: usize| latency[(rows * percent).div_ceil(100) - 1] as f64 / 1000.0;
        percentiles = format!(
            ",\"p50_us\":{:.3},\"p99_us\":{:.3}",
            rank(50usize),
            rank(99usize)
        );
    }
    println!("{{\"phase\":\"{}\",\"actors\":{},\"rows\":{rows},\"batch\":{batch},\"mops\":{:.6}{percentiles}}}",phase.handler(),actors.len(),rows as f64/seconds/1e6);
}

pub(super) fn measure(actors: &[Arc<ScheduledActor>], handler: impl Fn(&str) -> u32, count: usize) {
    let table = call(&actors[0], handler("Open"), vec![]);
    assert_ne!(table, 0);
    let execute =
        |phase: Phase, batch| run(actors, handler(phase.handler()), table, count, phase, batch);
    execute(Phase::Fill, 64);
    let size = || call(&actors[0], handler("Size"), vec![Value::U64(table)]);
    assert_eq!(size(), count as u64);
    let confirm = std::env::args().any(|arg| arg == "--confirm");
    if !confirm {
        execute(Phase::Ping, 1);
        execute(Phase::Codec, 64);
        execute(Phase::PreparedGet, 64);
        execute(Phase::Get, 1);
        execute(Phase::Get, 8);
    }
    execute(Phase::Get, 64);
    execute(Phase::Update, 64);
    execute(Phase::Verify, 64);
    assert_eq!(size(), count as u64);
}
