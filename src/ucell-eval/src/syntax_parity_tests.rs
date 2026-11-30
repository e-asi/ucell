//! Multi-backend syntax parity matrix (LC-00 / LC-01):
//! Verifies that fixed syntax forms produce identical results across
//! Sync MIR Interpreter, Bytecode VM, Cranelift JIT, and Resident/Async Actor.
use super::*;
use std::time::{Duration, Instant};
use ucell_nested_vm::eval::{Engine, Options as VmOptions, Program as VmProgram};
use ucellc_mir::sum_layout::Value as V;

fn run_sync_engines(source: &str) -> (Outcome, Outcome, Outcome) {
    let ast = ucellc_parser::parse(source).expect("parse");
    let ast = prepare_native_program(ast).expect("prepare");
    let mir = ucellc_mir::nested::lower(&ast).expect("lower nested mir");
    let vm = VmProgram::new(mir).expect("vm program");
    let interp = vm.run_with_engine("main", &[], VmOptions::default(), Engine::Mir);
    assert_eq!(interp.error, None, "interpreter error: {interp:?}");
    let bytecode = vm.run_with_engine("main", &[], VmOptions::default(), Engine::Bytecode);
    assert_eq!(bytecode.error, None, "bytecode error: {bytecode:?}");
    let jit = evaluate(source, Mode::Program, Options::default()).expect("cranelift jit");
    assert_eq!(jit.outcome.error, None, "jit error: {:?}", jit.outcome);
    assert_eq!(jit.outcome.stats.backend, "cranelift-jit");
    (interp, bytecode, jit.outcome)
}

#[test]
fn range_for_evaluates_start_before_end_across_backends() {
    let source = r#"
fn start_bound(): i64 -> print("S"), 1.
fn end_bound(): i64 -> print("E"), 4.
fn main(): i64 ->
    total = 0,
    for i in start_bound()..end_bound() {
        total = total + i
    },
    total.
"#;
    let (interp, bytecode, jit) = run_sync_engines(source);
    assert_eq!(interp.reply, Some(V::I64(6)));
    assert_eq!(interp.output, b"SE");
    assert_eq!(bytecode.reply, interp.reply);
    assert_eq!(bytecode.output, interp.output);
    assert_eq!(jit.reply, interp.reply);
    assert_eq!(jit.output, interp.output);

    // Inclusive range parity too
    let inc_source = r#"
fn start_bound(): i64 -> print("A"), 1.
fn end_bound(): i64 -> print("B"), 3.
fn main(): i64 ->
    total = 0,
    for i in start_bound()..=end_bound() {
        total = total + i
    },
    total.
"#;
    let (i2, b2, j2) = run_sync_engines(inc_source);
    assert_eq!(i2.reply, Some(V::I64(6)));
    assert_eq!(i2.output, b"AB");
    assert_eq!(b2.reply, i2.reply);
    assert_eq!(b2.output, i2.output);
    assert_eq!(j2.reply, i2.reply);
    assert_eq!(j2.output, i2.output);

    // Resident/Async Actor parity
    let actor_source = r#"
fn start_bound(): i64 -> 1.
fn end_bound(): i64 -> 4.
actor RangeActor {
    state { total: i64 = 0 }
    on Run() -> i64 {
        for i in start_bound()..end_bound() {
            state.total += i;
        }
        return state.total;
    }
}
"#;
    let mut session = resident::Plan::compile(actor_source, "RangeActor", resident::Config::default())
        .expect("compile actor")
        .start()
        .expect("start actor");
    let res = session
        .request_values(1, vec![], Instant::now() + Duration::from_secs(5))
        .expect("request");
    assert_eq!(res.outcome.error, None);
    assert_eq!(res.outcome.reply, Some(V::I64(6)));
}

#[test]
fn string_interpolation_hex_and_unicode_escapes_match_across_backends() {
    let source = r#"
fn main(): Option<String> ->
    name = "ucell",
    Some("\x41-${name}-\u{03BB}-\${raw}").
"#;
    let (interp, bytecode, jit) = run_sync_engines(source);
    let expected = Some(V::Some(Box::new(V::Text("A-ucell-λ-${raw}".into()))));
    assert_eq!(interp.reply, expected);
    assert_eq!(bytecode.reply, expected);
    assert_eq!(jit.reply, expected);
}

#[test]
fn multi_clause_late_return_type_and_per_clause_bindings_match_across_backends() {
    let source = r#"
classify(0) -> 100;
classify(a) : i64 -> a + 1.

fn main(): i64 -> classify(0) + classify(41).
"#;
    let (interp, bytecode, jit) = run_sync_engines(source);
    assert_eq!(interp.reply, Some(V::I64(142)));
    assert_eq!(bytecode.reply, Some(V::I64(142)));
    assert_eq!(jit.reply, Some(V::I64(142)));
}

