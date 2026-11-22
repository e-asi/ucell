//! Checked, data-only owned heap nodes. Each node stores a canonical typed
//! value blob; child Heap nodes remain bytes, keeping host stacks bounded.
use crate::{
    nested::Signature,
    owned_boundary,
    sum_layout::{Value as V, ValueShape as S},
    value_wire,
};
use serde_json::{Value as J, json};
use std::sync::{Arc, Mutex, OnceLock};
const PACK: &str = "__ucell_heap_wire_pack_";
const UNPACK: &str = "__ucell_heap_wire_unpack_";
const MATCH: &str = "__ucell_heap_wire_match_";
const OWNED_PACK: &str = "__ucell_owned_pack_";
const OWNED_UNPACK: &str = "__ucell_owned_unpack_";
#[derive(Clone, Copy, PartialEq, Eq)]
enum Operation { Pack, Unpack, Match, OwnedPack, OwnedUnpack }
pub const MAX_SCHEMA: usize = 16 * 1024;
pub fn is_builtin(name: &str) -> bool {
    name.starts_with(PACK) || name.starts_with(UNPACK) || name.starts_with(MATCH)
        || name.starts_with(OWNED_PACK) || name.starts_with(OWNED_UNPACK)
}
pub fn is_owned(name: &str) -> bool {
    name.starts_with(OWNED_PACK) || name.starts_with(OWNED_UNPACK)
}
pub fn owned_name(shape: &S, unpack: bool) -> Result<String, String> {
    encoded_name(if unpack { OWNED_UNPACK } else { OWNED_PACK }, &encode(shape))
}
impl Operation {
    fn owned(self) -> bool { matches!(self, Self::OwnedPack | Self::OwnedUnpack) }
    fn unpack(self) -> bool { matches!(self, Self::Unpack | Self::OwnedUnpack) }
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
    Prepared::new(&name)?;
    Ok(name)
}
fn parts(name: &str) -> Result<(Operation, S, Vec<String>), String> {
    let (operation, hex) = if let Some(s) = name.strip_prefix(PACK) {
        (Operation::Pack, s)
    } else if let Some(s) = name.strip_prefix(UNPACK) {
        (Operation::Unpack, s)
    } else if let Some(s) = name.strip_prefix(MATCH) {
        (Operation::Match, s)
    } else if let Some(s) = name.strip_prefix(OWNED_PACK) {
        (Operation::OwnedPack, s)
    } else if let Some(s) = name.strip_prefix(OWNED_UNPACK) {
        (Operation::OwnedUnpack, s)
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
    Ok((operation, shape, lists))
}
/// Process-local cells for `Owned<T>`. A handle is an index+1 into this table;
/// the payload is stored as a logical value tree, so a link copies a fixed-size
/// handle instead of re-encoding its prefix. Each cell carries the descriptor
/// digest of its payload shape: a handle minted for `Owned<Text>` must never
/// be readable through the `Owned<u64>` unpack intrinsic. Values arriving
/// from a boundary (wire decode, checkpoint restore, FFI) do not pass the
/// static type checker, so this tag is the only thing standing between a
/// mismatched handle and a value of the wrong shape.
/// Stage 0: linear ownership, no COW, no cross-boundary freezing.
/// Each cell also keeps the payload shape, not just its digest: a boundary
/// freeze only sees a carrier (`Struct{name, U64}`) and a handle, so the shape
/// stored here is what makes a portable, self-describing frozen value possible
/// without a compiler-side carrier-name registry.
/// Payload shapes are immutable and keyed by their descriptor digest. Sharing
/// them keeps `own_new` O(1): cloning a recursive `ValueShape` tree on every
/// allocation regressed the interpreter path by ~9%.
fn shape_cache() -> &'static Mutex<std::collections::HashMap<[u8; 16], Arc<S>>> {
    static CACHE: OnceLock<Mutex<std::collections::HashMap<[u8; 16], Arc<S>>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(std::collections::HashMap::new()))
}
/// Cell handles occupy their own u64 namespace. The in-process JIT emits
/// `ptrtoint` of a malloc'd arena block as its handle; user-mode pointers have
/// bit 63 clear, so setting that bit on cell handles makes the two namespaces
/// provably disjoint. A boundary that receives an arena-shaped integer now
/// fails loudly instead of silently treating it as a stale index (which let a
/// JIT handle reach freeze/print/checkpoint and later crash in `inttoptr`).
/// The JIT hot path never reads this bit and is therefore untouched.
pub(crate) const CELL_HANDLE_TAG: u64 = 1 << 63;
struct OwnedCell { shape: Arc<S>, digest: [u8; 16], value: V }
fn owned_cells() -> &'static Mutex<Vec<OwnedCell>> {
    static CELLS: OnceLock<Mutex<Vec<OwnedCell>>> = OnceLock::new();
    CELLS.get_or_init(|| Mutex::new(Vec::new()))
}
fn cell_index(handle: u64) -> Result<usize, String> {
    if handle & CELL_HANDLE_TAG == 0 {
        return Err("owned handle is not a local cell handle".into());
    }
    let index = (handle & !CELL_HANDLE_TAG).checked_sub(1).ok_or("null owned handle")?;
    usize::try_from(index).map_err(|_| "owned handle out of range".to_string())
}
/// Local execution path (`own_new`): mint a handle for a logical value.
pub(crate) fn owned_alloc(shape: &S, digest: &[u8; 16], value: &V) -> Result<u64, String> {
    let shared = match shape_cache().lock() {
        Ok(mut cache) => cache.entry(*digest).or_insert_with(|| Arc::new(shape.clone())).clone(),
        Err(_) => Arc::new(shape.clone()),
    };
    let mut cells = owned_cells().lock().map_err(|_| "owned cell table poisoned".to_string())?;
    let index = u64::try_from(cells.len()).map_err(|_| "owned cell table overflow".to_string())?;
    let handle = index.checked_add(1).ok_or("owned cell table overflow")?;
    if handle >= CELL_HANDLE_TAG { return Err("owned cell table overflow".into()); }
    cells.push(OwnedCell { shape: shared, digest: *digest, value: value.clone() });
    Ok(CELL_HANDLE_TAG | handle)
}
/// Boundary path (freeze): read a cell without consuming it. Freezing is a
/// snapshot, so both the original handle and its clones stay valid.
pub(crate) fn owned_cell(handle: u64) -> Result<(Arc<S>, [u8; 16], V), String> {
    let cells = owned_cells().lock().map_err(|_| "owned cell table poisoned".to_string())?;
    let cell = cells.get(cell_index(handle)?).ok_or_else(|| "owned handle is stale".to_string())?;
    Ok((Arc::clone(&cell.shape), cell.digest, cell.value.clone()))
}
/// Inverse of `owned_name`: recover the payload shape from a frozen container.
pub(crate) fn owned_shape_from_name(name: &str) -> Result<S, String> {
    let (operation, shape, _) = parts(name)?;
    if !matches!(operation, Operation::OwnedPack) { return Err("frozen carrier has no pack shape".into()); }
    Ok(shape)
}
fn owned_execute(unpack: bool, shape: &S, digest: &[u8; 16], value: &V) -> Result<V, String> {
    if unpack {
        let V::U64(handle) = value else { return Err("owned handle must be u64".into()); };
        let cells = owned_cells().lock().map_err(|_| "owned cell table poisoned".to_string())?;
        let cell = cells.get(cell_index(*handle)?).ok_or_else(|| "owned handle is stale".to_string())?;
        if &cell.digest != digest { return Err("owned handle shape mismatch".into()); }
        return Ok(cell.value.clone());
    }
    Ok(V::U64(owned_alloc(shape, digest, value)?))
}
/// Resolved operation and exact logical descriptor, prepared before executing
/// the intrinsic. Keep it with the program or reuse it within an ABI call.
pub struct Prepared {
    operation: Operation,
    shape: S,
    digest: [u8; 16],
    /// A `Heap<Owned<U>>` payload is encoded straight into bytes by
    /// `encode_digested`, which bypasses `value_wire::encode` and would leak a
    /// process-local cell handle into a portable node. When the payload itself
    /// contains a carrier, freeze it into the self-describing wire shape and
    /// key the node by *that* shape's identity instead. `None` is the ordinary
    /// data-only case and keeps the encoded bytes bit-identical to before.
    wire: Option<(S, [u8; 16])>,
    lists: Vec<String>,
    signature: Signature,
}

