//! Boundary freezing for `Owned<T>`.
//!
//! Locally an `Owned<T>` is a `u64` handle into a process-local cell table
//! (interpreter) or a bump arena (JIT). Neither is portable. At a wire, Actor,
//! checkpoint or host boundary the handle must be replaced by a portable
//! value tree, then rebuilt as a *fresh local handle* on the receiving side.
//!
//! A carrier's nominal name is a hash of the payload type, so it cannot be
//! reversed into a `ValueShape`. The cell itself carries the payload shape,
//! which is why no compiler-side carrier-name registry is needed: a frozen
//! container embeds the intrinsic name (which encodes the shape), making it
//! self-describing across processes and checkpoint restores.
use crate::sum_layout::{Value as V, ValueShape as S};
use crate::{heap_codec, value_wire};

pub const CARRIER_PREFIX: &str = "__cel_owned_";
const MAGIC: &[u8; 4] = b"UCOW";

/// Shared diagnostic for every boundary that meets pre-freeze bytes. Such a
/// carrier carries only a process-local handle: the logical value was never
/// written, so there is no in-place recovery. Re-encoding the source is the
/// only correct migration, and accepting the old bytes would resurrect a
/// dangling handle in the receiving process.
pub const LEGACY_CARRIER_MESSAGE: &str =
    "legacy Owned<T> carrier bytes contain a process-local handle; re-encode with boundary freezing";

/// Detect pre-freeze bytes for boundaries that hold a logical shape but no
/// precomputed descriptor (`Heap<Owned<U>>` nodes). Ordinary shapes are never
/// reinterpreted, so the data-only fast path stays byte-identical.
pub fn legacy_carrier_bytes(shape: &S, bytes: &[u8]) -> bool {
    if !contains_carrier(shape) { return false; }
    let Ok(descriptor) = value_wire::descriptor(shape) else { return false; };
    value_wire::legacy_encoding(&descriptor, bytes)
}
/// A frozen chain is flattened into nested containers, so Rust recursion
/// follows the *value* depth rather than the static shape depth. Cap it to a
/// stack-safe bound instead of letting a hostile chain overflow the stack.
const MAX_FREEZE_DEPTH: usize = 4096;
fn check_depth(depth: usize) -> Result<(), String> {
    if depth > MAX_FREEZE_DEPTH {
        return Err(format!("frozen carrier nesting exceeds {MAX_FREEZE_DEPTH}"));
    }
    Ok(())
}

pub(crate) fn is_carrier(shape: &S) -> bool {
    matches!(shape, S::Struct { name, fields }
        if name.starts_with(CARRIER_PREFIX) && matches!(fields.as_slice(), [(_, S::U64)]))
}

/// A carrier is a one-field record holding the cell handle. Shared by freezing
/// and by logical equality so both reject the same malformed values.
pub(crate) fn carrier_handle(value: &V) -> Result<u64, String> {
    let V::Record(fields) = value else { return Err("owned carrier is not a record".into()); };
    match fields.as_slice() {
        [V::Owned(handle)] => Ok(handle.raw()),
        [V::U64(handle)] => Ok(*handle),
        _ => Err("owned carrier has no handle".into()),
    }
}

/// Cheap guard for `value_wire`: its descriptor already contains every nominal
/// struct name, so one substring check decides whether freezing is needed.
/// Ordinary values pay no extra shape walk.
pub fn descriptor_has_carrier(descriptor: &str) -> bool {
    descriptor.contains(CARRIER_PREFIX)
}

/// Guard for boundaries that do not compute a descriptor (inline Actor
/// payloads, checkpoint registers, host JSON rendering).
pub fn contains_carrier(shape: &S) -> bool {
    if is_carrier(shape) { return true; }
    match shape {
        S::Vector(c) | S::Map(c) | S::Array(c, _) | S::Slice(c) | S::Option(c) => contains_carrier(c),
        S::Result(a, b) => contains_carrier(a) || contains_carrier(b),
        S::Struct { fields, .. } => fields.iter().any(|(_, c)| contains_carrier(c)),
        S::Enum { variants, .. } => variants.iter().any(|(_, c)| c.as_ref().is_some_and(contains_carrier)),
        _ => false,
    }
}

