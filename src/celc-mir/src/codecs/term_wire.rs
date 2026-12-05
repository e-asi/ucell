//! UCT version 1. Nodes are in preorder. A Map stores an atom node before each value.
//! The host sees plain tokens, so no executor-specific Heap handle crosses this ABI.
use super::MAX_BYTES;
use crate::sum_layout::{AtomId, FloatValue, Value, WideValue, MAX_ATOM_BYTES};
use std::collections::{HashMap, HashSet};

const MAGIC: &[u8; 4] = b"UCT\x01";
const MAX_DEPTH: usize = 32;
pub(super) const MAX_NODES: usize = 4096;
const MAX_ALLOWED: usize = 256;
const DEFAULT_ATOMS: &[&str] = &["nil", "true", "false", "ok", "error", "undefined"];

// Enforce the same arity, ordering, key uniqueness and limits on both paths,
// including direct calls to the token primitives.
struct Container {
    remaining: usize,
    keys: Option<HashSet<AtomId>>,
}
#[derive(Default)]
struct Tree {
    stack: Vec<Container>,
    nodes: usize,
}
impl Tree {
    fn push(&mut self, tag: u8, count: u64, atom: Option<&AtomId>) -> Result<(), String> {
        while self.stack.last().is_some_and(|c| c.remaining == 0) {
            self.stack.pop();
        }
        if self.stack.len() > MAX_DEPTH || self.nodes >= MAX_NODES {
            return Err("Term exceeds depth 32 or 4096 nodes".into());
        }
        if let Some(parent) = self.stack.last_mut() {
            if let Some(keys) = &mut parent.keys {
                if parent.remaining % 2 == 0
                    && (tag != 5 || !atom.is_some_and(|key| keys.insert(*key)))
                {
                    return Err("Term Map needs distinct atom keys".into());
                }
            }
            parent.remaining -= 1;
        } else if self.nodes != 0 {
            return Err("trailing Term data".into());
        }
        self.nodes += 1;
        if matches!(tag, 8..=10) {
            let children = count
                .checked_mul(if tag == 10 { 2 } else { 1 })
                .filter(|&n| n <= (MAX_NODES - self.nodes) as u64)
                .ok_or("Term container exceeds node limit")?;
            if children != 0 {
                self.stack.push(Container {
                    remaining: children as usize,
                    keys: (tag == 10).then(HashSet::new),
                });
            }
        }
        Ok(())
    }
    fn finish(self) -> Result<(), String> {
        if self.nodes == 0 || self.stack.iter().any(|c| c.remaining != 0) {
            Err("truncated Term tree".into())
        } else {
            Ok(())
        }
    }
}

fn append(out: &mut Vec<u8>, bytes: &[u8]) -> Result<(), String> {
    if bytes.len() > MAX_BYTES - out.len() {
        return Err("Term encoding exceeds 512 KiB".into());
    }
    out.extend_from_slice(bytes);
    Ok(())
}
pub(super) fn encode(tokens: &[Value]) -> Result<Vec<u8>, String> {
    if tokens.len() > MAX_NODES {
        return Err("Term exceeds 4096 nodes".into());
    }
    let mut out = MAGIC.to_vec();
    let mut tree = Tree::default();
    for token in tokens {
        let original = match token {
            Value::Ok(original) => original,
            Value::Err(extra) => {
                let tag = encode_extra(extra, &mut out)?;
                tree.push(tag, 0, None)?;
                continue;
            }
            _ => return Err("expected Term token".into()),
        };
        let Value::Record(fields) = original.as_ref() else {
            return Err("expected Term fields".into());
        };
        let [Value::U64(tag), Value::U64(n), Value::I64(i), Value::Float(FloatValue::F64(bits)), Value::Atom(atom), Value::Text(text), Value::Bytes(bin)] =
            fields.as_slice()
        else {
            return Err("expected typed Term token".into());
        };
        let tag = u8::try_from(*tag).map_err(|_| "invalid Term tag")?;
        tree.push(tag, *n, Some(atom))?;
        append(&mut out, &[tag])?;
        match tag {
            0 => {}
            1 if *n <= 1 => append(&mut out, &[*n as u8])?,
            2 => append(&mut out, &i.to_le_bytes())?,
            3 => append(&mut out, &n.to_le_bytes())?,
            4 => append(&mut out, &bits.to_le_bytes())?,
            5..=7 => {
                let bytes = match tag {
                    5 => atom.as_bytes(),
                    6 => text.as_bytes(),
                    _ => bin,
                };
                if tag == 5 && bytes.len() > MAX_ATOM_BYTES {
                    return Err("Term atom exceeds 255 bytes".into());
                }
                let length = u32::try_from(bytes.len()).map_err(|_| "Term content too large")?;
                append(&mut out, &length.to_le_bytes())?;
                append(&mut out, bytes)?;
            }
            8..=10 => append(&mut out, &(*n as u32).to_le_bytes())?,
            _ => return Err("invalid Term tag or boolean".into()),
        }
    }
    tree.finish()?;
    Ok(out)
}