impl Prepared {
    pub fn new(name: &str) -> Result<Self, String> {
        let (operation, shape, lists) = parts(name)?;
        let digest = value_wire::descriptor_digest(
            value_wire::descriptor(&shape).map_err(|error| error.0)?.as_bytes(),
        );
        // Only Heap pack/unpack can embed a carrier in a portable byte node.
        // Owned intrinsics stay entirely process-local; Match compares logical
        // values in place and is a separate (C3) contract.
        let wire = if matches!(operation, Operation::Pack | Operation::Unpack)
            && owned_boundary::contains_carrier(&shape)
        {
            let wire_shape = owned_boundary::wire_shape(&shape);
            let wire_digest = value_wire::descriptor_digest(
                value_wire::descriptor(&wire_shape).map_err(|error| error.0)?.as_bytes(),
            );
            Some((wire_shape, wire_digest))
        } else {
            None
        };
        let (parameters, result) = match operation {
            Operation::Match => (vec![shape.clone(), shape.clone()], S::Bool),
            Operation::Pack =>
                (vec![shape.clone()], S::Result(Box::new(S::Binary), Box::new(S::HeapText))),
            Operation::Unpack =>
                (vec![S::Binary], S::Result(Box::new(shape.clone()), Box::new(S::HeapText))),
            Operation::OwnedPack =>
                (vec![shape.clone()], S::Result(Box::new(S::U64), Box::new(S::HeapText))),
            Operation::OwnedUnpack =>
                (vec![S::U64], S::Result(Box::new(shape.clone()), Box::new(S::HeapText))),
        };
        Ok(Self { operation, shape, digest, wire, lists, signature: Signature { parameters, result: Some(result) } })
    }