/// Wire shape: a carrier becomes a `Binary` holding the frozen container.
/// Everything else keeps its exact logical identity.
pub fn wire_shape(shape: &S) -> S {
    if is_carrier(shape) { return S::Binary; }
    match shape {
        S::Vector(c) => S::Vector(Box::new(wire_shape(c))),
        S::Map(c) => S::Map(Box::new(wire_shape(c))),
        S::Array(c, n) => S::Array(Box::new(wire_shape(c)), *n),
        S::Slice(c) => S::Slice(Box::new(wire_shape(c))),
        S::Option(c) => S::Option(Box::new(wire_shape(c))),
        S::Result(a, b) => S::Result(Box::new(wire_shape(a)), Box::new(wire_shape(b))),
        S::Struct { name, fields } => S::Struct {
            name: name.clone(),
            fields: fields.iter().map(|(n, c)| (n.clone(), wire_shape(c))).collect(),
        },
        S::Enum { name, variants } => S::Enum {
            name: name.clone(),
            variants: variants.iter().map(|(n, c)| (n.clone(), c.as_ref().map(wire_shape))).collect(),
        },
        _ => shape.clone(),
    }
}

fn u32_bytes(out: &mut Vec<u8>, length: usize) -> Result<(), String> {
    let length = u32::try_from(length).map_err(|_| "frozen carrier exceeds 4 GiB".to_string())?;
    out.extend_from_slice(&length.to_le_bytes());
    Ok(())
}
fn read_u32(bytes: &[u8], at: &mut usize) -> Result<usize, String> {
    let raw: [u8; 4] = bytes.get(*at..*at + 4).ok_or("truncated frozen carrier")?
        .try_into().map_err(|_| "truncated frozen carrier".to_string())?;
    *at += 4;
    Ok(u32::from_le_bytes(raw) as usize)
}
fn take<'a>(bytes: &'a [u8], at: &mut usize, length: usize) -> Result<&'a [u8], String> {
    let end = at.checked_add(length).ok_or("frozen carrier length overflow")?;
    let part = bytes.get(*at..end).ok_or("truncated frozen carrier")?;
    *at = end;
    Ok(part)
}

fn shape_digest(shape: &S) -> Result<[u8; 16], String> {
    let descriptor = value_wire::descriptor(shape).map_err(|e| e.0)?;
    Ok(value_wire::descriptor_digest(descriptor.as_bytes()))
}

fn freeze_handle(handle: u64, depth: usize) -> Result<V, String> {
    let (payload, _digest, logical) = heap_codec::owned_cell(handle)?;
    let name = heap_codec::owned_name(payload.as_ref(), false)?;
    let wire_payload = wire_shape(payload.as_ref());
    let frozen = freeze_value(payload.as_ref(), &logical, depth.saturating_add(1))?;
    let digest = shape_digest(&wire_payload)?;
    let inner = value_wire::encode_digested(&wire_payload, &digest, &frozen).map_err(|e| e.0)?;
    let mut out = Vec::with_capacity(4 + 4 + name.len() + 4 + inner.len());
    out.extend_from_slice(MAGIC);
    u32_bytes(&mut out, name.len())?;
    out.extend_from_slice(name.as_bytes());
    u32_bytes(&mut out, inner.len())?;
    out.extend_from_slice(&inner);
    Ok(V::Bytes(out.into()))
}

