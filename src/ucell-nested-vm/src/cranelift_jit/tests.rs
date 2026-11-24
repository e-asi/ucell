//! Differential and managed-control tests for the Tier 1 Cranelift JIT.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ucellc_mir::nested;
use ucellc_mir::sum_layout::{FloatValue, Value, WideValue};

use crate::eval::{Engine, Error, Options, Program};
use crate::Fault;

fn build_program(source: &str) -> Program {
    let ast = ucellc_parser::parse(source).expect("parse source");
    let mir = nested::lower(&ast).expect("lower MIR");
    Program::new(mir).expect("prepare Program")
}

fn assert_matches_mir(program: &Program, entry: &str, args: &[Value]) {
    if !program.supports_cranelift_jit(entry) {
        panic!("{entry} should be Cranelift JIT eligible");
    }
    let mir = program.run_with_engine(entry, args, Options::default(), Engine::Mir);
    let jit = program.run_with_engine(entry, args, Options::default(), Engine::CraneliftJit);
    assert_eq!(jit.stats.backend, "cranelift-jit");
    assert!(!jit.stats.jit_unaccounted);
    assert_eq!(jit.error, mir.error, "{entry}({args:?}) error mismatch");
    assert_eq!(jit.reply, mir.reply, "{entry}({args:?}) reply mismatch");
    assert!(jit.stats.fuel_used > 0, "{entry}({args:?}) reported zero fuel");
}

#[test]
fn loops_recursion_and_mutual_recursion_match_mir() {
    let program = build_program(
        r#"
        fn loop_sum(n: u64, seed: u64) -> u64 {
            i: u64 = 0;
            total: u64 = seed;
            while i < n {
                total += i;
                i += 1;
            }
            return total;
        }
        fn fib(n: u64) -> u64 {
            if n <= 1 -> begin return n; end end
            return fib(n - 1) + fib(n - 2);
        }
        fn is_even(n: u64) -> bool {
            if n == 0 -> begin return true; end end
            return is_odd(n - 1);
        }
        fn is_odd(n: u64) -> bool {
            if n == 0 -> begin return false; end end
            return is_even(n - 1);
        }
        "#,
    );
    assert_matches_mir(&program, "loop_sum", &[Value::U64(1000), Value::U64(7)]);
    assert_matches_mir(&program, "fib", &[Value::U64(14)]);
    assert_matches_mir(&program, "is_even", &[Value::U64(10)]);
    assert_matches_mir(&program, "is_even", &[Value::U64(11)]);
}

#[test]
fn checked_integer_arithmetic_and_bitwise_match_mir() {
    let program = build_program(
        r#"
        fn add_i(a: i64, b: i64) -> i64 { return a + b; }
        fn sub_u(a: u64, b: u64) -> u64 { return a - b; }
        fn mul_i(a: i64, b: i64) -> i64 { return a * b; }
        fn div_i(a: i64, b: i64) -> i64 { return a / b; }
        fn rem_i(a: i64, b: i64) -> i64 { return a % b; }
        fn neg_i(a: i64) -> i64 { return -a; }
        fn shl_i(a: i64, b: i64) -> i64 { return a bsl b; }
        fn shr_i(a: i64, b: i64) -> i64 { return a bsr b; }
        fn bits_u(a: u64, b: u64) -> u64 { return ((a band b) bor (a bxor b)) bxor (bnot a); }
        "#,
    );
    assert_matches_mir(&program, "add_i", &[Value::I64(10), Value::I64(-3)]);
    assert_matches_mir(&program, "add_i", &[Value::I64(i64::MAX), Value::I64(1)]);
    assert_matches_mir(&program, "sub_u", &[Value::U64(3), Value::U64(5)]);
    assert_matches_mir(&program, "mul_i", &[Value::I64(i64::MAX), Value::I64(2)]);
    assert_matches_mir(&program, "div_i", &[Value::I64(10), Value::I64(0)]);
    assert_matches_mir(&program, "div_i", &[Value::I64(i64::MIN), Value::I64(-1)]);
    assert_matches_mir(&program, "rem_i", &[Value::I64(i64::MIN), Value::I64(-1)]);
    assert_matches_mir(&program, "rem_i", &[Value::I64(-17), Value::I64(5)]);
    assert_matches_mir(&program, "neg_i", &[Value::I64(i64::MIN)]);
    assert_matches_mir(&program, "neg_i", &[Value::I64(42)]);
    assert_matches_mir(&program, "shl_i", &[Value::I64(1), Value::I64(63)]);
    assert_matches_mir(&program, "shl_i", &[Value::I64(1), Value::I64(64)]);
    assert_matches_mir(&program, "shl_i", &[Value::I64(1), Value::I64(-1)]);
    assert_matches_mir(&program, "shr_i", &[Value::I64(-16), Value::I64(2)]);
    assert_matches_mir(&program, "shr_i", &[Value::I64(16), Value::I64(64)]);
    assert_matches_mir(&program, "bits_u", &[Value::U64(0xF0F0_1234), Value::U64(0x0FF0_5678)]);
}

