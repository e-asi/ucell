use cel_nested_vm::eval::{Engine, Options, Program};
use celc_mir::sum_layout::Value;

#[test]
fn extended_term_scalars_roundtrip_in_mir_and_actual_cranelift() {
    let source = include_str!("../../../examples/native-checks/term-wire-scalars.cer");
    let ast = celc_project::link_standard_imports(celc_parser::parse(source).unwrap()).unwrap();
    let ast = celc_async_mir::callables::prepare_synchronous(&ast).unwrap();
    let program = Program::new(celc_mir::nested::lower(&ast).unwrap()).unwrap();
    for engine in [Engine::Mir, Engine::CraneliftJit] {
        let output = program.run_with_engine("main", &[], Options { fuel: 20_000_000, ..Default::default() }, engine);
        assert_eq!(output.error, None, "{engine:?}");
        assert_eq!(output.reply, Some(Value::I64(0)), "{engine:?}");
        if engine == Engine::CraneliftJit {
            assert_eq!(output.stats.backend, "cranelift-jit");
        }
    }
}
