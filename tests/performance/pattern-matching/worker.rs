use cel_nested_vm::eval::{Engine, Options, Program};
use celc_mir::sum_layout::Value;
use std::time::Instant;

#[global_allocator]
static ALLOCATOR: cel_allocator::RuntimeAllocator = cel_allocator::RuntimeAllocator;

fn main() {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let [source_file, mode, count, seed, warmups, samples, entries @ ..] = args.as_slice() else {
        panic!("usage: pattern_dispatch_bench SOURCE mir|jit COUNT SEED WARMUPS SAMPLES ENTRY...");
    };
    assert!(!entries.is_empty());
    let engine = match mode.as_str() {
        "mir" => Engine::Mir,
        "jit" => Engine::CraneliftJit,
        _ => panic!("unknown engine {mode}"),
    };
    let params = [
        Value::I64(count.parse().unwrap()),
        Value::I64(seed.parse().unwrap()),
    ];
    let warmups: usize = warmups.parse().unwrap();
    let samples: usize = samples.parse().unwrap();
    let text = std::fs::read_to_string(source_file).unwrap();
    let source = celc_parser::parse(&text).expect("parse pattern workloads");
    let source = celc_project::link_standard_imports(source).expect("link standard list patterns");
    let lowered = celc_mir::nested::lower(&source).expect("lower pattern workloads");
    let program = Program::new(lowered).expect("build pattern workloads");
    for entry in entries {
        if engine == Engine::CraneliftJit {
            if let Err(error) = program.prepare_jit(entry) {
                println!("{entry},unsupported,{error}");
                continue;
            }
        }
        for index in 0..warmups + samples {
            let start = Instant::now();
            let result = program.run_with_engine(entry, &params, Options::default(), engine);
            let elapsed = start.elapsed().as_nanos();
            assert!(result.output.is_empty(), "unexpected output from {entry}");
            assert!(result.error.is_none(), "{entry}: {:?}", result.error);
            let Some(Value::I64(checksum)) = result.reply else {
                panic!("{entry} did not return i64");
            };
            if engine == Engine::CraneliftJit && result.stats.backend != "cranelift-jit" {
                assert!(
                    index == 0,
                    "{entry} unexpectedly switched away from Cranelift"
                );
                println!(
                    "{entry},unsupported,actual backend {}",
                    result.stats.backend
                );
                break;
            }
            println!(
                "{entry},{index},{elapsed},{checksum},{}",
                result.stats.backend
            );
        }
    }
}
