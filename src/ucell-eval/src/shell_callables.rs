//! Schema extension for session-local callable variants. Source type and
//! capture payloads remain fixed; existing tags are remapped by target name.
use super::*;
use ucellc_mir::sum_layout::ValueShape as S;
fn callable(name: &str) -> bool {
    name.starts_with("__ucell_callable_") && !name.ends_with("_env")
}
pub(super) fn compatible(a: &S, b: &S) -> bool {
    if a == b {
        return true;
    }
    match (a, b) {
        (S::Struct { name: a, fields: x }, S::Struct { name: b, fields: y }) => {
            a == b
                && x.len() == y.len()
                && x.iter()
                    .zip(y)
                    .all(|((a, x), (b, y))| a == b && compatible(x, y))
        }
        (
            S::Enum {
                name: a,
                variants: x,
            },
            S::Enum {
                name: b,
                variants: y,
            },
        ) if a == b => {
            let payload = |a: &Option<S>, b: &Option<S>| match (a, b) {
                (Some(a), Some(b)) => compatible(a, b),
                (None, None) => true,
                _ => false,
            };
            if callable(a) {
                x.iter().all(|(name, a)| {
                    name == "Unbound"
                        || y.iter()
                            .find(|(n, _)| n == name)
                            .is_some_and(|(_, b)| payload(a, b))
                })
            } else {
                x.len() == y.len()
                    && x.iter()
                        .zip(y)
                        .all(|((a, x), (b, y))| a == b && payload(x, y))
            }
        }
        (S::Vector(a), S::Vector(b))
        | (S::Map(a), S::Map(b))
        | (S::Slice(a), S::Slice(b))
        | (S::Option(a), S::Option(b)) => compatible(a, b),
        (S::Array(a, x), S::Array(b, y)) => x == y && compatible(a, b),
        (S::Result(a, x), S::Result(b, y)) => compatible(a, b) && compatible(x, y),
        _ => false,
    }
}
pub(super) fn remap(value: &Value, a: &S, b: &S) -> Value {
    if a == b {
        return value.clone();
    }
    match (value, a, b) {
        (Value::Record(values), S::Struct { fields: a, .. }, S::Struct { fields: b, .. }) => {
            Value::Record(
                values
                    .iter()
                    .zip(a.iter().zip(b))
                    .map(|(v, ((_, a), (_, b)))| remap(v, a, b))
                    .collect(),
            )
        }
        (
            Value::Variant { tag, payload },
            S::Enum { variants: a, .. },
            S::Enum { variants: b, .. },
        ) => {
            let (name, old) = &a[*tag as usize];
            let Some((next, (_, new))) = b.iter().enumerate().find(|(_, (n, _))| n == name) else {
                return Value::Variant {
                    tag: u32::MAX,
                    payload: None,
                };
            };
            Value::Variant {
                tag: next as u32,
                payload: payload
                    .as_ref()
                    .map(|v| Box::new(remap(v, old.as_ref().unwrap(), new.as_ref().unwrap()))),
            }
        }
        (Value::Vector { elements, capacity }, S::Vector(a), S::Vector(b)) => Value::Vector {
            elements: elements.iter().map(|v| remap(v, a, b)).collect(),
            capacity: *capacity,
        },
        (Value::Array(v), S::Array(a, _), S::Array(b, _)) => {
            Value::Array(v.iter().map(|v| remap(v, a, b)).collect())
        }
        (Value::Slice(v), S::Slice(a), S::Slice(b)) => {
            Value::Slice(v.iter().map(|v| remap(v, a, b)).collect())
        }
        (Value::Map(v), S::Map(a), S::Map(b)) => {
            let (S::Struct { fields: a, .. }, S::Struct { fields: b, .. }) =
                (a.as_ref(), b.as_ref())
            else {
                unreachable!()
            };
            Value::Map(
                v.iter()
                    .map(|(k, v)| (remap(k, &a[0].1, &b[0].1), remap(v, &a[1].1, &b[1].1)))
                    .collect(),
            )
        }
        (Value::Some(v), S::Option(a), S::Option(b)) => Value::Some(Box::new(remap(v, a, b))),
        (Value::Ok(v), S::Result(a, _), S::Result(b, _)) => Value::Ok(Box::new(remap(v, a, b))),
        (Value::Err(v), S::Result(_, a), S::Result(_, b)) => Value::Err(Box::new(remap(v, a, b))),
        // Absent branches carry no affected payload. Compatibility was checked
        // before entering this routine, and VM admission validates final arguments.
        _ => value.clone(),
    }
}
