//! Time fresh compilation from lowered MIR. Plan::compile itself prepares executable code,
//! so it must not run before sample zero in this process. Drop occurs outside the timer.
use std::{sync::Arc, time::Instant};
fn main() {
    let text = std::fs::read_to_string("tests/performance/hosted/worker.cer").unwrap();
    let ast = ucellc_parser::parse(&text).unwrap();
    let (_, mut bodies) =
        ucellc_actor::async_actor::lower_programs(&ast, "Worker", 1, &[]).unwrap();
    let body = Arc::new(bodies.remove(&1).unwrap());
    for i in 0..22 {
        let start = Instant::now();
        let exe = ucell_nested_vm::owned_async::Executable::prepare(body.clone()).unwrap();
        let ns = start.elapsed().as_nanos();
        std::hint::black_box(&exe);
        println!("compile,{i},{ns}");
    }
}