#[test]
fn floats_structs_and_sums_match_mir() {
    let program = build_program(
        r#"
        struct Point { x: i64, y: i64 }
        enum Choice { Empty, Pair(Point), Flag(bool) }

        fn float_ops(a: f64, b: f64) -> f64 {
            c: f64 = (a + b) * (a - b) / b;
            return c % 3.5;
        }
        fn float_eq(a: f64, b: f64) -> bool { return a == b; }
        fn move_point(p: Point, dx: i64) -> Point {
            q: Point = p;
            q.x = q.x + dx;
            return q;
        }
        fn eval_choice(c: Choice) -> Option<i64> {
            return case c of
                Choice::Empty -> None;
                Choice::Pair(p) -> Some(p.x + p.y);
                Choice::Flag(b) -> case b of true -> Some(1); false -> Some(0) end
            end;
        }
        fn trap_if_zero(x: u64) -> u64 {
            assert(x != 0);
            return x;
        }
        "#,
    );
    assert_matches_mir(
        &program,
        "float_ops",
        &[
            Value::Float(FloatValue::F64(7.25f64.to_bits())),
            Value::Float(FloatValue::F64(2.5f64.to_bits())),
        ],
    );
    assert_matches_mir(
        &program,
        "float_eq",
        &[
            Value::Float(FloatValue::F64(f64::NAN.to_bits())),
            Value::Float(FloatValue::F64(f64::NAN.to_bits())),
        ],
    );
    let pt = Value::Record(vec![Value::I64(10), Value::I64(-4)]);
    assert_matches_mir(&program, "move_point", &[pt.clone(), Value::I64(5)]);
    assert_matches_mir(
        &program,
        "eval_choice",
        &[Value::Variant { tag: 0, payload: None }],
    );
    assert_matches_mir(
        &program,
        "eval_choice",
        &[Value::Variant { tag: 1, payload: Some(Box::new(pt)) }],
    );
    assert_matches_mir(
        &program,
        "eval_choice",
        &[Value::Variant { tag: 2, payload: Some(Box::new(Value::Bool(true))) }],
    );
    assert_matches_mir(&program, "trap_if_zero", &[Value::U64(0)]);
    let trapped = program.run_with_engine("trap_if_zero", &[Value::U64(0)], Options::default(), Engine::CraneliftJit);
    assert_eq!(trapped.error, Some(Error::Runtime(Fault::ExplicitTrap)));
}

#[test]
fn managed_controls_fuel_depth_cancel_and_deadline_enforced() {
    let program = build_program(
        r#"
        fn spin(n: u64) -> u64 {
            i: u64 = 0;
            acc: u64 = 0;
            while i < n {
                acc += i;
                i += 1;
            }
            return acc;
        }
        fn recurse(n: u64) -> u64 {
            if n == 0 -> begin return 0; end end
            return 1 + recurse(n - 1);
        }
        "#,
    );

    // 1. Strict fuel limit
    let fuel_out = program.run_with_engine(
        "spin",
        &[Value::U64(100_000)],
        Options { fuel: 50, ..Options::default() },
        Engine::CraneliftJit,
    );
    assert_eq!(fuel_out.error, Some(Error::FuelExceeded));
    assert_eq!(fuel_out.stats.backend, "cranelift-jit");
    assert!(!fuel_out.stats.jit_unaccounted);

    // 2. Call depth limit
    let depth_out = program.run_with_engine(
        "recurse",
        &[Value::U64(20)],
        Options { max_depth: 5, ..Options::default() },
        Engine::CraneliftJit,
    );
    assert_eq!(depth_out.error, Some(Error::DepthExceeded));
    assert_eq!(depth_out.stats.max_depth, 5);

    // 3. Cancellation mid-loop
    let cancel = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&cancel);
    let handle = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(5));
        flag.store(true, Ordering::Release);
    });
    let cancel_out = program.run_with_engine(
        "spin",
        &[Value::U64(500_000_000)],
        Options {
            fuel: 50_000_000_000,
            cancel: Some(cancel),
            ..Options::default()
        },
        Engine::CraneliftJit,
    );
    handle.join().unwrap();
    assert_eq!(cancel_out.error, Some(Error::Cancelled));

    // 4. Deadline mid-loop
    let deadline_out = program.run_with_engine(
        "spin",
        &[Value::U64(500_000_000)],
        Options {
            fuel: 50_000_000_000,
            deadline: Some(Instant::now() + Duration::from_millis(10)),
            ..Options::default()
        },
        Engine::CraneliftJit,
    );
    assert_eq!(deadline_out.error, Some(Error::DeadlineExceeded));
}

#[test]
fn ineligible_function_falls_back_cleanly() {
    let program = build_program(
        r#"
        fn emit(x: u64) -> u64 {
            print_u64(x);
            return x;
        }
        "#,
    );
    let out = program.run_with_engine(
        "emit",
        &[Value::U64(42)],
        Options::default(),
        Engine::CraneliftJit,
    );
    assert_eq!(out.error, None);
    assert_eq!(out.reply, Some(Value::U64(42)));
    assert_eq!(out.output, b"42");
}

#[test]
fn narrow_integers_match_mir() {
    let program = build_program(
        r#"
        fn add_i8(a: i8, b: i8) -> i8 { return a + b; }
        fn sub_u8(a: u8, b: u8) -> u8 { return a - b; }
        fn mul_i16(a: i16, b: i16) -> i16 { return a * b; }
        fn div_i8(a: i8, b: i8) -> i8 { return a / b; }
        fn rem_i8(a: i8, b: i8) -> i8 { return a % b; }
        fn neg_i8(a: i8) -> i8 { return -a; }
        fn bnot_u8(a: u8) -> u8 { return bnot a; }
        fn shl_i8(a: i8, b: i8) -> i8 { return a bsl b; }
        fn shr_i8(a: i8, b: i8) -> i8 { return a bsr b; }
        fn shl_u16(a: u16, b: u16) -> u16 { return a bsl b; }
        fn add_u32(a: u32, b: u32) -> u32 { return a + b; }
        "#,
    );
    assert_matches_mir(&program, "add_i8", &[Value::I64(100), Value::I64(27)]);
    assert_matches_mir(&program, "add_i8", &[Value::I64(100), Value::I64(28)]);
    assert_matches_mir(&program, "sub_u8", &[Value::U64(5), Value::U64(5)]);
    assert_matches_mir(&program, "sub_u8", &[Value::U64(5), Value::U64(6)]);
    assert_matches_mir(&program, "mul_i16", &[Value::I64(200), Value::I64(160)]);
    assert_matches_mir(&program, "mul_i16", &[Value::I64(200), Value::I64(200)]);
    assert_matches_mir(&program, "div_i8", &[Value::I64(-128), Value::I64(-1)]);
    assert_matches_mir(&program, "rem_i8", &[Value::I64(-128), Value::I64(-1)]);
    assert_matches_mir(&program, "rem_i8", &[Value::I64(-17), Value::I64(5)]);
    assert_matches_mir(&program, "neg_i8", &[Value::I64(-128)]);
    assert_matches_mir(&program, "neg_i8", &[Value::I64(42)]);
    assert_matches_mir(&program, "bnot_u8", &[Value::U64(0x0F)]);
    assert_matches_mir(&program, "shl_i8", &[Value::I64(1), Value::I64(7)]);
    assert_matches_mir(&program, "shl_i8", &[Value::I64(1), Value::I64(8)]);
    assert_matches_mir(&program, "shr_i8", &[Value::I64(-64), Value::I64(2)]);
    assert_matches_mir(&program, "shl_u16", &[Value::U64(0x1234), Value::U64(4)]);
    assert_matches_mir(&program, "add_u32", &[Value::U64(u64::from(u32::MAX)), Value::U64(1)]);
}

