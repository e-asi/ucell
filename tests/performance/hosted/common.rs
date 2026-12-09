use std::time::{Duration, Instant};
use cel_schema::Value;

pub const TIMEOUT: Duration = Duration::from_secs(10);
pub const TARGET: &str = if cfg!(windows) { "x86_64-pc-windows-msvc" } else { "x86_64-unknown-linux-gnu" };
pub const KEY: &str = "LOCAL-HOSTED-BENCHMARK";
pub const WARMUP: usize = 32;

pub fn answers(n: u64) -> Vec<u64> {
    (37..60).map(|mut x| {
        let mut sum = 0;
        for _ in 0..n {
            x = (x * 48271 + 1) % 65521;
            sum += match x % 4 {
                0 => x,
                1 => x + 1,
                2 => x / 3,
                _ => x + 7,
            };
        }
        sum
    }).collect()
}

pub fn measure(
    label: &str,
    n: u64,
    count: usize,
    answers: &[u64],
    mut request: impl FnMut(u64, u64) -> Value,
) {
    for i in 0..WARMUP {
        let seed = i % answers.len();
        assert_eq!(request(n, 37 + seed as u64), Value::U64(answers[seed]));
    }
    let mut latency = Vec::with_capacity(count);
    let start = Instant::now();
    for i in 0..count {
        let seed = i % answers.len();
        let began = Instant::now();
        let result = request(n, 37 + seed as u64);
        latency.push(began.elapsed().as_nanos());
        assert_eq!(result, Value::U64(answers[seed]));
    }
    let requests_per_second = count as f64 / start.elapsed().as_secs_f64();
    latency.sort_unstable();
    let us = |percent: usize| latency[(percent * count).div_ceil(100) - 1] as f64 / 1000.0;
    println!(
        "{label},{n},{count},{requests_per_second:.3},{:.3},{:.3},{:.3}",
        us(50), us(95), us(99)
    );
}
