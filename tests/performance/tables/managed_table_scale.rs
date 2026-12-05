//! Capacity acceptance through compiled .cer handlers and the resident Actor service.
#[path = "../../../src/cel-distributed/examples/support/mod.rs"]
mod support;
use std::time::{Duration, Instant};
use cel_eval::resident::{Plan, Session};
use celc_mir::sum_layout::Value;

const PROGRAM: &str = include_str!("managed_table_scale.cer");

fn call(session: &mut Session, id: u32, arguments: Vec<Value>) -> Value {
    let result = session
        .request_values(id, arguments, Instant::now() + Duration::from_secs(30))
        .unwrap()
        .outcome;
    assert_eq!(result.error, None);
    result.reply.unwrap()
}
fn main() {
    support::fail_fast();
    let n = support::option("--count", 10_000_000);
    assert!(n > 0 && n <= u64::MAX / 16);
    let mut session = Plan::compile(PROGRAM, "Rows", Default::default())
        .unwrap()
        .start()
        .unwrap();
    let [open, put, get, size, clear] = ["Open", "Put", "Get", "Size", "Clear"].map(|name| {
        session
            .contract()
            .handlers
            .iter()
            .find(|h| h.name == name)
            .unwrap()
            .id
    });
    let table = call(&mut session, open, vec![]);
    assert_ne!(table, Value::U64(0));
    let base = support::Metrics::start().finish().2;
    let start = Instant::now();
    for first in (0..n).step_by(256) {
        let end = n.min(first + 256);
        let elements: Vec<_> = (first..end)
            .map(|id| Value::bytes(id.to_be_bytes().to_vec()))
            .collect();
        let keys = Value::Vector {
            capacity: elements.len(),
            elements: elements.into(),
        };
        assert_eq!(
            call(&mut session, put, vec![table.clone(), keys.clone(), keys]),
            Value::U64(end - first)
        );
    }
    let elapsed = start.elapsed();
    assert_eq!(call(&mut session, size, vec![table.clone()]), Value::U64(n));
    for id in [0, n / 2, n - 1] {
        assert_eq!(
            call(
                &mut session,
                get,
                vec![table.clone(), Value::bytes(id.to_be_bytes().to_vec())]
            ),
            Value::Bool(true)
        );
    }
    let bytes = support::Metrics::start().finish().2.unwrap();
    assert_eq!(
        call(&mut session, clear, vec![table.clone()]),
        Value::U64(n)
    );
    assert_eq!(call(&mut session, size, vec![table]), Value::U64(0));
    println!(
        "{{\"rows\":{n},\"put_seconds\":{:.6},\"full_rss\":{bytes},\"baseline_rss\":{}}}",
        elapsed.as_secs_f64(), support::memory(base)
    );
}