#[test]
fn wide_integers_match_mir() {
    let program = build_program(
        r#"
        fn add_i128(a: i128, b: i128) -> i128 { return a + b; }
        fn mul_u128(a: u128, b: u128) -> u128 { return a * b; }
        fn div_i128(a: i128, b: i128) -> i128 { return a / b; }
        fn neg_i128(a: i128) -> i128 { return -a; }
        fn bits_u128(a: u128, b: u128) -> u128 { return ((a band b) bor (a bxor b)) bxor (bnot a); }
        fn shl_u128(a: u128, b: u128) -> u128 { return a bsl b; }
        fn lt_i128(a: i128, b: i128) -> bool { return a < b; }
        fn eq_u128(a: u128, b: u128) -> bool { return a == b; }
        "#,
    );
    let big_a: u128 = 1u128 << 80;
    let big_b: u128 = (1u128 << 40) + 7;
    assert_matches_mir(
        &program,
        "add_i128",
        &[Value::Wide(WideValue::I128(i128::MAX - 5)), Value::Wide(WideValue::I128(3))],
    );
    assert_matches_mir(
        &program,
        "add_i128",
        &[Value::Wide(WideValue::I128(i128::MAX)), Value::Wide(WideValue::I128(1))],
    );
    assert_matches_mir(
        &program,
        "mul_u128",
        &[Value::Wide(WideValue::U128(big_a)), Value::Wide(WideValue::U128(big_b))],
    );
    assert_matches_mir(
        &program,
        "mul_u128",
        &[Value::Wide(WideValue::U128(u128::MAX)), Value::Wide(WideValue::U128(2))],
    );
    assert_matches_mir(
        &program,
        "div_i128",
        &[Value::Wide(WideValue::I128(i128::MIN)), Value::Wide(WideValue::I128(-1))],
    );
    assert_matches_mir(
        &program,
        "neg_i128",
        &[Value::Wide(WideValue::I128(i128::MIN))],
    );
    assert_matches_mir(
        &program,
        "bits_u128",
        &[Value::Wide(WideValue::U128(big_a)), Value::Wide(WideValue::U128(big_b))],
    );
    assert_matches_mir(
        &program,
        "shl_u128",
        &[Value::Wide(WideValue::U128(1)), Value::Wide(WideValue::U128(127))],
    );
    assert_matches_mir(
        &program,
        "shl_u128",
        &[Value::Wide(WideValue::U128(1)), Value::Wide(WideValue::U128(128))],
    );
    assert_matches_mir(
        &program,
        "lt_i128",
        &[Value::Wide(WideValue::I128(-1)), Value::Wide(WideValue::I128(1))],
    );
    assert_matches_mir(
        &program,
        "eq_u128",
        &[Value::Wide(WideValue::U128(big_a)), Value::Wide(WideValue::U128(big_a))],
    );
}

#[test]
fn tiered_hot_call_and_fuel_promotion_works() {
    let program = build_program(
        r#"
        fn add_one(x: u64) -> u64 { return x + 1; }
        fn heavy_loop(n: u64) -> u64 {
            i: u64 = 0;
            acc: u64 = 0;
            while i < n {
                acc += i;
                i += 1;
            }
            return acc;
        }
        "#,
    );
    program.set_jit_promotion_threshold(4);
    assert!(!program.is_jit_compiled());

    // Calls 1..=3 stay on Tier 0 with zero JIT compilation.
    for i in 1..4u64 {
        let out = program.run_tiered("add_one", &[Value::U64(i)], Options::default());
        assert_eq!(out.error, None);
        assert_eq!(out.reply, Some(Value::U64(i + 1)));
        assert_eq!(out.stats.backend, "bytecode-stack");
        assert!(!program.is_jit_compiled(), "JIT compiled prematurely on call {i}");
    }

    // Call 4 hits threshold -> compiles and promotes to Tier 1 cranelift-jit.
    let promoted = program.run_tiered("add_one", &[Value::U64(4)], Options::default());
    assert_eq!(promoted.error, None);
    assert_eq!(promoted.reply, Some(Value::U64(5)));
    assert_eq!(promoted.stats.backend, "cranelift-jit");
    assert!(!promoted.stats.jit_unaccounted);
    assert!(program.is_jit_compiled());

    // Heavy loop promotes on call 2 via accumulated fuel even with high call threshold.
    let program2 = build_program(
        r#"
        fn heavy_loop(n: u64) -> u64 {
            i: u64 = 0;
            acc: u64 = 0;
            while i < n {
                acc += i;
                i += 1;
            }
            return acc;
        }
        "#,
    );
    program2.set_jit_promotion_threshold(64);
    let first = program2.run_tiered("heavy_loop", &[Value::U64(25_000)], Options::default());
    assert_eq!(first.stats.backend, "bytecode-stack");
    assert!(!program2.is_jit_compiled());

    let second = program2.run_tiered("heavy_loop", &[Value::U64(25_000)], Options::default());
    assert_eq!(second.reply, first.reply);
    assert_eq!(second.stats.backend, "cranelift-jit");
    assert!(program2.is_jit_compiled());

    // Threshold 0 disables promotion entirely.
    let program3 = build_program("fn inc(x: u64) -> u64 { return x + 1; }");
    program3.set_jit_promotion_threshold(0);
    for _ in 0..10 {
        let out = program3.run_tiered("inc", &[Value::U64(1)], Options::default());
        assert_eq!(out.stats.backend, "bytecode-stack");
    }
    assert!(!program3.is_jit_compiled());
}

