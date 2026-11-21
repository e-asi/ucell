use std::{hint::black_box, time::Instant};

#[cfg(not(ucell_vm))]
mod rust_kernels;

#[cfg(ucell_vm)]
#[global_allocator]
static ALLOCATOR: ucell_allocator::RuntimeAllocator = ucell_allocator::RuntimeAllocator;

fn measure(args: &[String], mut run: impl FnMut(u64, u64) -> (u64, u64, usize)) {
    let [_, _, n, seed, batch, warmup, samples] = args else {
        panic!("expected micro CASE SIZE SEED BATCH WARMUP SAMPLES")
    };
    let [n, seed, batch, warmup, samples] =
        [n, seed, batch, warmup, samples].map(|arg| arg.parse::<u64>().unwrap());
    for trial in 0..warmup + samples {
        let (mut digest, mut fuel, mut peak) = (0, 0, 0);
        let start = Instant::now();
        for invocation in 0..batch {
            let (result, used, bytes) = run(black_box(n), black_box(seed + invocation % 23));
            digest = (digest * 33 + black_box(result)) % 1_000_000_007;
            fuel += used;
            peak = peak.max(bytes);
        }
        let elapsed = start.elapsed().as_nanos();
        println!("{trial},{elapsed},{digest},{fuel},{peak}");
    }
}

fn main() {
    let args: Vec<_> = std::env::args().skip(1).collect();
    #[cfg(not(ucell_vm))]
    {
        if args[0] == "micro" {
            let kernel = rust_kernels::kernel(&args[1]);
            measure(&args, |n, seed| (kernel(n, seed), 0, 0));
        } else if args[0] == "tcp_echo" {
            println!("{}", rust_kernels::tcp_echo(&args[1]));
        } else {
            println!("{}", rust_kernels::process_case(&args[0]));
        }
    }
    #[cfg(ucell_vm)]
    {
        use ucell_nested_vm::eval::{Options, Program};
        use ucellc_mir::sum_layout::Value;
        let source = ucellc_parser::parse(include_str!("kernels.cer")).unwrap();
        if let [command, output] = args.as_slice() {
            if command == "emit-library-llvm" {
                let ir = ucellc_llvm::nested_llvm::emit_library_ir(&source).unwrap();
                std::fs::write(output, ir).unwrap();
                return;
            }
        }
        let program = Program::new(ucellc_mir::nested::lower(&source).unwrap()).unwrap();
        let name = &args[1];
        measure(&args, |n, seed| {
            let result = program.run(
                name,
                &[Value::U64(n), Value::U64(seed)],
                Options {
                    fuel: 10_000_000_000,
                    ..Options::default()
                },
            );
            assert!(
                result.error.is_none() && result.output.is_empty(),
                "{name}: {:?}",
                result.error
            );
            let Some(Value::U64(value)) = result.reply else {
                panic!("{name} did not return u64")
            };
            (
                value,
                result.stats.fuel_used,
                result.stats.peak_memory_bytes,
            )
        });
    }
}
