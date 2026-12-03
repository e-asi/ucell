//! Same load generator/framing for native Rust and Erlang TCP echo servers.
//! External servers use separate processes. No cel RPC capabilities here.
mod support;
use hmac::{Hmac, Mac};
use mio::{net::TcpStream as Socket, Events, Interest, Poll, Token};
use sha2::Sha256;
use std::{
    collections::HashMap,
    io::{self, BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    process::{Child, Command, Stdio},
    sync::{mpsc, Arc, Barrier},
    thread,
    time::{Duration, Instant},
};
use subtle::ConstantTimeEq;
const KEY: [u8; 32] = [81; 32];
const MAX: usize = 1024 * 1024;
fn argument(name: &str, default: &str) -> String {
    let args = std::env::args().collect::<Vec<_>>();
    args.windows(2)
        .find(|p| p[0] == name)
        .map(|p| p[1].clone())
        .unwrap_or_else(|| default.into())
}
fn digest(header: &[u8], payload: &[u8]) -> [u8; 32] {
    let mut h = Hmac::<Sha256>::new_from_slice(&KEY).unwrap();
    h.update(header);
    h.update(payload);
    h.finalize().into_bytes().into()
}
fn encode(out: &mut Vec<u8>, payload: &[u8], mac: bool) {
    let header = ((payload.len() + if mac { 32 } else { 0 }) as u32).to_be_bytes();
    out.extend_from_slice(&header);
    out.extend_from_slice(payload);
    if mac {
        out.extend_from_slice(&digest(&header, payload));
    }
}
fn decode<'a>(header: &[u8], packet: &'a [u8], mac: bool) -> &'a [u8] {
    if !mac {
        return packet;
    }
    assert!(packet.len() >= 32);
    let (payload, tag) = packet.split_at(packet.len() - 32);
    assert!(bool::from(digest(header, payload).ct_eq(tag)));
    payload
}
fn rust_echo(stream: TcpStream, batch: usize, mac: bool) {
    stream.set_nodelay(true).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let mut reader = BufReader::with_capacity(65536, stream.try_clone().unwrap());
    let mut writer = stream;
    loop {
        let mut out = Vec::new();
        for index in 0..batch {
            if index > 0 {
                let buffer = reader.buffer();
                if buffer.len() < 4 {
                    break;
                }
                let size = u32::from_be_bytes(buffer[..4].try_into().unwrap()) as usize;
                if buffer.len() < size + 4 {
                    break;
                }
            }
            let mut header = [0; 4];
            match reader.read_exact(&mut header) {
                Ok(()) => {}
                Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return,
                Err(e) => panic!("server read: {e}"),
            };
            let size = u32::from_be_bytes(header) as usize;
            assert!((8..=MAX).contains(&size));
            let mut packet = vec![0; size];
            reader.read_exact(&mut packet).unwrap();
            encode(&mut out, decode(&header, &packet, mac), mac);
        }
        writer.write_all(&out).unwrap();
    }
}
fn rust_server() {
    let peers = support::option("--peers", 1) as usize;
    let batch = support::option("--batch", 8) as usize;
    let mac = support::option("--mac", 0) != 0;
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    println!("PORT {}", listener.local_addr().unwrap().port());
    io::stdout().flush().unwrap();
    let acceptor = thread::spawn(move || {
        let mut workers = vec![];
        for _ in 0..peers {
            let (stream, _) = listener.accept().unwrap();
            workers.push(thread::spawn(move || rust_echo(stream, batch, mac)));
        }
        for worker in workers {
            worker.join().unwrap();
        }
    });
    let _ = io::stdin().read_line(&mut String::new());
    acceptor.join().unwrap();
}
struct Server {
    child: Child,
    port: u16,
}
impl Server {
    fn start(language: &str, peers: usize, batch: usize, mac: bool) -> Self {
        let mut command = if language == "rust" {
            let mut c = Command::new(std::env::current_exe().unwrap());
            c.args([
                "--serve",
                "1",
                "--peers",
                &peers.to_string(),
                "--batch",
                &batch.to_string(),
                "--mac",
                if mac { "1" } else { "0" },
            ]);
            c
        } else {
            assert_eq!(language, "erlang");
            let executable = argument("--erl", r"D:\Program Files\Erlang OTP\bin\erl.exe");
            let beam =
                std::fs::canonicalize(argument("--beam-dir", "target/language-compare-beam"))
                    .unwrap();
            let mut c = Command::new(executable);
            c.arg("-noshell")
                .arg("-pa")
                .arg(beam)
                .arg("-eval")
                .arg(format!(
                    "compare_erlang:tcp_server({batch},{}).",
                    if mac { "true" } else { "false" }
                ));
            c
        };
        let child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .unwrap();
        let mut server = Self { child, port: 0 };
        let mut stdout = BufReader::new(server.child.stdout.take().unwrap());
        loop {
            let mut line = String::new();
            assert!(
                stdout.read_line(&mut line).unwrap() > 0,
                "server exited before PORT"
            );
            if let Some(port) = line.strip_prefix("PORT ") {
                server.port = port.trim().parse().unwrap();
                break;
            }
            eprint!("{line}");
        }
        server
    }
    fn stop(&mut self) {
        if let Some(mut stdin) = self.child.stdin.take() {
            let _ = stdin.write_all(b"stop\n");
        }
        assert!(self.child.wait().unwrap().success(), "server failed");
    }
}
impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
struct Client {
    socket: Socket,
    poll: Poll,
    events: Events,
    read: Vec<u8>,
    tx: Vec<u8>,
    offset: usize,
    writable: bool,
}
impl Client {
    fn connect(port: u16) -> Self {
        let stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        stream.set_nodelay(true).unwrap();
        stream.set_nonblocking(true).unwrap();
        let mut socket = Socket::from_std(stream);
        let poll = Poll::new().unwrap();
        poll.registry()
            .register(&mut socket, Token(1), Interest::READABLE)
            .unwrap();
        Self {
            socket,
            poll,
            events: Events::with_capacity(8),
            read: vec![],
            tx: vec![],
            offset: 0,
            writable: false,
        }
    }
    fn phase(
        &mut self,
        size: usize,
        window: usize,
        batch: usize,
        mac: bool,
        duration: Duration,
    ) -> (u64, Vec<u64>) {
        let until = Instant::now() + duration;
        let mut pending = HashMap::<u64, Instant>::new();
        let mut next = 1u64;
        let mut count = 0;
        let mut samples = vec![];
        let mut scratch = [0; 65536];
        loop {
            assert!(
                Instant::now() < until + Duration::from_secs(10),
                "TCP phase stalled"
            );
            let mut progress = false;
            if self.tx.is_empty() && pending.len() < window && Instant::now() < until {
                for _ in 0..batch.min(window - pending.len()) {
                    let mut payload = vec![0x5a; size];
                    payload[..8].copy_from_slice(&next.to_le_bytes());
                    let began = Instant::now();
                    encode(&mut self.tx, &payload, mac);
                    pending.insert(next, began);
                    next += 1;
                }
                self.offset = 0;
                progress = true;
            }
            while self.offset < self.tx.len() {
                match self.socket.write(&self.tx[self.offset..]) {
                    Ok(0) => panic!("write zero"),
                    Ok(n) => {
                        self.offset += n;
                        progress = true;
                    }
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                    Err(e) => panic!("client write: {e}"),
                }
            }
            if self.offset == self.tx.len() {
                self.tx.clear();
                self.offset = 0;
            }
            loop {
                match self.socket.read(&mut scratch) {
                    Ok(0) => panic!("early EOF"),
                    Ok(n) => {
                        self.read.extend_from_slice(&scratch[..n]);
                        progress = true;
                    }
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                    Err(e) => panic!("client read: {e}"),
                }
            }
            let mut consumed = 0;
            while self.read.len() - consumed >= 4 {
                let header = &self.read[consumed..consumed + 4];
                let length = u32::from_be_bytes(header.try_into().unwrap()) as usize;
                assert!(length <= MAX);
                if self.read.len() - consumed < 4 + length {
                    break;
                }
                let payload = decode(header, &self.read[consumed + 4..consumed + 4 + length], mac);
                assert!(payload.len() == size && payload[8..].iter().all(|byte| *byte == 0x5a));
                let sequence = u64::from_le_bytes(payload[..8].try_into().unwrap());
                let began = pending
                    .remove(&sequence)
                    .expect("wrong or duplicate sequence");
                if samples.len() < 1_000_000 {
                    samples.push(began.elapsed().as_nanos() as u64);
                }
                count += 1;
                consumed += 4 + length;
                progress = true;
            }
            if consumed > 0 {
                self.read.drain(..consumed);
            }
            if Instant::now() >= until && pending.is_empty() && self.tx.is_empty() {
                assert!(self.read.is_empty());
                return (count, samples);
            }
            let writable = !self.tx.is_empty();
            if writable != self.writable {
                self.poll
                    .registry()
                    .reregister(
                        &mut self.socket,
                        Token(1),
                        if writable {
                            Interest::READABLE.add(Interest::WRITABLE)
                        } else {
                            Interest::READABLE
                        },
                    )
                    .unwrap();
                self.writable = writable;
            }
            if !progress {
                self.poll
                    .poll(&mut self.events, Some(Duration::from_millis(10)))
                    .unwrap();
            }
        }
    }
}
enum Progress {
    Ready,
    Done(u64, Vec<u64>),
    Failed,
}
fn run(
    language: &str,
    peers: usize,
    window: usize,
    mac: bool,
    trial: u64,
    duration: Duration,
    warmup: Duration,
) {
    let size = 1024;
    let batch = 8;
    let mut server = Server::start(language, peers, batch, mac);
    let barrier = Arc::new(Barrier::new(peers + 1));
    let (tx, rx) = mpsc::channel();
    let mut workers = vec![];
    for _ in 0..peers {
        let mut client = Client::connect(server.port);
        let ready = Arc::clone(&barrier);
        let sender = tx.clone();
        workers.push(thread::spawn(move || {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                client.phase(size, window, batch, mac, warmup);
                sender.send(Progress::Ready).unwrap();
                ready.wait();
                let (count, samples) = client.phase(size, window, batch, mac, duration);
                sender.send(Progress::Done(count, samples)).unwrap();
            }));
            if result.is_err() {
                let _ = sender.send(Progress::Failed);
            }
        }));
    }
    for _ in 0..peers {
        assert!(
            matches!(
                rx.recv_timeout(Duration::from_secs(30)).unwrap(),
                Progress::Ready
            ),
            "client warmup failed"
        );
    }
    let began = Instant::now();
    barrier.wait();
    let (mut count, mut samples) = (0, vec![]);
    for _ in 0..peers {
        match rx.recv_timeout(duration + Duration::from_secs(15)).unwrap() {
            Progress::Done(n, latency) => {
                count += n;
                samples.extend(latency);
            }
            _ => panic!("client failed"),
        }
    }
    let seconds = began.elapsed().as_secs_f64();
    for worker in workers {
        worker.join().unwrap();
    }
    server.stop();
    samples.sort_unstable();
    println!("{{\"kind\":\"shared_tcp\",\"language\":\"{language}\",\"trial\":{trial},\"payload_bytes\":{size},\"peers\":{peers},\"window_per_peer\":{window},\"batch\":{batch},\"hmac\":{mac},\"completed\":{count},\"latency_samples\":{},\"wall_seconds\":{seconds:.6},\"rpc_per_second\":{:.3},\"p50_us\":{:.3},\"p95_us\":{:.3},\"p99_us\":{:.3}}}",
  samples.len(),count as f64/seconds,support::percentile(&samples,50),support::percentile(&samples,95),support::percentile(&samples,99));
}
fn main() {
    if cfg!(debug_assertions) { panic!("use --release"); }
    if support::option("--serve", 0) != 0 {
        rust_server();
        return;
    }
    let duration = Duration::from_millis(support::option("--duration-ms", 2000));
    let warmup = Duration::from_millis(support::option("--warmup-ms", 300));
    let language = argument("--language", "rust");
    let selected_peers = support::option("--peers", 0) as usize;
    let selected_window = support::option("--window", 0) as usize;
    let mac_modes: &[bool] = match argument("--hmac", "both").as_str() {
        "both" => &[false, true],
        "0" => &[false],
        "1" => &[true],
        _ => panic!("--hmac must be 0, 1, or both"),
    };
    for trial in 1..=support::option("--trials", 3) {
        let trial = trial + support::option("--trial-base", 0);
        for &mac in mac_modes {
            for (peers, default_window) in [(1, 16), (4, 8), (16, 8)] {
                if selected_peers > 0 && peers != selected_peers {
                    continue;
                }
                let window = if selected_window == 0 { default_window } else { selected_window };
                run(&language, peers, window, mac, trial, duration, warmup);
            }
        }
    }
}