#[test]
fn binary_operations_and_bitmix_match_mir() {
    let program = build_program(
        r#"
        fn mix(total: u64, value: u64) -> u64 {
            return (total * 33 + value) % 1000000007;
        }
        fn bitmix_sample(n: u64, seed: u64) -> u64 {
            h: u64 = 2166136261;
            data: Binary = <<>>;
            i: u64 = 0;
            while i < n {
                v = (i * 2654435761 + seed * 40503) % 65536;
                binary_push(data, v bsr 8);
                binary_push(data, v band 255);
                h = (h bxor v) * 16777619;
                h = h band 4294967295;
                h = (h bsl 7) bor (h bsr 25);
                h = h band 4294967295;
                i += 1;
            }
            total: u64 = mix(len(data), h);
            i = 0;
            while i < len(data) {
                total = mix(total, data[i] * 31 + (total bsr 3));
                i += 1;
            }
            return total;
        }
        fn oob_read() -> u64 {
            data: Binary = <<>>;
            binary_push(data, 7);
            return data[1];
        }
        fn bad_byte() -> u64 {
            data: Binary = <<>>;
            binary_push(data, 256);
            return len(data);
        }
        "#,
    );
    assert_matches_mir(&program, "bitmix_sample", &[Value::U64(256), Value::U64(37)]);
    let oob = program.run_with_engine("oob_read", &[], Options::default(), Engine::CraneliftJit);
    assert!(matches!(oob.error, Some(Error::InvalidValue(_))));
    let bad = program.run_with_engine("bad_byte", &[], Options::default(), Engine::CraneliftJit);
    assert!(matches!(bad.error, Some(Error::InvalidValue(_))));
}

#[test]
fn vec_scalar_and_struct_operations_match_mir() {
    let program = build_program(
        r#"
        struct Row { x: u64, y: u64, enabled: bool }
        fn sort_and_update(n: u64, seed: u64) -> u64 {
            v: Vec<u64> = vec_new();
            i: u64 = 0;
            while i < n {
                val = (i * 73 + seed) % 97;
                pos = len(v);
                while pos > 0 andalso v[pos - 1] > val { pos -= 1; }
                vec_insert(v, pos, val);
                i += 1;
            }
            v[0] = v[0] + 10;
            total: u64 = 0;
            for x in v { total = total * 33 + x; }
            return total;
        }
        fn vec_of_records(n: u64) -> u64 {
            rows: Vec<Row> = vec_new();
            i: u64 = 0;
            while i < n {
                vec_push(rows, Row { x: i * 3, y: i + 1, enabled: i % 2 == 0 });
                i += 1;
            }
            total: u64 = 0;
            for r in rows {
                if r.enabled -> begin total += r.x + r.y; end; _ -> begin total += r.y; end end
            }
            return total;
        }
        fn vec_oob() -> u64 {
            v: Vec<u64> = vec_new();
            vec_push(v, 1);
            return v[2];
        }
        "#,
    );
    assert_matches_mir(&program, "sort_and_update", &[Value::U64(32), Value::U64(11)]);
    assert_matches_mir(&program, "vec_of_records", &[Value::U64(50)]);
    let oob = program.run_with_engine("vec_oob", &[], Options::default(), Engine::CraneliftJit);
    assert!(matches!(oob.error, Some(Error::InvalidValue(_))));
}

#[test]
fn atom_array_slice_and_full_vec_methods_match_mir() {
    let program = build_program(
        r#"
        fn check_atom(a: atom) -> u64 {
            if a == 'ok' -> begin return 1; end;
               a != 'err' -> begin return 2; end;
               _ -> begin return 3; end end
        }
        fn vec_methods_demo() -> u64 {
            arr: [u64; 4] = [10, 20, 30, 40];
            v: Vec<u64> = vec_from(arr);
            vec_reserve(v, 8);
            vec_swap(v, 0, 3);
            vec_reverse(v);
            removed = vec_remove(v, 1);
            last = case vec_pop(v) of Some(x) -> x; None -> 0 end;
            arr2: [u64; 2] = [100, 200];
            extra: Vec<u64> = vec_from(arr2);
            vec_extend(v, extra);
            vec_truncate(v, 3);
            sub = v[1..3];
            total: u64 = removed + last + len(sub) + sub[0] + sub[1];
            vec_clear(v);
            return total + len(v);
        }
        "#,
    );
    assert_matches_mir(&program, "check_atom", &[Value::Atom("ok".into())]);
    assert_matches_mir(&program, "check_atom", &[Value::Atom("err".into())]);
    assert_matches_mir(&program, "check_atom", &[Value::Atom("other".into())]);
    assert_matches_mir(&program, "vec_methods_demo", &[]);
}

#[test]
fn map_scalar_and_struct_operations_match_mir() {
    let program = build_program(
        r#"
        struct Pair { a: u64, b: u64 }
        fn map_demo(n: u64, seed: u64) -> u64 {
            m: Map<u64, u64> = #{};
            i: u64 = 0;
            while i < n {
                map_put(m, i, i * 3 + seed);
                i += 1;
            }
            removed = case map_remove(m, 2) of Some(v) -> v; None -> 0 end;
            got = case map_get(m, 3) of Some(v) -> v; None -> 0 end;
            miss = case map_get(m, 2) of Some(v) -> v; None -> 99 end;
            return len(m) + removed + got + miss;
        }
        fn map_struct_demo() -> u64 {
            m: Map<atom, Pair> = #{};
            map_put(m, 'k1', Pair { a: 10, b: 20 });
            return case map_get(m, 'k1') of
                Some(p) -> p.a + p.b;
                None -> 0
            end;
        }
        "#,
    );
    assert_matches_mir(&program, "map_demo", &[Value::U64(16), Value::U64(7)]);
    assert_matches_mir(&program, "map_struct_demo", &[]);
}

#[test]
fn string_operations_match_mir() {
    let program = build_program(
        r#"
        fn text_demo(n: u64) -> u64 {
            text: String = "";
            i: u64 = 0;
            while i < n {
                if i % 3 == 0 -> begin text = str_concat(text, "xyz:tag!"); end;
                   _ -> begin text = str_concat(text, "abc|def,"); end end
                i += 1;
            }
            at: u64 = case str_find(text, "tag!") of Some(idx) -> idx + 1; None -> 0 end;
            has: bool = str_contains(text, "xyz");
            sw: bool = str_starts_with(text, "xyz");
            ew: bool = str_ends_with(text, ",");
            sub: String = str_slice(text, 0, 7);
            str_replace_range(sub, 3, 4, "-");
            str_truncate(sub, 5);
            bonus: u64 = if has andalso sw -> 10; _ -> 0 end;
            bonus2: u64 = if ew andalso sub == "xyz-t" andalso sub != "nope" -> 5; _ -> 0 end;
            return len(text) + at + bonus + bonus2;
        }
        "#,
    );
    assert_matches_mir(&program, "text_demo", &[Value::U64(8)]);
}

