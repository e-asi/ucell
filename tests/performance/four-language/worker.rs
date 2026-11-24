use std::{hint::black_box, time::Instant};

#[cfg(not(ucell_vm))]
mod rust_kernels;

#[cfg(ucell_vm)]
#[global_allocator]
static ALLOCATOR: ucell_allocator::RuntimeAllocator = ucell_allocator::RuntimeAllocator;

#[cfg(ucell_vm)]
fn parse_env_flag(name: &str, value: Option<&std::ffi::OsStr>) -> bool {
    let Some(raw) = value else { return false };
    let text = raw
        .to_str()
        .unwrap_or_else(|| panic!("invalid non-UTF-8 {name} value"));
    match text.trim().to_ascii_lowercase().as_str() {
        "" | "0" | "off" | "false" | "no" => false,
        "1" | "on" | "true" | "yes" => true,
        other => panic!("invalid {name} value `{other}`; expected 0/1/off/on/false/true"),
    }
}

#[cfg(ucell_vm)]
fn peak_rss_bytes() -> u64 {
    #[cfg(windows)]
    {
        #[repr(C)]
        struct ProcessMemoryCounters {
            cb: u32,
            page_fault_count: u32,
            peak_working_set_size: usize,
            working_set_size: usize,
            quota_peak_paged_pool_usage: usize,
            quota_paged_pool_usage: usize,
            quota_peak_non_paged_pool_usage: usize,
            quota_non_paged_pool_usage: usize,
            pagefile_usage: usize,
            peak_pagefile_usage: usize,
        }
        extern "system" {
            fn GetCurrentProcess() -> *mut std::ffi::c_void;
            fn K32GetProcessMemoryInfo(
                process: *mut std::ffi::c_void,
                ppsmem_counters: *mut ProcessMemoryCounters,
                cb: u32,
            ) -> i32;
        }
        let mut counters = std::mem::MaybeUninit::<ProcessMemoryCounters>::zeroed();
        let size = std::mem::size_of::<ProcessMemoryCounters>() as u32;
        unsafe {
            (*counters.as_mut_ptr()).cb = size;
            if K32GetProcessMemoryInfo(GetCurrentProcess(), counters.as_mut_ptr(), size) != 0 {
                return counters.assume_init().peak_working_set_size as u64;
            }
        }
        0
    }
    #[cfg(not(windows))]
    {
        if let Ok(status) = std::fs::read_to_string("/proc/self/status") {
            for line in status.lines() {
                if let Some(rest) = line.strip_prefix("VmHWM:") {
                    if let Some(kb) = rest.split_whitespace().next().and_then(|v| v.parse::<u64>().ok()) {
                        return kb * 1024;
                    }
                }
            }
        }
        0
    }
}

