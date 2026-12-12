//! Serialize access to process stdin. A timed-out request leaves both its
//! buffered prefix and any outstanding OS read for the next consumer.
use super::*;
use std::sync::OnceLock;

struct Reader {
    buffered: Vec<u8>,
    eof: bool,
    pending: bool,
    request: SyncSender<()>,
    reply: Receiver<io::Result<Vec<u8>>>,
}

impl Reader {
    fn new() -> io::Result<Self> {
        let (send, req) = mpsc::sync_channel(1);
        let (answer, reply) = mpsc::sync_channel(1);
        thread::Builder::new()
            .name("cel-stdin".into())
            .spawn(move || {
                while req.recv().is_ok() {
                    let mut bytes = vec![0; 4096];
                    let chunk = io::stdin().read(&mut bytes).map(|n| {
                        bytes.truncate(n);
                        bytes
                    });
                    if answer.send(chunk).is_err() {
                        break;
                    }
                }
            })?;
        Ok(Self {
            buffered: Vec::new(),
            eof: false,
            pending: false,
            request: send,
            reply,
        })
    }

    fn fill(&mut self, check: &impl Fn() -> io::Result<()>) -> io::Result<()> {
        if !self.pending {
            self.request
                .send(())
                .map_err(|_| input("stdin reader closed"))?;
            self.pending = true;
        }
        loop {
            check()?;
            match self.reply.recv_timeout(Duration::from_millis(20)) {
                Ok(chunk) => {
                    self.pending = false;
                    let bytes = chunk?;
                    self.eof = bytes.is_empty();
                    self.buffered.extend(bytes);
                    return Ok(());
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(_) => return Err(input("stdin reader closed")),
            }
        }
    }

    fn take(&mut self, n: usize) -> io::Result<Value> {
        let s = String::from_utf8(self.buffered.drain(..n).collect())
            .map_err(|_| input("standard input is not valid UTF-8"))?;
        Ok(Value::Some(Box::new(Value::Text(s))))
    }

    fn read(
        &mut self,
        count: Option<usize>,
        limit: usize,
        check: impl Fn() -> io::Result<()>,
    ) -> io::Result<Value> {
        let mut scan = 0;
        let mut chars = 0;
        loop {
            check()?;
            if count == Some(0) {
                return self.take(0);
            }
            while scan < self.buffered.len() && scan < limit {
                let first = self.buffered[scan];
                if count.is_none() {
                    scan += 1;
                    if first == b'\n' {
                        return self.take(scan);
                    }
                } else {
                    let width = match first {
                        0..=127 => 1,
                        0xc2..=0xdf => 2,
                        0xe0..=0xef => 3,
                        0xf0..=0xf4 => 4,
                        _ => 1,
                    };
                    if scan + width > self.buffered.len() {
                        break;
                    }
                    if scan + width > limit {
                        return Err(input("standard input exceeds byte budget"));
                    }
                    scan += width;
                    chars += 1;
                    if count == Some(chars) {
                        return self.take(scan);
                    }
                }
            }
            if self.buffered.len() > limit {
                return Err(input("standard input exceeds byte budget"));
            }
            if self.eof {
                return if self.buffered.is_empty() {
                    Ok(Value::None)
                } else {
                    self.take(self.buffered.len())
                };
            }
            self.fill(&check)?;
        }
    }
}

pub(super) fn read(
    count: Option<usize>,
    limit: usize,
    check: impl Fn() -> io::Result<()>,
) -> io::Result<Value> {
    static STDIN: OnceLock<Mutex<Option<Reader>>> = OnceLock::new();
    let mut reader = lock(STDIN.get_or_init(|| Mutex::new(None)));
    if reader.is_none() {
        *reader = Some(Reader::new()?);
    }
    reader
        .as_mut()
        .expect("initialized reader")
        .read(count, limit, check)
}