#[test]
fn print_builtins_and_entry_collection_codecs_match_mir() {
    let program = build_program(
        r#"
        fn greet(name: String) -> String {
            print("hi:");
            print(name);
            return str_concat("hello ", name);
        }
        fn double_vec(v: Vec<u64>) -> Vec<u64> {
            out: Vec<u64> = vec_new();
            for x in v { vec_push(out, x * 2); }
            return out;
        }
        fn print_and_trap(x: u64) -> u64 {
            print_u64(x);
            assert(false);
            return x;
        }
        "#,
    );
    assert!(program.supports_cranelift_jit("greet"));
    let mir = program.run_with_engine("greet", &[Value::Text("ucell".into())], Options::default(), Engine::Mir);
    let jit = program.run_with_engine("greet", &[Value::Text("ucell".into())], Options::default(), Engine::CraneliftJit);
    assert_eq!(jit.stats.backend, "cranelift-jit");
    assert_eq!(jit.reply, mir.reply);
    assert_eq!(jit.output, mir.output);
    assert_eq!(jit.output, b"hi:ucell");

    let v_arg = Value::Vector {
        elements: vec![Value::U64(3), Value::U64(5), Value::U64(7)],
        capacity: 3,
    };
    assert_matches_mir(&program, "double_vec", &[v_arg]);

    // Output before fault is preserved.
    let trapped = program.run_with_engine(
        "print_and_trap",
        &[Value::U64(99)],
        Options::default(),
        Engine::CraneliftJit,
    );
    assert_eq!(trapped.error, Some(Error::Runtime(Fault::ExplicitTrap)));
    assert_eq!(trapped.output, b"99");

    // max_output_bytes limit enforced.
    let over = program.run_with_engine(
        "greet",
        &[Value::Text("ucell".into())],
        Options { max_output_bytes: 4, ..Options::default() },
        Engine::CraneliftJit,
    );
    assert_eq!(over.error, Some(Error::OutputExceeded));
    assert_eq!(over.output, b"hi:");
}

#[test]
fn heap_and_owned_recursion_match_mir_without_exposing_carriers() {
    let program = build_program(
        r#"
        struct Node { value: u64, next: Heap<Chain> }
        enum Chain { End, Link(Node) }
        fn chain_build(n: u64) -> Result<Chain, String> {
            if n == 0 -> begin return Ok(Chain::End); end end
            tail: Chain = chain_build(n - 1)?;
            saved: Heap<Chain> = heap_new(tail)?;
            return Ok(Chain::Link(Node { value: n * 3, next: saved }));
        }
        fn chain_sum(c: Chain) -> Result<u64, String> {
            case c of
                Chain::End -> Ok(0);
                Chain::Link(node) -> begin
                    tail: Chain = heap_unbox(node.next)?;
                    rest: u64 = chain_sum(tail)?;
                    return Ok(node.value + rest);
                end
            end
        }
        fn run_heap(n: u64) -> u64 {
            c = case chain_build(n) of Ok(v) -> v; Err(_) -> Chain::End end;
            return case chain_sum(c) of Ok(s) -> s; Err(_) -> 0 end;
        }

        struct ONode { value: u64, next: Owned<OChain> }
        enum OChain { End, Link(ONode) }
        fn ochain_build(n: u64) -> Result<OChain, String> {
            if n == 0 -> begin return Ok(OChain::End); end end
            tail: OChain = ochain_build(n - 1)?;
            saved: Owned<OChain> = own_new(tail)?;
            return Ok(OChain::Link(ONode { value: n * 5, next: saved }));
        }
        fn ochain_sum(c: OChain) -> Result<u64, String> {
            case c of
                OChain::End -> Ok(0);
                OChain::Link(node) -> begin
                    tail: OChain = own_unbox(node.next)?;
                    rest: u64 = ochain_sum(tail)?;
                    return Ok(node.value + rest);
                end
            end
        }
        fn run_owned(n: u64) -> u64 {
            c = case ochain_build(n) of Ok(v) -> v; Err(_) -> OChain::End end;
            return case ochain_sum(c) of Ok(s) -> s; Err(_) -> 0 end;
        }
        "#,
    );
    // Carrier-exposing helpers must NOT be published as external JIT entries (C6/C7/C8).
    assert!(!program.supports_cranelift_jit("chain_build"));
    assert!(!program.supports_cranelift_jit("chain_sum"));
    assert!(!program.supports_cranelift_jit("ochain_build"));
    assert!(!program.supports_cranelift_jit("ochain_sum"));
    // Closed scalar entries calling those helpers run on Cranelift JIT and match MIR.
    assert_matches_mir(&program, "run_heap", &[Value::U64(32)]);
    assert_matches_mir(&program, "run_owned", &[Value::U64(32)]);
}