fn thaw_container(bytes: &[u8], depth: usize) -> Result<V, String> {
    if bytes.len() < 8 || &bytes[..4] != MAGIC { return Err("invalid frozen carrier magic".into()); }
    let mut at = 4;
    let name_len = read_u32(bytes, &mut at)?;
    let name = std::str::from_utf8(take(bytes, &mut at, name_len)?)
        .map_err(|_| "frozen carrier shape is not UTF-8".to_string())?;
    let inner_len = read_u32(bytes, &mut at)?;
    let inner = take(bytes, &mut at, inner_len)?;
    if at != bytes.len() { return Err("trailing bytes in frozen carrier".into()); }
    let payload = heap_codec::owned_shape_from_name(name)?;
    let wire_payload = wire_shape(&payload);
    let digest = shape_digest(&wire_payload)?;
    let frozen = value_wire::decode_digested(&wire_payload, &digest, inner).map_err(|e| e.0)?;
    let logical = thaw_value(&payload, &frozen, depth.saturating_add(1))?;
    let cell_digest = shape_digest(&payload)?;
    let handle = heap_codec::owned_alloc(&payload, &cell_digest, &logical)?;
    Ok(V::Record(vec![V::Owned(heap_codec::OwnedHandle::from_raw_retained(handle))]))
}

/// Replace every local handle with a portable frozen container.
fn freeze_value(shape: &S, value: &V, depth: usize) -> Result<V, String> {
    check_depth(depth)?;
    if is_carrier(shape) {
        return freeze_handle(carrier_handle(value)?, depth.saturating_add(1));
    }
    let next = depth.saturating_add(1);
    Ok(match (shape, value) {
        (S::Struct { fields, .. }, V::Record(values)) => {
            if fields.len() != values.len() { return Err("frozen struct field count mismatch".into()); }
            let mut out = Vec::with_capacity(values.len());
            for ((_, child), item) in fields.iter().zip(values) { out.push(freeze_value(child, item, next)?); }
            V::Record(out)
        }
        (S::Option(child), V::Some(item)) => V::Some(Box::new(freeze_value(child, item, next)?)),
        (S::Result(ok, _), V::Ok(item)) => V::Ok(Box::new(freeze_value(ok, item, next)?)),
        (S::Result(_, error), V::Err(item)) => V::Err(Box::new(freeze_value(error, item, next)?)),
        (S::Enum { variants, .. }, V::Variant { tag, payload }) => {
            let (_, child) = variants.get(*tag as usize)
                .ok_or("frozen enum has an invalid tag".to_string())?;
            let payload = match (child, payload) {
                (None, None) => None,
                (Some(child), Some(item)) => Some(Box::new(freeze_value(child, item, next)?)),
                _ => return Err("frozen enum payload does not match active variant".into()),
            };
            V::Variant { tag: *tag, payload }
        }
        (S::Array(child, _), V::Array(items)) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items { out.push(freeze_value(child, item, next)?); }
            V::Array(out)
        }
        (S::Slice(child), V::Slice(items)) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items { out.push(freeze_value(child, item, next)?); }
            V::Slice(out)
        }
        (S::Vector(child), V::Vector { elements, capacity }) => {
            let mut out = Vec::with_capacity(elements.len());
            for item in elements { out.push(freeze_value(child, item, next)?); }
            V::Vector { elements: out.into(), capacity: *capacity }
        }
        (S::Map(_), V::Map(entries)) => {
            let (key_shape, value_shape) = shape.map_parts().map_err(|e| e.0)?;
            let mut out = Vec::with_capacity(entries.len());
            for (key, item) in entries.iter() {
                out.push((freeze_value(key_shape, key, next)?, freeze_value(value_shape, item, next)?));
            }
            V::Map(out.into())
        }
        _ => value.clone(),
    })
}

