//! Isolated 256-byte echo diagnostic; not an Actor language benchmark.
#[cfg(windows)]
fn main() {
    use std::{
        io::{Read, Write},
        net::{TcpListener, TcpStream},
        sync::Arc,
        thread,
        time::{Duration, Instant},
    };
    use ucell_code_lifetime::CodeImage;
    use ucell_io::{
        windows_iocp::{IocpWriter, SocketId},
        IoResult,
    };
    use ucell_lifecycle::{ResidencyRegistry as Registry, RetainReason};
    struct Socket {
        stream: TcpStream,
        writer: Option<(IocpWriter, SocketId)>,
        registry: Registry,
        pending: bool,
    }
    impl Socket {
        fn new(stream: TcpStream, iocp: bool) -> Self {
            stream.set_nodelay(true).unwrap();
            let writer = if iocp {
                let writer = IocpWriter::new(2).unwrap();
                let id = writer.register(stream.try_clone().unwrap()).unwrap();
                Some((writer, id))
            } else {
                None
            };
            let registry = Registry::new();
            registry
                .register(Arc::new(CodeImage::new(1, [7; 32], 1, ())))
                .unwrap();
            Self {
                stream,
                writer,
                registry,
                pending: false,
            }
        }
        fn drain(&mut self) {
            if !self.pending {
                return;
            }
            let (writer, _) = self.writer.as_ref().unwrap();
            let deadline = Instant::now() + Duration::from_secs(2);
            loop {
                writer.poll_kernel(Duration::from_millis(10)).unwrap();
                if let Some(event) = writer.try_take_ready() {
                    assert_eq!(event.completion.outcome.result, IoResult::Bytes(256));
                    drop(event);
                    break;
                }
                assert!(Instant::now() < deadline);
            }
            self.pending = false;
        }
        fn send(&mut self, bytes: &[u8]) -> u128 {
            self.drain();
            let start = Instant::now();
            if let Some((writer, id)) = &self.writer {
                writer
                    .send(
                        *id,
                        bytes.to_vec(),
                        self.registry.pin([7; 32], RetainReason::NativeIo).unwrap(),
                    )
                    .unwrap();
                self.pending = true;
            } else {
                self.stream.write_all(bytes).unwrap();
            }
            start.elapsed().as_nanos()
        }
    }
    for round in 1..=2 {
        for mode in [false, true] {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let address = listener.local_addr().unwrap();
            let server = thread::spawn(move || {
                let mut socket = Socket::new(listener.accept().unwrap().0, mode);
                let mut buffer = [0; 256];
                while socket.stream.read_exact(&mut buffer).is_ok() {
                    socket.send(&buffer);
                }
                socket.drain();
            });
            let mut socket = Socket::new(TcpStream::connect(address).unwrap(), mode);
            let start = Instant::now();
            let mut count = 0;
            let mut send_ns = 0;
            let data = [0x5a; 256];
            while start.elapsed() < Duration::from_millis(1500) {
                send_ns += socket.send(&data);
                let mut reply = [0; 256];
                socket.stream.read_exact(&mut reply).unwrap();
                assert_eq!(reply, data);
                count += 1;
            }
            socket.drain();
            socket.stream.shutdown(std::net::Shutdown::Both).unwrap();
            server.join().unwrap();
            println!(
                "{{\"round\":{round},\"iocp\":{mode},\"per_second\":{},\"submit_us\":{}}}",
                count as f64 / start.elapsed().as_secs_f64(),
                send_ns as f64 / count as f64 / 1000.
            );
        }
    }
}
#[cfg(not(windows))]
fn main() {}
