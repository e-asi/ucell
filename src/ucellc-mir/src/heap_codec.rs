//! Checked, data-only owned heap nodes. Each node stores a canonical typed
//! value blob; child Heap nodes remain bytes, keeping host stacks bounded.
use crate::{
    nested::Signature,
    sum_layout::{Value as V, ValueShape as S},
    value_wire,
};
use serde_json::{Value as J, json};
const PACK: &str = "__ucell_heap_wire_pack_";
const UNPACK: &str = "__ucell_heap_wire_unpack_";
const MATCH: &str = "__ucell_heap_wire_match_";
#[derive(Clone, Copy)]
enum Operation { Pack, Unpack, Match }
pub const MAX_SCHEMA: usize = 16 * 1024;
pub fn is_builtin(name: &str) -> bool {
    name.starts_with(PACK) || name.starts_with(UNPACK) || name.starts_with(MATCH)
}
fn encode(s: &S) -> J {
    match s {
        S::I64 => json!(["i"]),
        S::U64 => json!(["u"]),
        S::Narrow(kind) => json!(["int", kind.name()]),
        S::Float(kind) => json!(["float", kind.name()]),
        S::Wide(kind) => json!(["wide", kind.name()]),
        S::Char => json!(["char"]),
        S::Bool => json!(["b"]),
        S::Text => json!(["t"]),
        S::HeapText => json!(["s"]),
        S::Atom => json!(["atom"]),
        S::Binary => json!(["x"]),
        S::Vector(c) => json!(["v", encode(c)]),
        S::Map(c) => json!(["m", encode(c)]),
        S::Array(c, n) => json!(["a", encode(c), n]),
        S::Slice(c) => json!(["l", encode(c)]),
        S::Option(c) => json!(["o", encode(c)]),
        S::Result(a, b) => json!(["r", encode(a), encode(b)]),
        S::Struct { name, fields } => json!([
            "record",
            name,
            fields
                .iter()
                .map(|(n, c)| json!([n, encode(c)]))
                .collect::<Vec<_>>()
        ]),
        S::Enum { name, variants } => json!([
            "enum",
            name,
            variants
                .iter()
                .map(|(n, c)| json!([n, c.as_ref().map(encode)]))
                .collect::<Vec<_>>()
        ]),
    }
}
fn decode(j: &J, depth: usize, nodes: &mut usize) -> Result<S, String> {
    if depth > 16 || *nodes == 0 {
        return Err("heap schema budget exceeded".into());
    }
    *nodes -= 1;
    let a = j.as_array().ok_or("heap schema must be an array")?;
    let tag = a
        .first()
        .and_then(J::as_str)
        .ok_or("missing heap schema tag")?;
    let child = |n: usize, nodes: &mut usize| {
        decode(
            a.get(n).ok_or("missing heap schema child")?,
            depth + 1,
            nodes,
        )
        .map(Box::new)
    };
    let s = match tag {
        "i" if a.len() == 1 => S::I64,
        "int" if a.len() == 2 => S::Narrow(a[1].as_str().and_then(ucellc_parser::narrow::NarrowInt::from_name)
            .ok_or("invalid narrow integer heap schema")?),
        "float" if a.len() == 2 => S::Float(a[1].as_str().and_then(ucellc_parser::float::FloatKind::from_name)
            .ok_or("invalid floating-point heap schema")?),
        "wide" if a.len() == 2 => S::Wide(a[1].as_str().and_then(ucellc_parser::wide::WideInt::from_name)
            .ok_or("invalid 128-bit integer heap schema")?),
        "char" if a.len() == 1 => S::Char,
        "u" if a.len() == 1 => S::U64,
        "b" if a.len() == 1 => S::Bool,
        "t" if a.len() == 1 => S::Text,
        "s" if a.len() == 1 => S::HeapText,
        "atom" if a.len() == 1 => S::Atom,
        "x" if a.len() == 1 => S::Binary,
        "v" if a.len() == 2 => S::Vector(child(1, nodes)?),
        "m" if a.len() == 2 => S::Map(child(1, nodes)?),
        "l" if a.len() == 2 => S::Slice(child(1, nodes)?),
        "o" if a.len() == 2 => S::Option(child(1, nodes)?),
        "r" if a.len() == 3 => S::Result(child(1, nodes)?, child(2, nodes)?),
        "a" if a.len() == 3 => S::Array(
            child(1, nodes)?,
            a[2].as_u64()
                .filter(|n| *n <= 32)
                .ok_or("invalid heap array length")? as usize,
        ),
        "record" | "enum" if a.len() == 3 => {
            let name = a[1]
                .as_str()
                .filter(|n| !n.is_empty() && n.len() <= 4096)
                .ok_or("invalid heap nominal name")?
                .to_owned();
            if ["__ucell_shared_", "__ucell_local_", "__ucell_fn_", "__ucell_callable_"]
                .iter()
                .any(|p| name.starts_with(p))
            {
                return Err("Heap payloads cannot contain capabilities or callbacks".into());
            }
            let entries = a[2]
                .as_array()
                .filter(|e| !e.is_empty() && e.len() <= 64)
                .ok_or("invalid heap members")?;
            let mut seen = std::collections::HashSet::new();
            let mut fields = vec![];
            let mut variants = vec![];
            for entry in entries {
                let entry = entry
                    .as_array()
                    .filter(|e| e.len() == 2)
                    .ok_or("invalid heap member")?;
                let n = entry[0]
                    .as_str()
                    .filter(|n| !n.is_empty() && n.len() <= 4096)
                    .ok_or("invalid heap member name")?
                    .to_owned();
                if !seen.insert(n.clone()) {
                    return Err("duplicate heap member".into());
                }
                if tag == "record" {
                    fields.push((n, decode(&entry[1], depth + 1, nodes)?));
                } else {
                    variants.push((
                        n,
                        if entry[1].is_null() {
                            None
                        } else {
                            Some(decode(&entry[1], depth + 1, nodes)?)
                        },
                    ));
                }
            }
            if tag == "record" {
                S::Struct { name, fields }
            } else {
                S::Enum { name, variants }
            }
        }
        _ => return Err("invalid heap schema".into()),
    };
    Ok(s)
}
pub fn name(shape: &S, unpack: bool) -> Result<String, String> {
    encoded_name(if unpack { UNPACK } else { PACK }, &encode(shape))
}
pub fn match_name(shape: &S, list_names: &[String]) -> Result<String, String> {
    encoded_name(MATCH, &json!([encode(shape), list_names]))
}
fn encoded_name(prefix: &str, schema: &J) -> Result<String, String> {
    let bytes = serde_json::to_vec(schema).map_err(|e| e.to_string())?;
    if bytes.len() > MAX_SCHEMA {
        return Err("heap schema exceeds 16KiB".into());
    }
    let name = format!(
        "{}{}",
        prefix,
        bytes.iter().map(|b| format!("{b:02x}")).collect::<String>()
    );
    parts(&name)?;
    Ok(name)
}
fn parts(name: &str) -> Result<(Operation, S, Vec<String>), String> {
    let (operation, hex) = if let Some(s) = name.strip_prefix(PACK) {
        (Operation::Pack, s)
    } else if let Some(s) = name.strip_prefix(UNPACK) {
        (Operation::Unpack, s)
    } else if let Some(s) = name.strip_prefix(MATCH) {
        (Operation::Match, s)
    } else {
        return Err("unknown heap intrinsic".into());
    };
    if hex.len() > MAX_SCHEMA * 2 || hex.len() % 2 != 0 {
        return Err("invalid heap schema encoding".into());
    }
    let bytes = hex
        .as_bytes()
        .chunks_exact(2)
        .map(|b| {
            let digit = |b: u8| match b {
                b'0'..=b'9' => Some(b - b'0'),
                b'a'..=b'f' => Some(b - b'a' + 10),
                _ => None,
            };
            Ok(digit(b[0]).ok_or("invalid heap schema hex")? * 16
                + digit(b[1]).ok_or("invalid heap schema hex")?)
        })
        .collect::<Result<Vec<u8>, &str>>()
        .map_err(str::to_owned)?;
    let json: J = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    let (schema, lists) = if matches!(operation, Operation::Match) {
        let [schema, names] = json.as_array().map(Vec::as_slice).ok_or("invalid pattern match schema")? else {
            return Err("invalid pattern match schema".into());
        };
        let names = names.as_array().ok_or("invalid list identities")?;
        let lists = names.iter().map(|name| name.as_str().map(str::to_owned).ok_or("invalid list identity"))
            .collect::<Result<Vec<_>, _>>()?;
        (schema, lists)
    } else { (&json, Vec::new()) };
    let shape = decode(schema, 0, &mut 4096)?;
    shape.layout().map_err(|e| e.0)?;
    value_wire::descriptor(&shape).map_err(|e| e.0)?;
    Ok((operation, shape, lists))
}
pub fn signature(name: &str) -> Option<Signature> {
    let (operation, s, _) = parts(name).ok()?;
    if matches!(operation, Operation::Match) {
        return Some(Signature { parameters: vec![s.clone(), s], result: Some(S::Bool) });
    }
    let unpack = matches!(operation, Operation::Unpack);
    Some(Signature {
        parameters: vec![if unpack { S::Binary } else { s.clone() }],
        result: Some(S::Result(
            Box::new(if unpack { s } else { S::Binary }),
            Box::new(S::HeapText),
        )),
    })
}
pub fn execute(name: &str, args: &[&V]) -> Result<V, String> {
    let (operation, shape, lists) = parts(name)?;
    if matches!(operation, Operation::Match) {
        let [left, right] = args else { return Err("pattern match expects two values".into()); };
        return value_wire::pattern_equal(&shape, left, right, &lists).map(V::Bool).map_err(|error| error.0);
    }
    let [value] = args else {
        return Err("heap intrinsic expects one value".into());
    };
    let result = if matches!(operation, Operation::Unpack) {
        match value {
            V::Bytes(bytes) => value_wire::decode(&shape, bytes).map_err(|e| e.0),
            _ => Err("heap node must contain bytes".into()),
        }
    } else {
        value_wire::encode(&shape, value)
            .map(V::Bytes)
            .map_err(|e| e.0)
    };
    Ok(match result {
        Ok(value) => V::Ok(Box::new(value)),
        Err(error) => V::Err(Box::new(V::Text(error))),
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn typed_heap_codec_signature_cannot_be_overridden() {
        use crate::nested::{self, BasicBlock, Exit, Function, Op, Reg};
        let name = name(&S::U64, false).unwrap();
        let result = S::Result(Box::new(S::Binary), Box::new(S::HeapText));
        let spoofed = Signature {
            parameters: vec![S::HeapText],
            result: Some(result.clone()),
        };
        let function = Function {
            name: "spoofed_heap_call".into(),
            signature: spoofed.clone(),
            parameters: vec![Reg(0)],
            kinds: vec![S::HeapText, result],
            blocks: vec![BasicBlock {
                operations: vec![Op::Call {
                    dest: Reg(1),
                    name: name.clone(),
                    args: vec![Reg(0)],
                }],
                exit: Some(Exit::Return(Reg(1))),
            }],
            captures: vec![],
            recoverable: false,
        };
        let signatures = [
            (name, spoofed),
            (function.name.clone(), function.signature.clone()),
        ]
        .into_iter()
        .collect();
        let error = nested::verify(&function, &signatures).unwrap_err();
        assert!(error.0.contains("argument type mismatch"), "{error:?}");
    }
    #[test]
    fn typed_heap_codec_preserves_bits_and_rejects_other_schemas() {
        let name = name(&S::U64, false).unwrap();
        let boxed = execute(&name, &[&V::U64(u64::MAX)]).unwrap();
        let V::Ok(bytes) = boxed else { panic!() };
        assert_eq!(
            execute(&super::name(&S::U64, true).unwrap(), &[&bytes]).unwrap(),
            V::Ok(Box::new(V::U64(u64::MAX)))
        );
        assert!(matches!(
            execute(&super::name(&S::I64, true).unwrap(), &[&bytes]).unwrap(),
            V::Err(_)
        ));
    }
    #[test]
    fn typed_heap_codec_rejects_malformed_schemas_and_capabilities() {
        for n in [
            "__ucell_heap_wire_pack_ff",
            "__ucell_heap_wire_unpack_0",
            "__ucell_heap_wire_unpack_00",
        ] {
            assert!(signature(n).is_none());
        }
        let hidden = S::Struct {
            name: "__ucell_shared_ref_fake".into(),
            fields: vec![("id".into(), S::U64)],
        };
        assert!(name(&hidden, false).is_err());
        let callback=S::Enum{name:"__ucell_callable_fixture".into(),variants:vec![("target".into(),None)]};
        assert!(name(&S::Option(Box::new(callback)),false).is_err());
    }
}