fn take<'a>(input: &mut &'a [u8], n: usize) -> Result<&'a [u8], String> {
    let (value, tail) = input.split_at_checked(n).ok_or("truncated Term bytes")?;
    *input = tail;
    Ok(value)
}
fn word<const N: usize>(input: &mut &[u8]) -> Result<[u8; N], String> {
    Ok(take(input, N)?.try_into().unwrap())
}

// Extended tokens use one of two inline tuples. Only the selected payload is written.
// Keeping the tuple alternatives separate fits the Cranelift 16-slot value ABI.
fn encode_extra(extra: &Value, out: &mut Vec<u8>) -> Result<u8, String> {
    use Value::{Char, Float, Wide, I64, U64};
    let (narrow, fields) = match extra {
        Value::Ok(tuple) => (true, tuple.as_ref()),
        Value::Err(tuple) => (false, tuple.as_ref()),
        _ => return Err("expected typed numeric Term token".into()),
    };
    let Value::Record(fields) = fields else {
        return Err("expected numeric Term fields".into());
    };
    let Some(U64(kind)) = fields.first() else {
        return Err("missing numeric Term tag".into());
    };
    let tag = u8::try_from(*kind).map_err(|_| "invalid numeric Term tag")?;
    let slot = match tag {
        11..=16 if narrow && fields.len() == 7 => usize::from(tag - 10),
        17..=20 if !narrow && fields.len() == 5 => usize::from(tag - 16),
        _ => return Err("invalid numeric Term token".into()),
    };
    append(out, &[tag])?;
    let range = "narrow Term integer out of range";
    match (tag, &fields[slot]) {
        (11, I64(n)) => append(out, &i8::try_from(*n).map_err(|_| range)?.to_le_bytes())?,
        (12, U64(n)) => append(out, &u8::try_from(*n).map_err(|_| range)?.to_le_bytes())?,
        (13, I64(n)) => append(out, &i16::try_from(*n).map_err(|_| range)?.to_le_bytes())?,
        (14, U64(n)) => append(out, &u16::try_from(*n).map_err(|_| range)?.to_le_bytes())?,
        (15, I64(n)) => append(out, &i32::try_from(*n).map_err(|_| range)?.to_le_bytes())?,
        (16, U64(n)) => append(out, &u32::try_from(*n).map_err(|_| range)?.to_le_bytes())?,
        (17, Wide(WideValue::I128(n))) => append(out, &n.to_le_bytes())?,
        (18, Wide(WideValue::U128(n))) => append(out, &n.to_le_bytes())?,
        (19, Float(FloatValue::F32(bits))) => append(out, &bits.to_le_bytes())?,
        (20, Char(c)) => append(out, &u32::from(*c).to_le_bytes())?,
        _ => return Err("numeric Term payload does not match its tag".into()),
    }
    Ok(tag)
}