#[test]
fn discarded_comprehension_omits_container_allocation_and_preserves_effects() {
    let source = r#"
fn emit(x: i64): i64 -> print_i64(x), x.
fn main(): i64 ->
    items = [1, 2, 3, 4],
    [emit(x) || x <- items, x % 2 == 0],
    #{x => emit(x + 10) || x <- items, x == 3},
    0.
"#;
    // Verify MIR contains ZERO VecNew / VecPush / MapNew / MapPut for discarded comprehensions
    let ast = ucellc_parser::parse(source).expect("parse");
    let ast = prepare_native_program(ast).expect("prepare");
    let mir = ucellc_mir::nested::lower(&ast).expect("lower");
    let main_fn = mir.iter().find(|f| f.name == "main").expect("main");
    let ops: Vec<_> = main_fn.blocks.iter().flat_map(|b| &b.operations).collect();
    assert!(
        !ops.iter().any(|op| matches!(
            op,
            ucellc_mir::nested::Op::VecNew { .. }
                | ucellc_mir::nested::Op::VecPush { .. }
                | ucellc_mir::nested::Op::MapNew { .. }
                | ucellc_mir::nested::Op::MapPut { .. }
        )),
        "discarded list/map comprehensions must not emit VecNew/VecPush/MapNew/MapPut"
    );

    let (interp, bytecode, jit) = run_sync_engines(source);
    assert_eq!(interp.reply, Some(V::I64(0)));
    assert_eq!(interp.output, b"2413");
    assert_eq!(bytecode.reply, interp.reply);
    assert_eq!(bytecode.output, interp.output);
    assert_eq!(jit.reply, interp.reply);
    assert_eq!(jit.output, interp.output);
}

#[test]
fn single_generator_list_comprehension_presizes_capacity_and_matches_backends() {
    let source = r#"
fn main(): i64 ->
    items: Vec<i64> = vec:new(),
    vec:push(items, 10),
    vec:push(items, 20),
    vec:push(items, 30),
    doubled: Vec<i64> = [x * 2 || x <- items],
    doubled[0] + doubled[1] + doubled[2].
"#;
    let ast = ucellc_parser::parse(source).expect("parse");
    let ast = prepare_native_program(ast).expect("prepare");
    let mir = ucellc_mir::nested::lower(&ast).expect("lower");
    let main_fn = mir.iter().find(|f| f.name == "main").expect("main");
    let len_dests: Vec<_> = main_fn
        .blocks
        .iter()
        .flat_map(|b| &b.operations)
        .filter_map(|op| match op {
            ucellc_mir::nested::Op::Len { dest, .. } => Some(*dest),
            _ => None,
        })
        .collect();
    let presized = main_fn
        .blocks
        .iter()
        .flat_map(|b| &b.operations)
        .any(|op| match op {
            ucellc_mir::nested::Op::VecNew { capacity, .. } => len_dests.contains(capacity),
            _ => false,
        });
    assert!(presized, "single-generator list comprehension from Vec should pre-size VecNew capacity from Op::Len");

    let (interp, bytecode, jit) = run_sync_engines(source);
    assert_eq!(interp.reply, Some(V::I64(120)));
    assert_eq!(bytecode.reply, Some(V::I64(120)));
    assert_eq!(jit.reply, Some(V::I64(120)));
}

#[test]
fn for_comprehension_with_mutated_captured_var_preserves_eager_semantics() {
    let source = r#"
fn main(): i64 ->
    items = [1, 2, 3],
    factor: i64 = 10,
    total: i64 = 0,
    for v in [x * factor || x <- items] {
        factor = factor + 100;
        total = total + v
    },
    total.
"#;
    // Eager comprehension uses factor=10 for all elements: 10 + 20 + 30 = 60.
    // Incorrect fusion would see factor=10, 110, 210 -> 860.
    let (interp, bytecode, jit) = run_sync_engines(source);
    assert_eq!(interp.reply, Some(V::I64(60)));
    assert_eq!(bytecode.reply, Some(V::I64(60)));
    assert_eq!(jit.reply, Some(V::I64(60)));
}

#[test]
fn len_and_for_comprehension_fusion_eliminate_intermediate_vec() {
    let source = r#"
fn main(): i64 ->
    items = [1, 2, 3, 4, 5, 6],
    count = len([x * 2 || x <- items, x % 2 == 0]),
    print_u64(count),
    total: i64 = 0,
    for v in [x * 10 || x <- items, x > 3] {
        total = total + v
    },
    total.
"#;
    // Verify MIR contains ZERO VecNew and ZERO VecPush (both len and for fused!)
    let ast = ucellc_parser::parse(source).expect("parse");
    let ast = prepare_native_program(ast).expect("prepare");
    let mir = ucellc_mir::nested::lower(&ast).expect("lower");
    let main_fn = mir.iter().find(|f| f.name == "main").expect("main");
    let ops: Vec<_> = main_fn.blocks.iter().flat_map(|b| &b.operations).collect();
    assert!(
        !ops.iter().any(|op| matches!(
            op,
            ucellc_mir::nested::Op::VecNew { .. } | ucellc_mir::nested::Op::VecPush { .. }
        )),
        "len([..]) and for v in [..] must fuse without emitting VecNew/VecPush"
    );

    // count = 3 (2,4,6) printed to stdout, total = 40 + 50 + 60 = 150
    let (interp, bytecode, jit) = run_sync_engines(source);
    assert_eq!(interp.reply, Some(V::I64(150)));
    assert_eq!(interp.output, b"3");
    assert_eq!(bytecode.reply, interp.reply);
    assert_eq!(bytecode.output, interp.output);
    assert_eq!(jit.reply, interp.reply);
    assert_eq!(jit.output, interp.output);
}