fn measure(
    args: &[String],
    mut run: impl FnMut(u64, u64) -> (u64, u64, usize, Option<(&'static str, bool)>),
) {
    let [_, _, n, seed, batch, warmup, samples] = args else {
        panic!("expected micro CASE SIZE SEED BATCH WARMUP SAMPLES")
    };
    let [n, seed, batch, warmup, samples] =
        [n, seed, batch, warmup, samples].map(|arg| arg.parse::<u64>().unwrap());
    #[cfg(ucell_vm)]
    let report_rss = parse_env_flag(
        "UCELL_REPORT_RSS",
        std::env::var_os("UCELL_REPORT_RSS").as_deref(),
    );
    for trial in 0..warmup + samples {
        let (mut digest, mut fuel, mut peak) = (0, 0, 0);
        let (mut jit_hits, mut interp_hits, mut label) = (0u64, 0u64, None::<&'static str>);
        let start = Instant::now();
        for invocation in 0..batch {
            let (result, used, bytes, meta) = run(black_box(n), black_box(seed + invocation % 23));
            digest = (digest * 33 + black_box(result)) % 1_000_000_007;
            fuel += used;
            peak = peak.max(bytes);
            if let Some((backend, jit_unaccounted)) = meta {
                label = Some(backend);
                if jit_unaccounted {
                    jit_hits += 1;
                } else {
                    interp_hits += 1;
                }
            }
        }
        let elapsed = start.elapsed().as_nanos();
        if let Some(base_backend) = label {
            let actual = if jit_hits == batch {
                "jit"
            } else if jit_hits > 0 && interp_hits > 0 {
                "jit-partial"
            } else {
                base_backend
            };
            let metered = if jit_hits > 0 { "no" } else { "yes" };
            #[cfg(ucell_vm)]
            if report_rss {
                let rss = peak_rss_bytes();
                println!("{trial},{elapsed},{digest},{fuel},{peak},{actual},{metered},{rss}");
                continue;
            }
            println!("{trial},{elapsed},{digest},{fuel},{peak},{actual},{metered}");
        } else {
            println!("{trial},{elapsed},{digest},{fuel},{peak}");
        }
    }
}

fn main() {
    let args: Vec<_> = std::env::args().skip(1).collect();
    #[cfg(not(ucell_vm))]
    {
        if args[0] == "micro" {
            let kernel = rust_kernels::kernel(&args[1]);
            measure(&args, |n, seed| (kernel(n, seed), 0, 0, None));
        } else if args[0] == "tcp_echo" {
            println!("{}", rust_kernels::tcp_echo(&args[1]));
        } else {
            println!("{}", rust_kernels::process_case(&args[0]));
        }
    }
    #[cfg(ucell_vm)]
    {
        use ucell_nested_vm::eval::{Engine, Options, Program};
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
        let engine = match args[0].as_str() {
            "micro-mir" => Engine::Mir,
            "micro-bytecode" => Engine::Bytecode,
            "micro-bytecode-stack" => Engine::BytecodeStack,
            "micro-cranelift" => Engine::CraneliftJit,
            "micro-tiered" => Engine::Tiered,
            "micro" => Engine::default(),
            command => panic!("unknown VM benchmark command {command}"),
        };
        if matches!(args[0].as_str(), "micro-bytecode" | "micro-bytecode-stack") {
            assert!(program.supports_bytecode(name), "{name} fell back to MIR");
        }
        let use_jit = parse_env_flag("UCELL_JIT", std::env::var_os("UCELL_JIT").as_deref());
        let interp_backend = if use_jit {
            "jit-fallback"
        } else if matches!(engine, Engine::CraneliftJit) {
            if program.supports_cranelift_jit(name) {
                "cranelift-jit"
            } else if program.supports_bytecode(name) {
                "bytecode-stack"
            } else {
                "mir"
            }
        } else if matches!(engine, Engine::Tiered) {
            "tiered"
        } else if matches!(engine, Engine::Mir) || !program.supports_bytecode(name) {
            "mir"
        } else if matches!(engine, Engine::Bytecode) {
            "bytecode"
        } else {
            "bytecode-stack"
        };
        measure(&args, |n, seed| {
            let options = Options {
                fuel: 200_000_000_000,
                ..Options::default()
            };
            let result = if use_jit {
                program.run_jit(name, &[Value::U64(n), Value::U64(seed)], options)
            } else {
                program.run_with_engine(
                    name,
                    &[Value::U64(n), Value::U64(seed)],
                    options,
                    engine,
                )
            };
            assert!(
                result.error.is_none() && result.output.is_empty(),
                "{name}: {:?}",
                result.error
            );
            let Some(Value::U64(value)) = result.reply else {
                panic!("{name} did not return u64")
            };
            let actual_backend = if use_jit {
                interp_backend
            } else if !result.stats.backend.is_empty() {
                result.stats.backend
            } else {
                interp_backend
            };
            (
                value,
                result.stats.fuel_used,
                result.stats.peak_memory_bytes,
                Some((actual_backend, result.stats.jit_unaccounted)),
            )
        });
    }
}