/// Rebuild fresh local handles from frozen containers. `shape` is the logical
/// (pre-freeze) shape; `value` is what the wire decoder produced.
fn thaw_value(shape: &S, value: &V, depth: usize) -> Result<V, String> {
    check_depth(depth)?;
    if is_carrier(shape) {
        let V::Bytes(bytes) = value else { return Err("frozen carrier is not bytes".into()); };
        return thaw_container(bytes, depth.saturating_add(1));
    }
    let next = depth.saturating_add(1);
    Ok(match (shape, value) {
        (S::Struct { fields, .. }, V::Record(values)) => {
            if fields.len() != values.len() { return Err("thawed struct field count mismatch".into()); }
            let mut out = Vec::with_capacity(values.len());
            for ((_, child), item) in fields.iter().zip(values) { out.push(thaw_value(child, item, next)?); }
            V::Record(out)
        }
        (S::Option(child), V::Some(item)) => V::Some(Box::new(thaw_value(child, item, next)?)),
        (S::Result(ok, _), V::Ok(item)) => V::Ok(Box::new(thaw_value(ok, item, next)?)),
        (S::Result(_, error), V::Err(item)) => V::Err(Box::new(thaw_value(error, item, next)?)),
        (S::Enum { variants, .. }, V::Variant { tag, payload }) => {
            let (_, child) = variants.get(*tag as usize)
                .ok_or("thawed enum has an invalid tag".to_string())?;
            let payload = match (child, payload) {
                (None, None) => None,
                (Some(child), Some(item)) => Some(Box::new(thaw_value(child, item, next)?)),
                _ => return Err("thawed enum payload does not match active variant".into()),
            };
            V::Variant { tag: *tag, payload }
        }
        (S::Array(child, _), V::Array(items)) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items { out.push(thaw_value(child, item, next)?); }
            V::Array(out)
        }
        (S::Slice(child), V::Slice(items)) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items { out.push(thaw_value(child, item, next)?); }
            V::Slice(out)
        }
        (S::Vector(child), V::Vector { elements, capacity }) => {
            let mut out = Vec::with_capacity(elements.len());
            for item in elements { out.push(thaw_value(child, item, next)?); }
            V::Vector { elements: out.into(), capacity: *capacity }
        }
        (S::Map(_), V::Map(entries)) => {
            let (key_shape, value_shape) = shape.map_parts().map_err(|e| e.0)?;
            let mut out = Vec::with_capacity(entries.len());
            for (key, item) in entries.iter() {
                out.push((thaw_value(key_shape, key, next)?, thaw_value(value_shape, item, next)?));
            }
            V::Map(out.into())
        }
        _ => value.clone(),
    })
}

