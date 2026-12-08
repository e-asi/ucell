use cel_eval::{evaluate, Mode, Options};
use celc_mir::sum_layout::Value;

fn run_program(source: &str) -> (Option<Value>, String) {
    let execution = evaluate(source, Mode::Program, Options::default())
        .unwrap_or_else(|errors| panic!("compile/eval failed: {errors:?}"));
    assert_eq!(execution.outcome.error, None, "{:?}", execution.outcome);
    (
        execution.outcome.reply,
        String::from_utf8(execution.outcome.output).unwrap(),
    )
}

#[test]
fn p1_sparse_const_table_checks_empty_slot_before_hit() {
    let (reply, _) = run_program(
        r#"
        fn lookup(k: i64) -> i64 {
            return case k of
                1000 -> 1;
                2000 -> 2;
                3000 -> 3;
                4000 -> 4;
                5000 -> 5;
                6000 -> 6;
                7000 -> 7;
                8000 -> 8;
                _ -> -2
            end;
        }
        fn main() -> i64 {
            sentinel: i64 = -2401053088876216594;
            acc: i64 = 0;
            i: i64 = 0;
            while i < 200 {
                acc = acc + lookup(sentinel);
                i = i + 1;
            }
            return acc;
        }
        "#,
    );
    assert_eq!(reply, Some(Value::I64(-400)));
}

#[test]
fn p1_actor_ctor_preserves_short_circuit_order() {
    let (reply, _) = run_program(
        r#"
        actor Worker(x: i64) {
            state { v: i64 = x; }
            on Get() -> i64 { return state.v; }
        }
        async fn check(flag: bool) -> bool {
            return flag andalso (begin
                w = await spawn(Worker(1 / 0));
                await call(w, Worker::Get()) == 0
            end);
        }
        async fn main() -> i64 {
            if await check(false) -> begin return 1; end end;
            return 42;
        }
        "#,
    );
    assert_eq!(reply, Some(Value::I64(42)));
}

#[test]
fn p2_map_dynamic_key_evaluated_once() {
    let (reply, stdout) = run_program(
        r#"
        fn key() -> i64 {
            print("99");
            return 1;
        }
        fn main() -> i64 {
            m: Map<i64, i64> = #{1 => 77};
            r1 = case m of
                #{(key()) := v} -> v;
                _ -> 0
            end;
            #{(key()) := v2} = m;
            return r1 + v2;
        }
        "#,
    );
    assert_eq!(reply, Some(Value::I64(154)));
    assert_eq!(
        stdout, "9999",
        "each dynamic key pattern must evaluate key() once, not twice"
    );
}

#[test]
fn p2_exhaustive_fixed_array_64_and_70_elements() {
    let (reply, _) = run_program(
        r#"
        fn check64(a: Array<i64, 64>) -> i64 {
            return case a of
                [x | _] -> x
            end;
        }
        fn check70(a: Array<i64, 70>) -> i64 {
            return case a of
                [x | _] -> x
            end;
        }
        fn main() -> i64 {
            a64: Array<i64, 64> = [10; 64];
            a70: Array<i64, 70> = [20; 70];
            return check64(a64) + check70(a70);
        }
        "#,
    );
    assert_eq!(reply, Some(Value::I64(30)));
}

#[test]
fn lifted_generic_function_over_eight_type_params() {
    let (reply, _) = run_program(
        r#"
        fn pick_last<A, B, C, D, E, F, G, H, I, J>(
            a: A, b: B, c: C, d: D, e: E, f: F, g: G, h: H, i: I, j: J
        ) -> J {
            return j;
        }
        fn main() -> i64 {
            return pick_last(1, 2, 3, 4, 5, 6, 7, 8, 9, 100);
        }
        "#,
    );
    assert_eq!(reply, Some(Value::I64(100)));
}
