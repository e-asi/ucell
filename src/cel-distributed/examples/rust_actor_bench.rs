//! Native Rust std-thread/channel counter, same serial business operation.
mod support;
use hmac::{Hmac, Mac};
use sha2::Sha256;
use std::{
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};
use subtle::ConstantTimeEq;
fn tag(bytes: &[u8]) -> [u8; 32] {
    let mut h = Hmac::<Sha256>::new_from_slice(&[81; 32]).unwrap();
    h.update(bytes);
    h.finalize().into_bytes().into()
}
fn report(case: &str, trial: u64, count: u64, mut samples: Vec<u64>, seconds: f64) {
    samples.sort_unstable();
    println!("{{\"kind\":\"actor\",\"language\":\"rust\",\"case\":\"{case}\",\"trial\":{trial},\"window\":1,\"completed\":{count},\"wall_seconds\":{seconds:.6},\"rpc_per_second\":{:.3},\"p50_us\":{:.3},\"p95_us\":{:.3},\"p99_us\":{:.3}}}",
  count as f64/seconds,support::percentile(&samples,50),support::percentile(&samples,95),support::percentile(&samples,99));
}
fn tcp(trial: u64, duration: Duration, warmup: Duration, mac: bool) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let worker = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream.set_nodelay(true).unwrap();
        let mut total = 0u64;
        loop {
            let mut request = [0; 16];
            match stream.read_exact(&mut request) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
                Err(e) => panic!("{e}"),
            };
            if mac {
                let mut received = [0; 32];
                stream.read_exact(&mut received).unwrap();
                assert!(bool::from(tag(&request).ct_eq(&received)));
            }
            total += u64::from_le_bytes(request[8..].try_into().unwrap());
            let mut response = Vec::from(&request[..8]);
            response.extend_from_slice(&total.to_le_bytes());
            if mac {
                let digest = tag(&response);
                response.extend_from_slice(&digest);
            }
            stream.write_all(&response).unwrap();
        }
    });
    let mut stream = TcpStream::connect(address).unwrap();
    stream.set_nodelay(true).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let mut expected = 0u64;
    let mut phase = |duration: Duration| {
        let until = Instant::now() + duration;
        let (mut count, mut samples) = (0, vec![]);
        while Instant::now() < until {
            expected += 1;
            let start = Instant::now();
            let mut request = Vec::from(expected.to_le_bytes());
            request.extend_from_slice(&1u64.to_le_bytes());
            if mac {
                let digest = tag(&request);
                request.extend_from_slice(&digest);
            }
            stream.write_all(&request).unwrap();
            let mut response = [0; 16];
            stream.read_exact(&mut response).unwrap();
            if mac {
                let mut digest = [0; 32];
                stream.read_exact(&mut digest).unwrap();
                assert!(bool::from(tag(&response).ct_eq(&digest)));
            }
            assert_eq!(
                u64::from_le_bytes(response[..8].try_into().unwrap()),
                expected
            );
            assert_eq!(
                u64::from_le_bytes(response[8..].try_into().unwrap()),
                expected
            );
            samples.push(start.elapsed().as_nanos() as u64);
            count += 1;
        }
        (count, samples)
    };
    phase(warmup);
    let start = Instant::now();
    let (count, samples) = phase(duration);
    report(
        if mac {
            "remote-std-tcp-hmac"
        } else {
            "remote-std-tcp"
        },
        trial,
        count,
        samples,
        start.elapsed().as_secs_f64(),
    );
    drop(stream);
    worker.join().unwrap();
}
fn main() {
    support::fail_fast();
    if cfg!(debug_assertions) { panic!("benchmark requires --release"); }
    let duration = Duration::from_millis(support::option("--duration-ms", 2000));
    let warmup = Duration::from_millis(support::option("--warmup-ms", 300));
    for trial in 1..=support::option("--trials", 3) {
        let (tx, rx) = mpsc::sync_channel::<(u64, u64)>(64);
        let (reply, received) = mpsc::sync_channel(64);
        let worker = thread::spawn(move || {
            let mut total = 0u64;
            while let Ok((reference, value)) = rx.recv() {
                total += value;
                reply.send((reference, total)).unwrap();
            }
        });
        let mut expected = 0u64;
        let mut phase = |duration: Duration| {
            let until = Instant::now() + duration;
            let mut samples = vec![];
            let mut count = 0u64;
            while Instant::now() < until {
                expected += 1;
                let began = Instant::now();
                tx.send((expected, 1)).unwrap();
                assert_eq!(
                    received.recv_timeout(Duration::from_secs(10)).unwrap(),
                    (expected, expected)
                );
                samples.push(began.elapsed().as_nanos() as u64);
                count += 1;
            }
            (count, samples)
        };
        phase(warmup);
        let began = Instant::now();
        let (count, samples) = phase(duration);
        report(
            "local-std-channel",
            trial,
            count,
            samples,
            began.elapsed().as_secs_f64(),
        );
        drop(tx);
        worker.join().unwrap();
        tcp(trial, duration, warmup, false);
        tcp(trial, duration, warmup, true);
    }
}