#[test]
fn owned_async_executable_promotes_hot_segments_and_preserves_fault_output() {
    use ucell_code_lifetime::CodeImage;
    use crate::owned_async::{Executable, Frame, Options as AsyncOptions, Poll};

    let ast = ucellc_parser::parse(
        r#"
        async fn compute(n: u64) -> u64 {
            i: u64 = 0;
            acc: u64 = 0;
            while i < n {
                acc += i;
                i += 1;
            }
            if n == 0 -> begin
                print("zero");
                assert(false);
            end end
            return acc;
        }
        "#,
    )
    .expect("parse async");
    let program = Arc::new(
        ucellc_async_mir::owned::lower_program(&ast, "compute").expect("lower owned async"),
    );
    let executable = Executable::prepare(program).expect("prepare executable");
    executable.set_jit_promotion_threshold(3);
    let image = Arc::new(CodeImage::new(1, [7; 32], 1, ()));

    assert!(!executable.is_jit_compiled("compute"));
    let expected = Value::U64(45);

    // Calls 1..=2 run on Tier 0 with zero JIT compilation.
    for _ in 0..2 {
        let mut frame = Frame::with_executable(
            Arc::clone(&image),
            Arc::clone(&executable),
            &[Value::U64(10)],
            AsyncOptions::default(),
        )
        .expect("frame");
        let poll = frame.poll(4096);
        assert_eq!(poll, Poll::Complete(Some(expected.clone())));
        assert!(!executable.is_jit_compiled("compute"));
    }

    // Call 3 reaches threshold -> promotes segment to Cranelift JIT.
    let mut promoted = Frame::with_executable(
        Arc::clone(&image),
        Arc::clone(&executable),
        &[Value::U64(10)],
        AsyncOptions::default(),
    )
    .expect("frame");
    assert_eq!(promoted.poll(4096), Poll::Complete(Some(expected)));
    assert_eq!(promoted.statistics().backend, "cranelift-jit");
    assert!(executable.is_jit_compiled("compute"));

    // Fault on JIT path preserves pre-fault output and fails cleanly.
    let mut failing = Frame::with_executable(
        Arc::clone(&image),
        Arc::clone(&executable),
        &[Value::U64(0)],
        AsyncOptions::default(),
    )
    .expect("frame");
    assert!(matches!(
        failing.poll(4096),
        Poll::Failed(crate::owned_async::Error::Machine(Fault::ExplicitTrap))
    ));
    assert_eq!(failing.output(), b"zero");
}

#[test]
#[ignore]
fn bench_owned_async_tier0_vs_tier1_throughput() {
    use ucell_code_lifetime::CodeImage;
    use crate::owned_async::{Executable, Frame, Options as AsyncOptions, Poll};

    let ast = ucellc_parser::parse(
        r#"
        async fn handler(n: u64, seed: u64) -> u64 {
            i: u64 = 0;
            acc: u64 = seed;
            while i < n {
                acc = (acc * 33 + (i % 19)) % 1000000007;
                i += 1;
            }
            return acc;
        }
        "#,
    )
    .expect("parse");
    let program = Arc::new(ucellc_async_mir::owned::lower_program(&ast, "handler").expect("lower"));
    let image = Arc::new(CodeImage::new(1, [9; 32], 1, ()));
    let calls = 2000u64;
    let n = 512u64;

    let run_bench = |threshold: u64| -> (f64, f64, u64) {
        let exe = Executable::prepare(Arc::clone(&program)).expect("prepare");
        exe.set_jit_promotion_threshold(threshold);
        // Warmup 100 calls
        for i in 0..100u64 {
            let mut f = Frame::with_executable(
                Arc::clone(&image),
                Arc::clone(&exe),
                &[Value::U64(n), Value::U64(i)],
                AsyncOptions::default(),
            )
            .unwrap();
            assert!(matches!(f.poll(16384), Poll::Complete(Some(Value::U64(_)))));
        }
        let mut digest = 0u64;
        let start = Instant::now();
        for i in 0..calls {
            let mut f = Frame::with_executable(
                Arc::clone(&image),
                Arc::clone(&exe),
                &[Value::U64(n), Value::U64(i % 23)],
                AsyncOptions::default(),
            )
            .unwrap();
            let Poll::Complete(Some(Value::U64(v))) = f.poll(16384) else {
                panic!("expected complete");
            };
            digest = (digest * 33 + v) % 1_000_000_007;
        }
        let secs = start.elapsed().as_secs_f64();
        (calls as f64 / secs, (secs * 1e6) / calls as f64, digest)
    };

    let (t0_rps, t0_us, t0_d) = run_bench(0);
    let (t1_rps, t1_us, t1_d) = run_bench(64);
    assert_eq!(t0_d, t1_d);
    println!(
        "owned_async handler(n={n}, calls={calls}): Tier0={t0_rps:.0} req/s ({t0_us:.2} us/req) vs Tier1={t1_rps:.0} req/s ({t1_us:.2} us/req) -> {:.2}x",
        t1_rps / t0_rps
    );
}

#[test]
fn m1_m2_erlang_syntax_matches_mir_and_cranelift_jit() {
    let program = build_program(
        r#"
        module demo.
        export [calc/1, greet/1, strict_checks/1, or_and_at_patterns/3].

        struct Pair { x: i64, y: i64 }

        calc(n: i64): i64 ->
            arr: [i64; 4] = [7; 4],
            sum = 0,
            for i in 0..n begin
                if i == 2 -> continue; end
                sum += i;
            end,
            inc = 0,
            for j in 1..=3 begin
                inc += j;
            end,
            x = arr[0] + sum,
            y = inc,
            p = Pair { x, y },
            v: Vec<i64> = vec:new(),
            vec:push(v, p.x),
            vec:push(v, p.y),
            picked = ?CASE(p.x > 0, v[0] + v[1], 0),
            opt: Option<i64> = Some(5),
            bonus = ?CASE(opt, Some(val), val, _, 0),
            ok = ?IF(n > 0, picked > 0),
            ?CASE(ok, picked + bonus, 0).

        greet(name: String): String ->
            "hi ${name}!".

        strict_checks(n: i64): bool ->
            same = n =:= 42,
            diff_type_eq = n =:= "42",
            diff_type_ne = n =/= "42",
            same andalso (not diff_type_eq) andalso diff_type_ne.

        or_and_at_patterns(tag: atom, x: i64, y: i64): i64 ->
            code = case tag of
                'init' | 'pending' | 'timeout' -> 10;
                'ok' -> 1;
                _ -> 0
            end,
            whole = case Pair { x, y } of
                p @ Pair { x: px, .. } when px > 0 -> p.x + p.y;
                _ -> 0
            end,
            code + whole.
        "#,
    );
    assert_matches_mir(&program, "calc", &[Value::I64(5)]);
    assert_matches_mir(&program, "greet", &[Value::Text("ucell".into())]);
    assert_matches_mir(&program, "strict_checks", &[Value::I64(42)]);
    assert_matches_mir(&program, "strict_checks", &[Value::I64(7)]);
    assert_matches_mir(&program, "or_and_at_patterns", &[Value::Atom("pending".into()), Value::I64(20), Value::I64(12)]);
    assert_matches_mir(&program, "or_and_at_patterns", &[Value::Atom("ok".into()), Value::I64(-1), Value::I64(5)]);
}

