//! Open-loop load generator. Check short replies against the oracle and record three clocks
//! (scheduled send, actual send, and reply arrival) in the client process.
use std::{
    io::{BufRead, BufReader, Write},
    net::TcpStream,
    thread,
    time::{Duration, Instant},
};
fn value(mut x: u64) -> u64 {
    let mut sum = 0;
    for _ in 0..8 {
        x = (x * 48271 + 1) % 65521;
        sum += match x % 4 {
            0 => x,
            1 => x + 1,
            2 => x / 3,
            _ => x + 7,
        };
    }
    sum
}
fn main() {
    let port = std::env::args().nth(1).unwrap();
    let mut tx = TcpStream::connect(("127.0.0.1", port.parse::<u16>().unwrap())).unwrap();
    tx.set_nodelay(true).unwrap();
    tx.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    let mut rx = BufReader::new(tx.try_clone().unwrap());
    tx.write_all(b"GO\n").unwrap();
    let mut ready = String::new();
    rx.read_line(&mut ready).unwrap();
    assert_eq!(ready.trim(), "OK");
    let t = Instant::now();
    let reading = thread::spawn(move || {
        let mut data = vec![];
        let mut counts = vec![];
        for l in rx.lines() {
            let l = l.unwrap();
            let at = Instant::now();
            let s = l.split_whitespace().collect::<Vec<_>>();
            match s[0] {
                "R" => {
                    let i: usize = s[1].parse().unwrap();
                    assert_eq!(i, data.len());
                    assert_eq!(s[4].parse::<u64>().unwrap(), value(37 + (i % 23) as u64));
                    data.push((
                        at,
                        s[2].parse::<u64>().unwrap(),
                        s[3].parse::<u64>().unwrap(),
                        s.get(5).map_or_else(
                            || s[2].parse::<u64>().unwrap(),
                            |x| x.parse::<u64>().unwrap(),
                        ),
                    ));
                }
                "C" => counts.push(l),
                "DONE" => return (data, counts),
                _ => panic!("{}", l),
            }
        }
        panic!("unexpected EOF")
    });
    let mut sent = vec![];
    for i in 0..850 {
        let due = t + Duration::from_micros(2000 * i);
        while let Some(left) = due.checked_duration_since(Instant::now()) {
            if left > Duration::from_millis(2) {
                thread::sleep(left - Duration::from_millis(1));
            } else {
                thread::yield_now();
            }
        }
        let actual = Instant::now();
        writeln!(tx, "{i}").unwrap();
        sent.push((due, actual));
    }
    writeln!(tx, "END").unwrap();
    let (replies, counts) = reading.join().unwrap();
    assert_eq!(replies.len(), 850);
    for (i, ((at, q, done, dispatch), (due, actual))) in replies.into_iter().zip(sent).enumerate() {
        println!(
            "S,{i},{q},{done},{},{},{},{dispatch}",
            (at - actual).as_nanos(),
            (at - due).as_nanos(),
            (actual - due).as_nanos()
        );
    }
    for c in counts {
        println!("{}", c.replace(' ', ","));
    }
}