    pub fn signature(&self) -> &Signature { &self.signature }

    /// Metadata for the native lazy-serialization fast path. The wire format
    /// and the ordinary ABI are untouched; these are read-only views of what
    /// `parts` already resolved at prepare time.
    pub fn operation_code(&self) -> u8 {
        match &self.operation {
            Operation::Pack => 0,
            Operation::Unpack => 1,
            Operation::Match => 2,
            Operation::OwnedPack => 3,
            Operation::OwnedUnpack => 4,
        }
    }
    pub fn shape(&self) -> &S { &self.shape }
    pub fn digest(&self) -> &[u8; 16] { &self.digest }
    pub fn result_shape(&self) -> Option<&S> { self.signature.result.as_ref() }

    pub fn execute(&self, args: &[&V]) -> Result<V, String> {
        if self.operation.owned() {
            let [value] = args else { return Err("owned intrinsic expects one value".into()); };
            return Ok(match owned_execute(self.operation.unpack(), &self.shape, &self.digest, value) {
                Ok(value) => V::Ok(Box::new(value)),
                Err(error) => V::Err(Box::new(V::Text(error))),
            });
        }
        if matches!(self.operation, Operation::Match) {
            let [left, right] = args else { return Err("pattern match expects two values".into()); };
            return value_wire::pattern_equal(&self.shape, left, right, &self.lists).map(V::Bool).map_err(|error| error.0);
        }
        let [value] = args else { return Err("heap intrinsic expects one value".into()); };
        let result = if matches!(self.operation, Operation::Unpack) {
            match value {
                V::Bytes(bytes) => match &self.wire {
                    Some((wire_shape, wire_digest)) => {
                        // A pre-freeze Heap node used the logical descriptor
                        // and stored the bare handle. It is not recoverable.
                        if owned_boundary::legacy_carrier_bytes(&self.shape, bytes) {
                            return Err(owned_boundary::LEGACY_CARRIER_MESSAGE.into());
                        }
                        let frozen = value_wire::decode_digested(wire_shape, wire_digest, bytes)
                            .map_err(|error| error.0)?;
                        owned_boundary::thaw(&self.shape, &frozen)
                    }
                    None => value_wire::decode_digested(&self.shape, &self.digest, bytes)
                        .map_err(|error| error.0),
                },
                _ => Err("heap node must contain bytes".into()),
            }
        } else {
            match &self.wire {
                Some((_, wire_digest)) => {
                    let (frozen_shape, frozen_value) = owned_boundary::freeze(&self.shape, value)?;
                    value_wire::encode_digested(&frozen_shape, wire_digest, &frozen_value)
                        .map(V::Bytes).map_err(|error| error.0)
                }
                None => value_wire::encode_digested(&self.shape, &self.digest, value)
                    .map(V::Bytes).map_err(|error| error.0),
            }
        };
        Ok(match result {
            Ok(value) => V::Ok(Box::new(value)),
            Err(error) => V::Err(Box::new(V::Text(error))),
        })
    }
}