fn decode_extra(tag: u8, input: &mut &[u8]) -> Result<Value, String> {
    use Value::{Char, Float, Record, Wide, I64, U64};
    let kind = U64(tag.into());
    let tuple = if tag <= 16 {
        let mut fields = vec![kind, I64(0), U64(0), I64(0), U64(0), I64(0), U64(0)];
        fields[usize::from(tag - 10)] = match tag {
            11 => I64(i8::from_le_bytes(word(input)?).into()),
            12 => U64(u8::from_le_bytes(word(input)?).into()),
            13 => I64(i16::from_le_bytes(word(input)?).into()),
            14 => U64(u16::from_le_bytes(word(input)?).into()),
            15 => I64(i32::from_le_bytes(word(input)?).into()),
            16 => U64(u32::from_le_bytes(word(input)?).into()),
            _ => return Err("invalid narrow Term tag".into()),
        };
        Value::Ok(Box::new(Record(fields)))
    } else {
        let mut fields = vec![
            kind,
            Wide(WideValue::I128(0)),
            Wide(WideValue::U128(0)),
            Float(FloatValue::F32(0)),
            Char('\0'),
        ];
        fields[usize::from(tag - 16)] = match tag {
            17 => Wide(WideValue::I128(i128::from_le_bytes(word(input)?))),
            18 => Wide(WideValue::U128(u128::from_le_bytes(word(input)?))),
            19 => Float(FloatValue::F32(u32::from_le_bytes(word(input)?))),
            20 => Char(
                char::from_u32(u32::from_le_bytes(word(input)?))
                    .ok_or("invalid Unicode scalar in Term char")?,
            ),
            _ => return Err("invalid wide Term tag".into()),
        };
        Value::Err(Box::new(Record(fields)))
    };
    Ok(Value::Err(Box::new(tuple)))
}
pub(super) fn decode(input: &[u8], allowed: &[Value]) -> Result<Value, String> {
    if input.len() > MAX_BYTES {
        return Err("Term encoding exceeds 512 KiB".into());
    }
    let mut input = input
        .strip_prefix(MAGIC)
        .ok_or("unknown Term format or version")?;
    if allowed.len() > MAX_ALLOWED {
        return Err("Term atom allow-list exceeds 256 entries".into());
    }
    // Register built-in atom names only once. Subsequent Term decodes
    // assemble their small allow-list directly from Copy identities.
    static DEFAULT_IDS:std::sync::OnceLock<[AtomId;6]>=std::sync::OnceLock::new();
    let defaults=if let Some(ids)=DEFAULT_IDS.get(){*ids}else{
        let ids=[
            AtomId::try_intern("nil").map_err(|e|e.to_string())?,
            AtomId::try_intern("true").map_err(|e|e.to_string())?,
            AtomId::try_intern("false").map_err(|e|e.to_string())?,
            AtomId::try_intern("ok").map_err(|e|e.to_string())?,
            AtomId::try_intern("error").map_err(|e|e.to_string())?,
            AtomId::try_intern("undefined").map_err(|e|e.to_string())?,
        ];
        let _=DEFAULT_IDS.set(ids);
        ids
    };
    let nil=defaults[0];
    let mut atoms:HashMap<&str,AtomId>=HashMap::with_capacity(DEFAULT_ATOMS.len()+allowed.len());
    atoms.extend(DEFAULT_ATOMS.iter().copied().zip(defaults));
    for atom in allowed {
        let Value::Atom(name) = atom else {
            return Err("expected allowed atom".into());
        };
        atoms.insert(name.as_str(), *name);
    }
    let mut tree = Tree::default();
    let mut tokens = Vec::new();
    while !input.is_empty() {
        let tag = word::<1>(&mut input)?[0];
        if (11..=20).contains(&tag) {
            tree.push(tag, 0, None)?;
            tokens.push(decode_extra(tag, &mut input)?);
            continue;
        }
        let (mut n, mut i, mut bits) = (0, 0, 0);
        let mut atom = nil;
        let mut text = String::new();
        let mut binary = Vec::new();
        match tag {
            0 => {}
            1 => {
                n = word::<1>(&mut input)?[0].into();
                if n > 1 {
                    return Err("invalid Term boolean".into());
                }
            }
            2 => i = i64::from_le_bytes(word(&mut input)?),
            3 => n = u64::from_le_bytes(word(&mut input)?),
            4 => bits = u64::from_le_bytes(word(&mut input)?),
            5..=7 => {
                let len = u32::from_le_bytes(word(&mut input)?) as usize;
                let bytes = take(&mut input, len)?;
                match tag {
                    5 => {
                        if len > MAX_ATOM_BYTES {
                            return Err("Term atom exceeds 255 bytes".into());
                        }
                        let name =
                            std::str::from_utf8(bytes).map_err(|_| "invalid UTF-8 in Term atom")?;
                        atom = atoms
                            .get(name)
                            .ok_or("Term atom outside allow-list")?
                            .to_owned();
                    }
                    6 => {
                        text = std::str::from_utf8(bytes)
                            .map_err(|_| "invalid UTF-8 in Term string")?
                            .to_owned()
                    }
                    _ => binary = bytes.to_vec(),
                }
            }
            8..=10 => n = u32::from_le_bytes(word(&mut input)?).into(),
            _ => return Err("unknown Term tag".into()),
        }
        tree.push(tag, n, Some(&atom))?;
        tokens.push(Value::Ok(Box::new(Value::Record(vec![
            Value::U64(tag.into()),
            Value::U64(n),
            Value::I64(i),
            Value::Float(FloatValue::F64(bits)),
            Value::Atom(atom),
            Value::Text(text),
            Value::Bytes(binary.into()),
        ]))));
    }
    tree.finish()?;
    Ok(Value::Vector {
        capacity: tokens.len(),
        elements: tokens.into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wire(payload: &[u8]) -> Vec<u8> {
        [MAGIC.as_slice(), payload].concat()
    }
    fn roundtrip(bytes: &[u8], atoms: &[Value]) {
        let Value::Vector { elements, .. } = decode(bytes, atoms).unwrap() else {
            panic!()
        };
        assert_eq!(encode(&elements).unwrap(), bytes);
    }
    #[test]
    fn scalar_wire_vectors_preserve_numeric_types_and_float_bits() {
        for (tag, bytes) in [
            (2, i64::MIN.to_le_bytes()),
            (3, u64::MAX.to_le_bytes()),
            (4, (-0.0f64).to_le_bytes()),
            (4, 0x7ff8000000000063u64.to_le_bytes()),
        ] {
            roundtrip(&wire(&[&[tag][..], &bytes].concat()), &[]);
        }
        for p in [
            &[0][..],
            &[1, 0],
            &[1, 1],
            &[5, 2, 0, 0, 0, b'o', b'k'],
            &[6, 2, 0, 0, 0, 0xce, 0xbb],
            &[7, 2, 0, 0, 0, 0, 255],
        ] {
            roundtrip(&wire(p), &[]);
        }
    }
    #[test]
    fn version_lengths_atoms_duplicates_and_trailing_data_are_checked() {
        let custom = wire(&[5, 1, 0, 0, 0, b'x']);
        assert!(decode(&custom, &[]).is_err());
        roundtrip(&custom, &[Value::Atom("x".into())]);
        assert!(decode(
            &wire(&[0]),
            &vec![Value::Atom("ok".into()); MAX_ALLOWED + 1]
        )
        .is_err());
        for bytes in [
            vec![],
            b"UCT\x02\x00".to_vec(),
            wire(&[]),
            wire(&[255]),
            wire(&[0, 0]),
            wire(&[1, 2]),
            wire(&[2, 0]),
            wire(&[6, 1, 0, 0, 0, 0xff]),
            wire(&[7, 255, 255, 255, 255]),
            wire(&[8, 1, 0, 0, 0]),
            wire(&[10, 1, 0, 0, 0, 0, 0]),
            wire(&[
                10, 2, 0, 0, 0, 5, 2, 0, 0, 0, b'o', b'k', 0, 5, 2, 0, 0, 0, b'o', b'k', 0,
            ]),
        ] {
            assert!(decode(&bytes, &[]).is_err(), "{bytes:?}");
        }
    }
    #[test]
    fn extended_scalars_validate_exact_width_bits_and_unicode() {
        let vectors = [
            (11, i8::MIN.to_le_bytes().to_vec()),
            (12, u8::MAX.to_le_bytes().to_vec()),
            (13, i16::MIN.to_le_bytes().to_vec()),
            (14, u16::MAX.to_le_bytes().to_vec()),
            (15, i32::MIN.to_le_bytes().to_vec()),
            (16, u32::MAX.to_le_bytes().to_vec()),
            (17, i128::MIN.to_le_bytes().to_vec()),
            (18, u128::MAX.to_le_bytes().to_vec()),
            (19, (-0.0f32).to_le_bytes().to_vec()),
            (19, 0x7fc0_07b1u32.to_le_bytes().to_vec()),
            (20, u32::from(char::MAX).to_le_bytes().to_vec()),
        ];
        for (tag, payload) in vectors {
            let bytes = wire(&[&[tag], payload.as_slice()].concat());
            roundtrip(&bytes, &[]);
            for end in MAGIC.len() + 1..bytes.len() {
                assert!(decode(&bytes[..end], &[]).is_err(), "truncated tag {tag}");
            }
        }
        for invalid in [0xd800u32, 0xdfff, 0x110000, u32::MAX] {
            assert!(decode(&wire(&[&[20][..], &invalid.to_le_bytes()].concat()), &[]).is_err());
        }
    }
    #[test]
    fn depth_node_and_byte_limits_include_the_root_and_header() {
        let nested = |depth| wire(&[[8, 1, 0, 0, 0].repeat(depth), vec![0]].concat());
        roundtrip(&nested(MAX_DEPTH), &[]);
        assert!(decode(&nested(MAX_DEPTH + 1), &[]).is_err());
        let list = |count: usize| {
            wire(
                &[
                    vec![8],
                    (count as u32).to_le_bytes().to_vec(),
                    vec![0; count],
                ]
                .concat(),
            )
        };
        roundtrip(&list(MAX_NODES - 1), &[]);
        assert!(decode(&list(MAX_NODES), &[]).is_err());
        let size = MAX_BYTES - MAGIC.len() - 5;
        let bin = |size: usize| {
            wire(
                &[
                    vec![7],
                    (size as u32).to_le_bytes().to_vec(),
                    vec![255; size],
                ]
                .concat(),
            )
        };
        roundtrip(&bin(size), &[]);
        assert!(decode(&bin(size + 1), &[]).is_err());
    }
}