pub fn freeze(shape: &S, value: &V) -> Result<(S, V), String> {
    Ok((wire_shape(shape), freeze_value(shape, value, 0)?))
}
pub fn thaw(shape: &S, value: &V) -> Result<V, String> {
    thaw_value(shape, value, 0)
}
/// Human-facing output (host JSON, printing): expose the payload shape and
/// logical value behind a handle. Nested carriers are expanded by the caller
/// walking the returned shape, so no static shape has to become recursive.
pub fn logical_cell(handle: u64) -> Result<(S, V), String> {
    let (shape, _, value) = heap_codec::owned_cell(handle)?;
    Ok((shape.as_ref().clone(), value))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn carrier() -> S {
        S::Struct {
            name: format!("{CARRIER_PREFIX}test_carrier"),
            fields: vec![("__cel_heap_bytes".into(), S::U64)],
        }
    }
    /// enum Chain { End, Link(Node) }; struct Node { v: u64, next: Owned<Chain> }
    fn chain_shape() -> S {
        S::Enum {
            name: "Chain".into(),
            variants: vec![
                ("End".into(), None),
                ("Link".into(), Some(S::Struct {
                    name: "Node".into(),
                    fields: vec![("v".into(), S::U64), ("next".into(), carrier())],
                })),
            ],
        }
    }
    fn link(value: u64, tail: u64) -> V {
        V::Variant {
            tag: 1,
            payload: Some(Box::new(V::Record(vec![
                V::U64(value),
                V::Record(vec![V::U64(tail)]),
            ]))),
        }
    }
    fn alloc(payload: &S, value: &V) -> u64 {
        heap_codec::owned_alloc(payload, &shape_digest(payload).unwrap(), value).unwrap()
    }
    fn handle_of(value: &V) -> u64 {
        let V::Record(fields) = value else { panic!("{value:?}") };
        match fields.as_slice() {
            [V::Owned(handle)] => handle.raw(),
            [V::U64(handle)] => *handle,
            _ => panic!("{value:?}"),
        }
    }

    #[test]
    fn freezing_has_a_stack_safe_depth_bound() {
        assert!(freeze_value(&S::U64, &V::U64(1), MAX_FREEZE_DEPTH + 1).is_err());
        assert!(thaw_value(&S::U64, &V::U64(1), MAX_FREEZE_DEPTH + 1).is_err());
        assert!(freeze_value(&S::U64, &V::U64(1), MAX_FREEZE_DEPTH).is_ok());
        assert!(thaw_value(&S::U64, &V::U64(1), MAX_FREEZE_DEPTH).is_ok());
    }

    #[test]
    fn ordinary_wire_encoding_is_byte_identical() {
        let shape = S::Result(Box::new(S::U64), Box::new(S::HeapText));
        let value = V::Ok(Box::new(V::U64(42)));
        let descriptor = value_wire::descriptor(&shape).unwrap();
        assert!(!descriptor_has_carrier(&descriptor));
        let legacy = value_wire::encode_described(&shape, &descriptor, &value).unwrap();
        assert_eq!(value_wire::encode(&shape, &value).unwrap(), legacy);
        assert_eq!(value_wire::decode(&shape, &legacy).unwrap(), value);
    }

    #[test]
    fn nested_chain_freezes_and_thaws_into_fresh_handles() {
        let payload = chain_shape();
        let tail = alloc(&payload, &V::Variant { tag: 0, payload: None });
        let head = alloc(&payload, &link(9, tail));
        let logical = V::Record(vec![V::U64(head)]);
        let shape = S::Result(Box::new(carrier()), Box::new(S::HeapText));
        let value = V::Ok(Box::new(logical));

        let bytes = value_wire::encode(&shape, &value).unwrap();
        let V::Ok(decoded) = value_wire::decode(&shape, &bytes).unwrap() else { panic!("decode") };
        let fresh_head = handle_of(&decoded);
        assert_ne!(fresh_head, head, "thaw must mint a receiver-local handle");

        let (_, _, rebuilt) = heap_codec::owned_cell(fresh_head).unwrap();
        let V::Variant { tag: 1, payload: Some(node) } = rebuilt else { panic!("{rebuilt:?}") };
        let V::Record(fields) = node.as_ref() else { panic!() };
        assert_eq!(fields[0], V::U64(9));
        let fresh_tail = handle_of(&fields[1]);
        assert_ne!(fresh_tail, tail);
        let (_, _, tail_value) = heap_codec::owned_cell(fresh_tail).unwrap();
        assert_eq!(tail_value, V::Variant { tag: 0, payload: None });

        // The original handles are still valid: freezing is a snapshot, not a move.
        let (_, _, original) = heap_codec::owned_cell(head).unwrap();
        let V::Variant { payload: Some(node), .. } = original else { panic!() };
        let V::Record(fields) = node.as_ref() else { panic!() };
        assert_eq!(handle_of(&fields[1]), tail);
    }

    #[test]
    fn frozen_container_is_shape_checked_and_tamper_evident() {
        let payload = chain_shape();
        let tail = alloc(&payload, &V::Variant { tag: 0, payload: None });
        let head = alloc(&payload, &link(9, tail));
        let shape = S::Result(Box::new(carrier()), Box::new(S::HeapText));
        let value = V::Ok(Box::new(V::Record(vec![V::U64(head)])));

        let (wire_shape, wire_value) = freeze(&shape, &value).unwrap();
        let descriptor = value_wire::descriptor(&wire_shape).unwrap();
        let V::Ok(inner) = &wire_value else { panic!() };
        let V::Bytes(container) = inner.as_ref() else { panic!("{wire_value:?}") };
        assert_eq!(&container[..4], MAGIC);

        for damaged in [b"XXXX".to_vec(), {
            let mut broken = container.to_vec();
            broken[12] ^= 0xff; // corrupt the embedded shape name
            broken
        }] {
            let tampered = V::Ok(Box::new(V::Bytes(damaged.into())));
            let bytes = value_wire::encode_described(&wire_shape, &descriptor, &tampered).unwrap();
            assert!(value_wire::decode(&shape, &bytes).is_err(), "tampered container was accepted");
        }
    }
}
