//! Release-only, in-process authenticated loopback RPC echo benchmark.
//! Does not measure CER execution or NIC/cross-machine throughput.
mod support;
use std::{
    collections::BTreeSet,
    net::{TcpListener, TcpStream},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Barrier,
    },
    thread,
    time::{Duration, Instant},
};
use ucell_distributed::{
    cookie::Cookie,
    manager::PeerLease,
    node::{NodeIdentity, NodeName},
    rpc::{self, Answer, BatchConfig, Binding, CreditConfig, Endpoint, LivenessConfig, Pending},
    transport::{PeerConnection, PeerOptions, TransportPolicy},
    NodeId,
};
use ucell_mailbox::Reference;
const DEADLINE: Duration = Duration::from_secs(10);
fn identity(name: &str, id: u8) -> NodeIdentity {
    NodeIdentity::new(
        NodeName::parse(name).unwrap(),
        NodeId([id; 16]),
        u64::from(id),
    )
    .unwrap()
}
fn leases(a: &NodeIdentity, b: &NodeIdentity) -> (PeerLease, PeerLease) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let options = PeerOptions {
        policy: TransportPolicy::Cookie,
        cookie: Some(Cookie::new(b"benchmark-only-cookie").unwrap()),
        ..Default::default()
    };
    let (local, peer, accept) = (b.clone(), a.clone(), options.clone());
    let accepted = thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        PeerConnection::accept(stream, local, peer, accept).unwrap()
    });
    let connection = PeerConnection::connect(
        TcpStream::connect(address).unwrap(),
        a.clone(),
        b.clone(),
        options,
    )
    .unwrap();
    (
        PeerLease::from_connection(connection).unwrap(),
        PeerLease::from_connection(accepted.join().unwrap()).unwrap(),
    )
}
fn completion(pending: &mut Pending) -> Answer {
    loop {
        if let Some(done) = pending.poll().expect("RPC completion") {
            return done.into_result().expect("RPC answer");
        }
        thread::park_timeout(Duration::from_millis(1));
    }
}
struct Sample {
    count: u64,
    latency: Vec<u64>,
    full: u64,
}
fn phase(
    handle: &rpc::Handle,
    binding: &Binding,
    size: usize,
    window: usize,
    duration: Duration,
) -> Sample {
    let until = Instant::now() + duration;
    let mut pending = Vec::<(Instant, u64, Pending)>::new();
    let (mut count, mut full, mut latency) = (0, 0, Vec::new());
    let mut serial = 0u64;
    loop {
        let mut progress = false;
        while pending.len() < window && Instant::now() < until {
            let reference = Reference::fresh().unwrap();
            serial += 1;
            let mut payload = vec![0x5a; size];
            payload[..8].copy_from_slice(&serial.to_le_bytes());
            let began = Instant::now();
            match handle.request(binding, reference, 1, payload, DEADLINE) {
                Ok(request) => {
                    pending.push((began, serial, request));
                    progress = true;
                }
                Err(rpc::Error::Full) => {
                    full += 1;
                    break;
                }
                Err(error) => panic!("RPC admission: {error}"),
            }
        }
        let mut index = 0;
        while index < pending.len() {
            match pending[index].2.poll().expect("RPC polling") {
                Some(done) => {
                    match done.into_result().expect("RPC result") {
                        Answer::Reply(bytes) => assert!(
                            bytes.len() == size
                                && bytes[..8] == pending[index].1.to_le_bytes()
                                && bytes[8..].iter().all(|b| *b == 0x5a),
                            "payload changed"
                        ),
                        other => panic!("unexpected echo result: {other:?}"),
                    }
                    let (start, _, _) = pending.swap_remove(index);
                    if latency.len() < 1_000_000 {
                        latency.push(start.elapsed().as_nanos().min(u64::MAX as u128) as u64);
                    }
                    count += 1;
                    progress = true;
                }
                None => index += 1,
            }
        }
        if Instant::now() >= until && pending.is_empty() {
            break;
        }
        if !progress {
            thread::park_timeout(Duration::from_millis(1));
        }
    }
    Sample {
        count,
        latency,
        full,
    }
}
#[derive(Clone, Copy)]
struct Case {
    label: &'static str,
    size: usize,
    window: usize,
    batch: usize,
    peers: usize,
}
fn run(case: Case, trial: u64, duration: Duration, warmup: Duration) {
    let b = identity("server@localhost", 250);
    let mut clients = vec![];
    let mut accepted = vec![];
    let config = BatchConfig {
        messages: case.batch,
        ..Default::default()
    };
    for index in 0..case.peers {
        let a = identity(&format!("client{index}@localhost"), (index + 1) as u8);
        let (la, lb) = leases(&a, &b);
        accepted.push(lb);
        clients.push(
            Endpoint::start_flow(
                a,
                vec![la],
                vec![],
                LivenessConfig::default(),
                CreditConfig::default(),
                config.clone(),
            )
            .unwrap(),
        );
    }
    let server = Endpoint::start_flow(
        b.clone(),
        accepted,
        vec![rpc::ExportSpec {
            name: "echo".into(),
            actor_type: 42,
            version: 1,
            directory: [7; 32],
            handlers: BTreeSet::from([1]),
        }],
        LivenessConfig::default(),
        CreditConfig::default(),
        config,
    )
    .unwrap();
    let server_handle = server.handle();
    let done = Arc::new(AtomicBool::new(false));
    let stop = Arc::clone(&done);
    let server_thread = thread::spawn(move || {
        while !stop.load(Ordering::Acquire) {
            let Some(mut incoming) = server.receive_timeout(Duration::from_millis(10)).unwrap()
            else {
                continue;
            };
            let mut payload = std::mem::take(&mut incoming.payload);
            loop {
                match incoming.reply(payload) {
                    Ok(receipt) => {
                        drop(receipt);
                        break;
                    }
                    Err((rpc::Error::Full, retained, bytes)) => {
                        incoming = retained;
                        payload = bytes;
                        thread::yield_now();
                    }
                    Err((error, _, _)) => panic!("echo reply: {error}"),
                }
            }
        }
        server
    });
    let barrier = Arc::new(Barrier::new(case.peers + 1));
    let finish = Arc::new(Barrier::new(case.peers + 1));
    let workers = clients
        .into_iter()
        .map(|endpoint| {
            let ready = Arc::clone(&barrier);
            let finished = Arc::clone(&finish);
            let peer = b.name.clone();
            thread::spawn(move || {
                let here = thread::current();
                let handle = endpoint
                    .handle()
                    .with_completion_waker(Arc::new(move || here.unpark()));
                let mut lookup = handle
                    .lookup(&peer, "echo", 42, 1, [7; 32], DEADLINE)
                    .unwrap();
                let binding = match completion(&mut lookup) {
                    Answer::Found(binding) => binding,
                    other => panic!("lookup: {other:?}"),
                };
                phase(&handle, &binding, case.size, case.window, warmup);
                ready.wait();
                let before = handle.reactor_stats();
                let measured = phase(&handle, &binding, case.size, case.window, duration);
                let after = handle.reactor_stats();
                finished.wait();
                (
                    endpoint,
                    measured,
                    after.write_calls - before.write_calls,
                    after.read_calls - before.read_calls,
                )
            })
        })
        .collect::<Vec<_>>();
    barrier.wait();
    let start = server_handle.reactor_stats();
    let metrics = support::Metrics::start();
    finish.wait();
    let (wall, cpu, rss, cycles) = metrics.finish();
    let end = server_handle.reactor_stats();
    let (mut count, mut full, mut latency, mut writes, mut reads) = (
        0,
        0,
        Vec::new(),
        end.write_calls - start.write_calls,
        end.read_calls - start.read_calls,
    );
    for worker in workers {
        let (_endpoint, sample, write, read) = worker.join().unwrap();
        count += sample.count;
        full += sample.full;
        latency.extend(sample.latency);
        writes += write;
        reads += read;
    }
    done.store(true, Ordering::Release);
    drop(server_thread.join().unwrap());
    latency.sort_unstable();
    let rate = count as f64 / wall.as_secs_f64();
    let mib = rate * case.size as f64 * 2.0 / (1024.0 * 1024.0);
    println!("{{\"kind\":\"rpc_echo\",\"case\":\"{}\",\"trial\":{},\"auth\":\"cookie-handshake-only\",\"payload_bytes\":{},\"window_per_peer\":{},\"batch\":{},\"peers\":{},\"server_reactors\":{},\"incoming_slots\":{},\"completed\":{},\"wall_seconds\":{:.6},\"rpc_per_second\":{:.3},\"payload_mib_per_second\":{:.3},\"p50_us\":{:.3},\"p95_us\":{:.3},\"p99_us\":{:.3},\"latency_samples\":{},\"admission_full\":{},\"write_calls_per_rpc\":{:.6},\"read_calls_per_rpc\":{:.6},\"cpu_seconds\":{},\"cpu_cores\":{},\"cpu_cycles_per_rpc\":{},\"rss_bytes\":{}}}",
  case.label,trial,case.size,case.window,case.batch,case.peers,server_handle.reactor_count(),server_handle.incoming_slots(),count,wall.as_secs_f64(),rate,mib,
  support::percentile(&latency,50),support::percentile(&latency,95),support::percentile(&latency,99),latency.len(),full,writes as f64/count as f64,reads as f64/count as f64,
  support::number(cpu),support::number(cpu.map(|cpu|cpu/wall.as_secs_f64())),support::number(cycles.map(|v|v as f64/count as f64)),support::memory(rss));
}
fn main() {
    support::fail_fast();
    if cfg!(debug_assertions) { panic!("benchmark requires --release"); }
    let duration = Duration::from_millis(support::option("--duration-ms", 2000));
    let warmup = Duration::from_millis(support::option("--warmup-ms", 300));
    let trials = support::option("--trials", 3);
    let cases = [
        Case {
            label: "64b-serial",
            size: 64,
            window: 1,
            batch: 8,
            peers: 1,
        },
        Case {
            label: "64b-pipeline-b1",
            size: 64,
            window: 16,
            batch: 1,
            peers: 1,
        },
        Case {
            label: "64b-pipeline-b8",
            size: 64,
            window: 16,
            batch: 8,
            peers: 1,
        },
        Case {
            label: "1k-pipeline-b8",
            size: 1024,
            window: 16,
            batch: 8,
            peers: 1,
        },
        Case {
            label: "64k-serial",
            size: 65536,
            window: 1,
            batch: 8,
            peers: 1,
        },
        Case {
            label: "64k-pipeline-b1",
            size: 65536,
            window: 8,
            batch: 1,
            peers: 1,
        },
        Case {
            label: "64k-pipeline-b8",
            size: 65536,
            window: 8,
            batch: 8,
            peers: 1,
        },
        Case {
            label: "256k-pipeline-b8",
            size: 262144,
            window: 8,
            batch: 8,
            peers: 1,
        },
        Case {
            label: "1k-4peers",
            size: 1024,
            window: 8,
            batch: 8,
            peers: 4,
        },
        Case {
            label: "1k-16peers",
            size: 1024,
            window: 8,
            batch: 8,
            peers: 16,
        },
    ];
    // Optional diagnostics preserve the original ten-case matrix by default.
    // --case is one-based; --window overrides only that selected workload.
    let selected = support::option("--case", 0) as usize;
    let window = support::option("--window", 0) as usize;
    if selected > 0 {
        assert!(selected <= cases.len(), "case must be 1..=10");
        let mut case = cases[selected - 1];
        if window > 0 {
            case.window = window;
        }
        for trial in 0..trials {
            run(case, trial + 1, duration, warmup);
        }
        return;
    }
    assert_eq!(window, 0, "--window requires --case");
    // Rotate the order each trial instead of always favoring the same case.
    for trial in 0..trials {
        for index in 0..cases.len() {
            run(
                cases[(index + trial as usize) % cases.len()],
                trial + 1,
                duration,
                warmup,
            );
        }
    }
}
