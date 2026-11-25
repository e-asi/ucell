use ucell_nested_vm::eval::{Engine, Options, Program};
use ucellc_mir::sum_layout::Value;

#[test]
fn public_term_wire_roundtrip_runs_in_mir_and_cranelift() {
    let source = include_str!("../../../examples/native-checks/term-wire.cer");
    let run = ucell_eval::evaluate(source, ucell_eval::Mode::Program, Options::default())
        .expect("type-check public term module");
    assert_eq!(run.outcome.reply, Some(Value::I64(0)), "{:?}", run.outcome);
    let ast = ucellc_project::link_standard_imports(ucellc_parser::parse(source).unwrap()).unwrap();
    let ast = ucellc_async_mir::callables::prepare_synchronous(&ast).unwrap();
    let functions = ucellc_mir::nested::lower(&ast).unwrap();
    let public_codecs: Vec<_> = functions
        .iter()
        .filter(|f| {
            [
                "std_term__term_to_binary",
                "std_term__binary_to_term",
                "std_term__binary_to_term_with_atoms",
            ]
            .iter()
            .any(|suffix| f.name.ends_with(suffix))
        })
        .map(|f| f.name.clone())
        .collect();
    assert_eq!(public_codecs.len(), 3);
    let program = Program::new(functions).unwrap();
    for entry in public_codecs {
        assert!(
            !program.supports_cranelift_jit(&entry),
            "Term contains invocation-local Heap handles"
        );
        if entry.ends_with("std_term__binary_to_term") {
            let direct = program.run_with_engine(
                &entry,
                &[Value::Bytes(b"UCT\x01\0".to_vec())],
                Options::default(),
                Engine::CraneliftJit,
            );
            assert_eq!(direct.stats.backend, "mir");
            assert_eq!(
                direct.reply,
                Some(Value::Ok(Box::new(Value::Variant {
                    tag: 0,
                    payload: None
                })))
            );
        }
        if entry.ends_with("std_term__term_to_binary") {
            // No child is decodable. The container's minimum node count must
            // reject it before unboxing children or collecting all Map keys.
            let invalid_child = Value::Record(vec![Value::Bytes(Vec::new())]);
            let too_many = Value::Vector {
                elements: vec![invalid_child.clone(); 4096],
                capacity: 4096,
            };
            let entries = (0..2048)
                .map(|i| (Value::Atom(format!("k{i}").into()), invalid_child.clone()))
                .collect();
            for (tag, payload) in [
                (8, too_many.clone()),
                (9, too_many),
                (10, Value::Map(entries)),
            ] {
                let term = Value::Variant {
                    tag,
                    payload: Some(Box::new(payload)),
                };
                let direct =
                    program.run_with_engine(&entry, &[term], Options::default(), Engine::Mir);
                assert_eq!(
                    direct.reply,
                    Some(Value::Err(Box::new(Value::Text(
                        "Term container exceeds depth or node limit".into()
                    ))))
                );
            }
        }
    }
    for engine in [Engine::Mir, Engine::CraneliftJit] {
        let result = program.run_with_engine("main", &[], Options::default(), engine);
        assert_eq!(result.error, None);
        if engine == Engine::CraneliftJit {
            assert_eq!(result.stats.backend, "cranelift-jit");
        }
        assert_eq!(result.reply, Some(Value::I64(0)));
    }
}

#[test]
fn packed_nil_nodes_respect_decode_memory_limits() {
    let source = r#"fn count(bytes: Binary) -> u64 {
        allowed: Vec<atom> = vec_new();
        return case std::term::decode_tokens(bytes, allowed) of
            Ok(nodes) -> len(nodes); Err(_) -> 0 end;
    }"#;
    let ast = ucellc_parser::parse(source).unwrap();
    let program = Program::new(ucellc_mir::nested::lower(&ast).unwrap()).unwrap();
    let mut bytes = b"UCT\x01\x08".to_vec();
    bytes.extend(256u32.to_le_bytes());
    bytes.resize(bytes.len() + 256, 0);
    let args = [Value::Bytes(bytes)];
    for engine in [Engine::Mir, Engine::CraneliftJit] {
        let ok = program.run_with_engine("count", &args, Options::default(), engine);
        assert_eq!(ok.reply, Some(Value::U64(257)));
        if engine == Engine::CraneliftJit {
            assert_eq!(ok.stats.backend, "cranelift-jit");
        }
        let limited = Options {
            max_memory_bytes: 80 * 1024,
            ..Options::default()
        };
        let out = program.run_with_engine("count", &args, limited, engine);
        assert_eq!(
            out.error,
            Some(ucell_nested_vm::eval::Error::MemoryExceeded)
        );
    }
}