pub fn signature(name: &str) -> Option<Signature> {
    Prepared::new(name).ok().map(|prepared| prepared.signature)
}
/// Resolving a name is several microseconds of hex, JSON and schema work, so a
/// single shape must never pay it twice. Callers that already cache within one
/// invocation (the meter) can take it from here on a miss; callers without an
/// invocation scope (a bare AOT entry point, the plain interpreter) rely on it
/// entirely.
const CACHE_LIMIT: usize = 32;
type CodecCache = Mutex<Vec<(Arc<str>, Arc<Prepared>)>>;
fn cache() -> &'static CodecCache {
    static CACHE: OnceLock<CodecCache> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(Vec::new()))
}
pub fn prepared(name: &str) -> Result<Arc<Prepared>, String> {
    if let Ok(mut entries) = cache().lock() {
        if let Some(index) = entries.iter().position(|(existing, _)| &**existing == name) {
            let hit = Arc::clone(&entries[index].1);
            // Keep the hot shapes at the back so eviction drops the coldest.
            if index + 1 != entries.len() {
                let entry = entries.remove(index);
                entries.push(entry);
            }
            return Ok(hit);
        }
    }
    let built = Arc::new(Prepared::new(name)?);
    if let Ok(mut entries) = cache().lock() {
        if entries.len() == CACHE_LIMIT {
            entries.remove(0);
        }
        entries.push((Arc::from(name), Arc::clone(&built)));
    }
    Ok(built)
}
pub fn execute(name: &str, args: &[&V]) -> Result<V, String> {
    Prepared::new(name)?.execute(args)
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

    #[test]
    fn legacy_heap_node_with_a_raw_handle_is_identified_and_refused() {
        let carrier = S::Struct {
            name: "__ucell_owned_legacy".into(),
            fields: vec![("__ucell_heap_bytes".into(), S::U64)],
        };
        let unpack = Prepared::new(&name(&carrier, true).unwrap()).unwrap();
        assert!(unpack.wire.is_some());
        // Pre-freeze Heap node: the logical descriptor digest plus a bare
        // handle, instead of a frozen UCOW container.
        let logical_digest = value_wire::descriptor_digest(
            value_wire::descriptor(&carrier).unwrap().as_bytes(),
        );
        let raw = V::Record(vec![V::U64(0x8000_0000_0000_0001)]);
        let legacy = value_wire::encode_digested(&carrier, &logical_digest, &raw).unwrap();
        let error = unpack.execute(&[&V::Bytes(legacy)]).unwrap_err();
        assert!(error.contains("legacy Owned"), "{error}");
    }

    #[test]
    fn data_only_heap_nodes_keep_the_exact_legacy_encoding() {
        let prepared = Prepared::new(&name(&S::U64, false).unwrap()).unwrap();
        assert!(prepared.wire.is_none(), "a data-only shape must not take the freezing path");
        let V::Ok(boxed) = prepared.execute(&[&V::U64(42)]).unwrap() else { panic!("pack") };
        let expected = value_wire::encode_digested(&S::U64, &prepared.digest, &V::U64(42)).unwrap();
        assert_eq!(boxed.as_ref(), &V::Bytes(expected.clone()));
        let decoded = Prepared::new(&name(&S::U64, true).unwrap()).unwrap();
        assert!(decoded.wire.is_none());
        assert_eq!(
            decoded.execute(&[&V::Bytes(expected)]).unwrap(),
            V::Ok(Box::new(V::U64(42)))
        );

        // Only a payload that really contains a carrier opts into freezing.
        let carrier = S::Struct {
            name: "__ucell_owned_test".into(),
            fields: vec![("__ucell_heap_bytes".into(), S::U64)],
        };
        assert!(Prepared::new(&name(&carrier, false).unwrap()).unwrap().wire.is_some());
    }
}