#[test]
fn containers_holding_term_hit_cranelift_jit_and_match_mir() {
    let program = build_program(
        r#"
        enum Term {
            Nil,
            Bool(bool),
            Int(i64),
            Str(String),
            List(Vec<Heap<Term>>),
            Map(Map<atom, Heap<Term>>)
        }
        struct Boxed { label: String, item: Term }

        exercise_term(n: i64): Result<i64, String> ->
            // Tuple holding Term
            pair: {String, Term} = {"ok", Term::Int(n)},
            {_, first_term} = pair,
            // Struct holding Term
            b = Boxed { label: "cfg", item: Term::Int(n + 1) },
            // Vec<Heap<Term>> (List)
            xs: Vec<Heap<Term>> = vec:new(),
            h1: Heap<Term> = heap_new(first_term)?,
            h2: Heap<Term> = heap_new(b.item)?,
            vec:push(xs, h1),
            vec:push(xs, h2),
            // Map<atom, Heap<Term>>
            m: Map<atom, Heap<Term>> = map:new(),
            hl: Heap<Term> = heap_new(Term::List(xs))?,
            map:put(m, 'list', hl),
            got: Term = case map:get(m, 'list') of
                Some(h) -> heap_unbox(clone(h))?;
                None -> Term::Nil
            end,
            case got of
                Term::List(elems) ->
                    t0: Term = heap_unbox(clone(elems[0]))?,
                    t1: Term = heap_unbox(clone(elems[1]))?,
                    v0 = case t0 of Term::Int(x) -> x; _ -> 0 end,
                    v1 = case t1 of Term::Int(x) -> x; _ -> 0 end,
                    Ok(v0 + v1);
                _ -> Err("bad")
            end.
        "#,
    );
    let r0 = program.run_with_engine("exercise_term", &[Value::I64(20)], Options::default(), Engine::Mir);
    let r1 = program.run_with_engine("exercise_term", &[Value::I64(20)], Options::default(), Engine::CraneliftJit);
    assert!(r0.error.is_none(), "mir err: {:?}", r0.error);
    assert!(r1.error.is_none(), "jit err: {:?}", r1.error);
    assert_eq!(r0.reply, r1.reply);
    assert_eq!(r1.stats.backend, "cranelift-jit");
}

#[test]
fn composite_and_nested_clone_isolation_matches_mir() {
    let program = build_program(
        r#"
        struct Queue { inbox: Vec<u64>, outbox: Vec<u64> }
        enum Term {
            Nil,
            Int(i64),
            Map(Map<atom, Heap<Term>>)
        }

        queue_clone_isolation(): {u64, u64} ->
            inb: Vec<u64> = vec_new(),
            vec_push(inb, 10),
            outb: Vec<u64> = vec_new(),
            q1 = Queue { inbox: inb, outbox: outb },
            q2 = clone(q1),
            in2 = q2.inbox,
            vec_push(in2, 20),
            q2_updated = Queue { inbox: in2, outbox: q2.outbox },
            {len(q1.inbox), len(q2_updated.inbox)}.

        term_map_clone_isolation(): Result<{i64, i64}, String> ->
            m: Map<atom, Heap<Term>> = map_new(),
            v9: Heap<Term> = heap_new(Term::Int(9))?,
            map_put(m, 'k', v9),
            t1 = Term::Map(m),
            t2 = clone(t1),
            t2_updated = case t2 of
                Term::Map(m2) ->
                    v4: Heap<Term> = heap_new(Term::Int(4))?,
                    map_put(m2, 'k', v4),
                    Term::Map(m2);
                _ -> Term::Nil
            end,
            orig = case t1 of
                Term::Map(m1) ->
                    case map_get(m1, 'k') of
                        Some(h) ->
                            unpacked: Term = heap_unbox(clone(h))?,
                            case unpacked of Term::Int(x) -> x; _ -> -1 end;
                        None -> -2
                    end;
                _ -> -3
            end,
            copy = case t2_updated of
                Term::Map(m2) ->
                    case map_get(m2, 'k') of
                        Some(h) ->
                            unpacked: Term = heap_unbox(clone(h))?,
                            case unpacked of Term::Int(x) -> x; _ -> -1 end;
                        None -> -2
                    end;
                _ -> -3
            end,
            Ok({orig, copy}).

        nested_vec_clone_isolation(): {u64, u64} ->
            inner: Vec<u64> = vec_new(),
            vec_push(inner, 1),
            outer1: Vec<Vec<u64>> = vec_new(),
            vec_push(outer1, inner),
            outer2 = clone(outer1),
            sub = outer2[0],
            vec_push(sub, 2),
            outer2[0] = sub,
            {len(outer1[0]), len(outer2[0])}.

        heap_unpack_isolation(): Result<{i64, i64}, String> ->
            m: Map<atom, Heap<Term>> = map_new(),
            v9: Heap<Term> = heap_new(Term::Int(9))?,
            map_put(m, 'k', v9),
            boxed: Heap<Term> = heap_new(Term::Map(m))?,
            u1: Term = heap_unbox(clone(boxed))?,
            mutated = case u1 of
                Term::Map(m1) ->
                    v4: Heap<Term> = heap_new(Term::Int(4))?,
                    map_put(m1, 'k', v4),
                    Term::Map(m1);
                _ -> Term::Nil
            end,
            u2: Term = heap_unbox(boxed)?,
            first = case mutated of
                Term::Map(mm) ->
                    case map_get(mm, 'k') of
                        Some(h) ->
                            t: Term = heap_unbox(clone(h))?,
                            case t of Term::Int(x) -> x; _ -> -1 end;
                        None -> -2
                    end;
                _ -> -3
            end,
            second = case u2 of
                Term::Map(mm) ->
                    case map_get(mm, 'k') of
                        Some(h) ->
                            t: Term = heap_unbox(clone(h))?,
                            case t of Term::Int(x) -> x; _ -> -1 end;
                        None -> -2
                    end;
                _ -> -3
            end,
            Ok({first, second}).
        "#,
    );
    assert_matches_mir(&program, "queue_clone_isolation", &[]);
    assert_matches_mir(&program, "term_map_clone_isolation", &[]);
    assert_matches_mir(&program, "nested_vec_clone_isolation", &[]);
    assert_matches_mir(&program, "heap_unpack_isolation", &[]);
}

