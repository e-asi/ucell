//! Loopback open-loop server, built once for cel and once for Tokio.
use std::{
    collections::VecDeque,
    io::{BufRead, BufReader, Write},
    net::TcpListener,
    sync::{mpsc, Arc},
    thread,
    time::{Duration, Instant},
};
type Reply = (u64, Instant, Instant, Option<Instant>);
type Pending = Box<dyn FnOnce() -> Reply + Send>;
type SendCall = Arc<dyn Fn(u64, u64) -> Pending + Send + Sync>;
// Rust oracle and Tokio payload, identical integer recurrence to hosted/worker.cer.
fn chunk(n: u64, x: &mut u64, sum: &mut u64) {
    for _ in 0..n {
        *x = (*x * 48271 + 1) % 65521;
        *sum += match *x % 4 {
            0 => *x,
            1 => *x + 1,
            2 => *x / 3,
            _ => *x + 7,
        };
    }
}
fn value(n: u64, mut x: u64) -> u64 {
    let mut acc = 0;
    chunk(n, &mut x, &mut acc);
    acc
}
#[cfg(guest)]
fn guest(g: Arc<cel_nested_vm::scheduled_actor::ScheduledActor>) -> SendCall {
    Arc::new(move |n, s| {
        use celc_mir::sum_layout::Value;
        let call = g.try_call(1, vec![Value::U64(n), Value::U64(s)]).unwrap();
        Box::new(move || {
            let cel_schema::Value::U64(x) = call
                .receiver()
                .recv_timeout(Duration::from_secs(20))
                .unwrap()
                .unwrap()
            else {
                panic!()
            };
            let r = call.report();
            assert_eq!(
                (r.stats.backend, r.stats.jit_frames, r.stats.jit_unaccounted),
                ("cranelift-jit", "resumable", false)
            );
            let timing = r.timing.expect("reported Actor request timestamps");
            (
                x,
                timing.dequeued.unwrap(),
                timing.reply_ready.unwrap(),
                Some(timing.enqueued),
            )
        })
    })
}
#[cfg(not(guest))]
fn native(handle: &tokio::runtime::Handle, quantum: u64) -> SendCall {
    type Msg = (u64, u64, mpsc::Sender<Reply>);
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<Msg>();
    handle.spawn(async move {
        while let Some((mut n, mut s, out)) = rx.recv().await {
            let t = Instant::now();
            let mut v = 0;
            while n > 0 {
                let k = if quantum == 0 { n } else { quantum.min(n) };
                chunk(k, &mut s, &mut v);
                n -= k;
                if n > 0 {
                    tokio::task::yield_now().await;
                }
            }
            out.send((v, t, Instant::now(), None)).unwrap();
        }
    });
    Arc::new(move |n, s| {
        let (a, b) = mpsc::channel();
        tx.send((n, s, a)).unwrap();
        Box::new(move || b.recv().unwrap())
    })
}
#[cfg(guest)]
#[path = "layers.rs"]
mod layers;
fn main() {
    #[cfg(guest)]
    cel_nested_vm::perf::request::enable();
    #[cfg(guest)]
    if std::env::args().nth(1).as_deref() == Some("layer") {
        return layers::layer(&std::env::args().nth(2).unwrap());
    }
    let args: Vec<_> = std::env::args().collect();
    let w: usize = args[1].parse().unwrap();
    let q: usize = args[2].parse().unwrap();
    let bg: usize = args[3].parse().unwrap();
    #[cfg(guest)]
    let (_vm, _svc, new) = {
        use cel_nested_vm::{
            async_actor::Plan,
            scheduled_actor::{Config, Service},
        };
        let vm = cel_runtime::Vm::new(w, q).unwrap();
        let svc = Arc::new(Service::attach(&vm, Config::default()).unwrap());
        let src = std::fs::read_to_string("tests/performance/hosted/worker.cer").unwrap();
        let plan =
            Arc::new(Plan::compile(&celc_parser::parse(&src).unwrap(), "Worker", 1).unwrap());
        let factory = svc.clone();
        (vm, svc, move || {
            guest(
                factory
                    .spawn(
                        plan.clone(),
                        Arc::new(cel_code_lifetime::CodeImage::new(1, [0; 32], 1, ())),
                        4096,
                    )
                    .unwrap(),
            )
        })
    };
    #[cfg(not(guest))]
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(w)
        .build()
        .unwrap();
    #[cfg(not(guest))]
    let new = || native(rt.handle(), q as u64);
    let short = new();
    let actors: Vec<_> = (0..bg).map(|_| new()).collect();
    for a in actors.iter().chain(std::iter::once(&short)) {
        assert_eq!(a(8192, 37)().0, value(8192, 37));
    }
    let expected: Arc<Vec<_>> = Arc::new((37..60).map(|s| value(8192, s)).collect());
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    // Report the budget the runtime will actually execute. A clamped request
    // must fail the run instead of mislabelling the samples.
    #[cfg(guest)]
    println!("budget,{q},{}", cel_nested_vm::slice_budget(q));
    println!("{}", listener.local_addr().unwrap().port());
    std::io::stdout().flush().unwrap();
    let (mut stream, _) = listener.accept().unwrap();
    stream.set_nodelay(true).unwrap();
    let input = BufReader::new(stream.try_clone().unwrap());
    let mut lines = input.lines();
    assert_eq!(lines.next().unwrap().unwrap(), "GO");
    // Count completions in the 1.4 s window after the initial 300 ms.
    let start = Instant::now() + Duration::from_millis(300);
    let end = start + Duration::from_millis(1400);
    // Each background actor has four outstanding requests. The short actor is independent.
    let mut jobs = Vec::new();
    for a in actors {
        let exp = expected.clone();
        jobs.push(thread::spawn(move || {
            let mut idx = 0usize;
            let mut queue = VecDeque::new();
            let mut count = 0;
            loop {
                while queue.len() < 4 && Instant::now() < end {
                    let j = idx % 23;
                    idx += 1;
                    queue.push_back((j, a(8192, 37 + j as u64)));
                }
                let Some((j, reply)) = queue.pop_front() else {
                    break;
                };
                let (v, _, t, _) = reply();
                assert_eq!(v, exp[j]);
                if t >= start && t < end {
                    count += 1;
                }
            }
            count
        }));
    }
    writeln!(stream, "OK").unwrap();
    let mut out = stream.try_clone().unwrap();
    let (tx, rx) = mpsc::channel::<(usize, Instant, Pending)>();
    // The collector runs separately so the producer never waits for a short reply.
    let collector = thread::spawn(move || {
        for (i, sent, reply) in rx {
            let (v, start, end, enqueued) = reply();
            assert_eq!(v, value(8, 37 + (i % 23) as u64));
            writeln!(
                out,
                "R {i} {} {} {v} {}",
                (start - enqueued.unwrap_or(sent)).as_nanos(),
                (end - sent).as_nanos(),
                (start - sent).as_nanos()
            )
            .unwrap();
        }
    });
    for line in lines {
        let l = line.unwrap();
        if l == "END" {
            break;
        }
        let i: usize = l.parse().unwrap();
        let now = Instant::now();
        let call = short(8, 37 + (i % 23) as u64);
        tx.send((i, now, call)).unwrap();
    }
    drop(tx);
    collector.join().unwrap();
    for (i, t) in jobs.into_iter().enumerate() {
        writeln!(stream, "C {i} {}", t.join().unwrap()).unwrap();
    }
    writeln!(stream, "DONE").unwrap();
}
