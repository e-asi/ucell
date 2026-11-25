//! Check the system primitive reference against the compiler's live signatures.
use std::collections::BTreeMap;
use ucellc_async_mir::builtins;
use ucellc_parser::{value_builtins, Item, Type};

const REFERENCE: &str = include_str!("../../../docs/runtime-api/system-primitives.md");
const RUNTIME_REFERENCE: &str = include_str!("../../../docs/runtime-api/README.md");

#[derive(Debug, PartialEq, Eq)]
struct Signature {
    inputs: Vec<String>,
    output: String,
}

fn type_name(ty: &Type) -> String {
    if ty.arguments.is_empty() {
        return ty.name.clone();
    }
    let arguments: Vec<_> = ty.arguments.iter().map(type_name).collect();
    if ty.name == ucellc_parser::TUPLE_TYPE {
        return format!("{{{}}}", arguments.join(", "));
    }
    format!("{}<{}>", ty.name, arguments.join(", "))
}

fn entry(inputs: impl IntoIterator<Item = Type>, output: Option<Type>) -> Signature {
    Signature {
        inputs: inputs.into_iter().map(|ty| type_name(&ty)).collect(),
        output: output.as_ref().map_or_else(|| "void".into(), type_name),
    }
}

fn compiler_signatures() -> BTreeMap<String, Signature> {
    let mut signatures = BTreeMap::new();
    for &name in value_builtins::NAMES {
        let (inputs, output) = value_builtins::signature(name).expect("registered value primitive");
        assert!(
            signatures
                .insert(name.into(), entry(inputs, Some(output)))
                .is_none(),
            "{name}"
        );
    }
    let empty = ucellc_parser::parse("").expect("empty source");
    let with_builtins = builtins::inject(&empty).expect("inject system primitives");
    for item in with_builtins.items {
        let Item::Function(function) = item else {
            unreachable!("builtin must be a function")
        };
        let signature = entry(
            function.params.into_iter().map(|parameter| parameter.ty),
            function.output,
        );
        let name = function.name;
        assert!(
            signatures.insert(name.clone(), signature).is_none(),
            "{name}"
        );
    }
    signatures
}

fn argument_types(mut args: &str) -> Vec<String> {
    let mut inputs = Vec::new();
    while !args.is_empty() {
        let (_, ty) = args
            .split_once(": ")
            .expect("documented parameter name and type");
        let mut depth = 0;
        let end = ty
            .char_indices()
            .find_map(|(index, ch)| match ch {
                '<' => {
                    depth += 1;
                    None
                }
                '>' => {
                    depth -= 1;
                    None
                }
                ',' if depth == 0 => Some(index),
                _ => None,
            })
            .unwrap_or(ty.len());
        inputs.push(ty[..end].to_owned());
        args = ty[end..].trim_start_matches(',').trim_start();
    }
    inputs
}

#[test]
fn system_api_docs_match_compiler_signatures() {
    let mut expected = compiler_signatures();
    let count = expected.len();
    for row in REFERENCE
        .lines()
        .filter_map(|line| line.strip_prefix("| `std::"))
    {
        let (signature, description) = row.split_once("` | ").expect("primitive table row");
        assert!(
            description.ends_with(" |") && !description.trim_end_matches(" |").trim().is_empty()
        );
        let (name, rest) = signature
            .split_once('(')
            .expect("primitive name and signature");
        let (args, output) = rest
            .split_once(") -> ")
            .expect("primitive arguments and result");
        let name = format!("std::{name}");
        let documented = Signature {
            inputs: argument_types(args),
            output: output.to_owned(),
        };
        let known = expected
            .remove(&name)
            .unwrap_or_else(|| panic!("unknown or duplicate entry: {name}"));
        assert_eq!(known, documented, "signature mismatch for {name}");
    }
    assert!(
        expected.is_empty(),
        "undocumented primitives: {:?}",
        expected.keys()
    );
    println!("Verified {count} documented system primitive signatures.");
}

#[test]
fn native_value_abi_symbols_are_documented() {
    let sources = [
        include_str!("../../ucell-value-runtime/src/lib.rs"),
        include_str!("../../ucell-value-runtime/src/meter.rs"),
        include_str!("../../ucell-value-runtime/src/heap_fast.rs"),
        include_str!("../../ucell-value-runtime/src/audit.rs"),
    ];
    let mut exports = std::collections::BTreeSet::new();
    for source in sources {
        for declaration in source.split("#[no_mangle]").skip(1) {
            let (_, function) = declaration
                .split_once("extern \"C\" fn ")
                .expect("C ABI declaration");
            let (name, _) = function.split_once('(').expect("C ABI function name");
            assert!(exports.insert(name), "duplicate ABI name: {name}");
        }
    }
    let mut references = std::collections::BTreeSet::new();
    for symbol in RUNTIME_REFERENCE
        .lines()
        .filter_map(|line| line.strip_prefix("| `ucell_"))
    {
        let (name, _) = symbol.split_once("` | ").expect("C ABI table row");
        assert!(
            references.insert(format!("ucell_{name}")),
            "duplicate ABI documentation: {name}"
        );
    }
    assert_eq!(exports, references.iter().map(String::as_str).collect());
}