#[test]
fn map_insertion_order_preserved_across_jit_boundary() {
    let program = build_program(
        r#"
        struct Pair { a: u64, b: u64 }

        scalar_map_order(): Map<u64, u64> ->
            m: Map<u64, u64> = map:new(),
            map:put(m, 8, 80),
            map:put(m, 5, 50),
            map:put(m, 4, 40),
            map:put(m, 2, 20),
            m.

        scalar_map_update_and_remove(): Map<u64, u64> ->
            m: Map<u64, u64> = map:new(),
            map:put(m, 8, 80),
            map:put(m, 5, 50),
            map:put(m, 4, 40),
            map:put(m, 2, 20),
            map:put(m, 5, 55),
            _ = map:remove(m, 4),
            map:put(m, 9, 90),
            m.

        multi_map_order(): Map<u64, Pair> ->
            m: Map<u64, Pair> = map:new(),
            map:put(m, 8, Pair { a: 8, b: 80 }),
            map:put(m, 5, Pair { a: 5, b: 50 }),
            map:put(m, 4, Pair { a: 4, b: 40 }),
            map:put(m, 2, Pair { a: 2, b: 20 }),
            m.
        "#,
    );
    assert_matches_mir(&program, "scalar_map_order", &[]);
    assert_matches_mir(&program, "scalar_map_update_and_remove", &[]);
    assert_matches_mir(&program, "multi_map_order", &[]);
}

#[test]
fn vec_logical_capacity_matches_mir() {
    let program = build_program(
        r#"
        struct Pair { a: u64, b: u64 }

        reserved_clone_cap(): {u64, u64} ->
            v: Vec<u64> = vec_new(),
            vec_reserve(v, 32),
            vec_push(v, 7),
            v2 = clone(v),
            {vec_capacity(v), vec_capacity(v2)}.

        multi_slot_first_push_cap(): {u64, u64, u64} ->
            v: Vec<Pair> = vec_new(),
            vec_push(v, Pair { a: 1, b: 2 }),
            c1 = vec_capacity(v),
            vec_clear(v),
            c2 = vec_capacity(v),
            vec_reserve(v, 10),
            c3 = vec_capacity(v),
            {c1, c2, c3}.
        "#,
    );
    assert_matches_mir(&program, "reserved_clone_cap", &[]);
    assert_matches_mir(&program, "multi_slot_first_push_cap", &[]);
}

#[test]
#[ignore]
fn bench_std_term_vs_typed_map() {
    use std::time::Instant;
    let program = build_program(
        r#"
        enum Val { Int(i64), Str(String), Flag(bool) }
        enum Term {
            Nil,
            Bool(bool),
            Int(i64),
            Str(String),
            List(Vec<Heap<Term>>),
            Map(Map<atom, Heap<Term>>)
        }

        typed_map_loop(n: i64): i64 ->
            m: Map<atom, i64> = map:new(),
            map:put(m, 'a', 1),
            map:put(m, 'b', 2),
            sum = 0,
            for i in 0..n begin
                map:put(m, 'x', i);
                sum += map:get(m, 'x') ?? 0;
            end,
            sum.

        flat_enum_map_loop(n: i64): i64 ->
            m: Map<atom, Val> = map:new(),
            map:put(m, 'a', Val::Int(1)),
            map:put(m, 'b', Val::Str("hi")),
            sum = 0,
            for i in 0..n begin
                map:put(m, 'x', Val::Int(i));
                sum += case map:get(m, 'x') of
                    Some(Val::Int(v)) -> v;
                    _ -> 0
                end;
            end,
            sum.

        term_map_loop(n: i64): Result<i64, String> ->
            m: Map<atom, Heap<Term>> = map:new(),
            b1: Heap<Term> = heap_new(Term::Int(1))?,
            b2: Heap<Term> = heap_new(Term::Str("hi"))?,
            map:put(m, 'a', b1),
            map:put(m, 'b', b2),
            sum = 0,
            for i in 0..n begin
                bx: Heap<Term> = heap_new(Term::Int(i))?;
                map:put(m, 'x', bx);
                sum += case map:get(m, 'x') of
                    Some(h) ->
                        t: Term = heap_unbox(clone(h))?,
                        case t of
                            Term::Int(v) -> v;
                            _ -> 0
                        end;
                    None -> 0
                end;
            end,
            Ok(sum).
        "#,
    );

    let n = 256i64;
    let iters = 400usize;
    let opts = Options::default();
    for entry in ["typed_map_loop", "flat_enum_map_loop", "term_map_loop"] {
        // Warmup & verify both engines produce identical results.
        let r0 = program.run_with_engine(entry, &[Value::I64(n)], opts.clone(), Engine::Mir);
        let r1 = program.run_with_engine(entry, &[Value::I64(n)], opts.clone(), Engine::CraneliftJit);
        assert!(r0.error.is_none(), "mir error on {entry}: {:?}", r0.error);
        assert!(r1.error.is_none(), "jit error on {entry}: {:?}", r1.error);
        assert_eq!(r0.reply, r1.reply, "mismatch on {entry}");

        let t0_start = Instant::now();
        for _ in 0..iters {
            let _ = program.run_with_engine(entry, &[Value::I64(n)], opts.clone(), Engine::Mir);
        }
        let t0_us = t0_start.elapsed().as_secs_f64() * 1e6 / iters as f64;

        let t1_start = Instant::now();
        for _ in 0..iters {
            let _ = program.run_with_engine(entry, &[Value::I64(n)], opts.clone(), Engine::CraneliftJit);
        }
        let t1_us = t1_start.elapsed().as_secs_f64() * 1e6 / iters as f64;

        println!(
            "{entry} (n={n}, iters={iters}): Tier0({})={t0_us:.2} us | Tier1({})={t1_us:.2} us | speedup={:.2}x | fuel={}",
            r0.stats.backend,
            r1.stats.backend,
            t0_us / t1_us,
            r1.stats.fuel_used,
        );
    }
}
