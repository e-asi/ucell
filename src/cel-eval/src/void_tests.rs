use super::{evaluate, Mode, Options};
use crate::shell::{Config, Session};

#[test]
fn omitted_and_explicit_void_returns_execute_the_same_body() {
    for annotation in ["", " -> void"] {
        let source = format!(r#"
            fn emit(){annotation} {{ print("hello"); return; }}
            fn main(){annotation} {{ emit(); }}
        "#);
        let execution = evaluate(&source, Mode::Program, Options::default()).unwrap();
        assert!(execution.result_type.is_none());
        assert!(execution.outcome.reply.is_none());
        assert!(execution.outcome.error.is_none());
        assert_eq!(execution.outcome.output, b"hello");
    }
}

#[test]
fn explicit_void_works_with_suspension_and_function_values() {
    let source = r#"
        fn call_it(callback: Fn<void>) -> void { callback(); }
        async fn main() -> void {
            await std::time::sleep_ms(1);
            emit: Fn<void> = fn () -> void { print("done"); };
            call_it(emit);
        }
    "#;
    let execution = evaluate(source, Mode::Program, Options::default()).unwrap();
    assert!(execution.result_type.is_none());
    assert!(execution.outcome.reply.is_none());
    assert!(execution.outcome.error.is_none(), "{:?}", execution.outcome.error);
    assert_eq!(execution.outcome.output, b"done");
}

#[test]
fn void_trait_methods_use_the_same_return_signature() {
    let source = r#"
        trait Emit { fn emit(value: Self) -> void; }
        impl Emit for i64 { fn emit(value: Self) { print_i64(value); } }
        fn main() -> void { Emit::emit(42); }
    "#;
    let execution = evaluate(source, Mode::Program, Options::default()).unwrap();
    assert!(execution.result_type.is_none());
    assert!(execution.outcome.error.is_none());
    assert_eq!(execution.outcome.output, b"42");
}

#[test]
fn void_uses_no_value_slot_and_has_no_type_arguments() {
    for source in [
        "fn main() -> void { return 42; }",
        "fn main() -> void<i64> {}",
        "fn helper(arg: void) {} fn main() {}",
        "fn helper(arg: Fn<void, i64>) {} fn main() {}",
        "fn helper(arg: Fn<void<i64>>) {} fn main() {}",
        "fn helper() -> {void, i64} { {1, 2} } fn main() {}",
        "fn main() { value: void = print(\"x\"); }",
        "fn main() -> unit {}",
    ] {
        assert!(evaluate(source, Mode::Program, Options::default()).is_err(), "{source}");
    }
}

#[test]
fn shell_keeps_explicit_void_functions_and_callable_bindings() {
    for check_only in [false, true] {
        let mut shell = Session::new(Config { check_only, ..Config::default() }).unwrap();
        shell.submit("fn emit() -> void { print(\"hello\"); }").unwrap();
        shell.submit("callback: Fn<void> = fn_ref(emit);").unwrap();
        let execution = shell.submit("callback();").unwrap();
        assert!(execution.result_type.is_none());
        assert!(execution.outcome.reply.is_none());
        assert!(execution.outcome.error.is_none());
        if !check_only {
            assert_eq!(execution.outcome.output, b"hello");
        }
    }
}
