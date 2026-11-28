use ucell_table::snapshots::{Condition, Error, Row, SnapshotTable};
use ucellc_mir::sum_layout::Value;

const MAX_KEY: usize = 4096;
const MAX_PAYLOAD: usize = 512 * 1024;
const MAX_BATCH: usize = 256;

pub(super) fn create(args: &[Value]) -> Result<SnapshotTable, String> {
    let [Value::U64(rows @ 1..=1_048_576), Value::U64(bytes @ 1..=67_108_864)] = args else {
        return Err("table needs 1..1048576 rows and 1..67108864 bytes".into());
    };
    Ok(SnapshotTable::new(
        32.min(*rows as usize),
        *rows as usize,
        *bytes as usize,
    ))
}
fn bytes(v: &Value, limit: usize) -> Result<&[u8], String> {
    match v {
        Value::Bytes(b) if b.len() <= limit => Ok(b),
        _ => Err("expected Binary within table byte limit".into()),
    }
}
fn take_bytes(v: &mut Value) -> Box<[u8]> {
    let Value::Bytes(b) = v else {
        unreachable!("validated binary");
    };
    std::mem::take(b).into_vec().into_boxed_slice()
}
fn message(e: Error) -> String {
    match e {
        Error::Full => "table entry limit reached",
        Error::ByteLimit => "table byte limit reached",
        Error::VersionExhausted => "table revisions exhausted",
        Error::Overflow => "table counter overflow",
        Error::InvalidCounter => "expected an existing eight-byte big-endian i64 counter",
    }
    .into()
}
fn snapshot(row: Option<Row>, versioned: bool) -> Value {
    row.map_or(Value::None, |r| {
        let value = Value::Bytes(r.bytes.to_vec().into());
        Value::Some(Box::new(if versioned {
            Value::Record(vec![Value::U64(r.version), value])
        } else {
            value
        }))
    })
}
pub(super) fn execute(
    table: &SnapshotTable,
    op: &str,
    args: &mut [Value],
) -> Result<Value, String> {
    use Value::{Bool, Vector, I64, U64};
    Ok(match (op, args) {
        ("get" | "get_versioned", [key]) => {
            snapshot(table.get(bytes(key, MAX_KEY)?), op == "get_versioned")
        }
        ("put" | "put_if_absent", [key, value]) => {
            bytes(key, MAX_KEY)?;
            bytes(value, MAX_PAYLOAD)?;
            let condition = if op == "put" {
                Condition::Any
            } else {
                Condition::Absent
            };
            Bool(
                table
                    .put(take_bytes(key), take_bytes(value), condition)
                    .map_err(message)?,
            )
        }
        ("compare_exchange", [key, U64(version), value]) => {
            bytes(key, MAX_KEY)?;
            bytes(value, MAX_PAYLOAD)?;
            Bool(
                table
                    .put(
                        take_bytes(key),
                        take_bytes(value),
                        Condition::Version(*version),
                    )
                    .map_err(message)?,
            )
        }
        ("remove", [key]) => Bool(table.remove(bytes(key, MAX_KEY)?, None)),
        ("init_counter", [key, I64(initial)]) => {
            bytes(key, MAX_KEY)?;
            Bool(
                table
                    .put(
                        take_bytes(key),
                        Box::new(initial.to_be_bytes()),
                        Condition::Absent,
                    )
                    .map_err(message)?,
            )
        }
        ("get_counter", [key]) => match table.get(bytes(key, MAX_KEY)?) {
            Some(r) => Value::Some(Box::new(I64(r.counter().map_err(message)?))),
            None => Value::None,
        },
        ("remove_if_version", [key, U64(version)]) => {
            Bool(table.remove(bytes(key, MAX_KEY)?, Some(*version)))
        }
        ("update_counter", [key, I64(delta)]) => I64(table
            .update_counter(bytes(key, MAX_KEY)?, *delta)
            .map_err(message)?),
        ("get_many", [Vector { elements: keys, .. }]) if keys.len() <= MAX_BATCH => {
            let mut remaining = MAX_PAYLOAD;
            let mut elements = Vec::with_capacity(keys.len());
            for key in keys {
                let row = table.get(bytes(key, MAX_KEY)?);
                remaining = remaining
                    .checked_sub(row.as_ref().map_or(0, |r| r.bytes.len()))
                    .ok_or("batch reply exceeds 512 KiB")?;
                elements.push(snapshot(row, false));
            }
            Vector {
                capacity: elements.len(),
                elements,
            }
        }
        (
            "put_many",
            [Vector { elements: keys, .. }, Vector {
                elements: values, ..
            }],
        ) if keys.len() == values.len() && keys.len() <= MAX_BATCH => {
            let mut remaining = MAX_PAYLOAD;
            for (k, v) in keys.iter().zip(values.iter()) {
                remaining = remaining
                    .checked_sub(bytes(k, MAX_KEY)?.len() + bytes(v, MAX_PAYLOAD)?.len())
                    .ok_or("batch input exceeds 512 KiB")?;
            }
            let mut count = 0;
            for (k, v) in keys.iter_mut().zip(values.iter_mut()) {
                match table.put(take_bytes(k), take_bytes(v), Condition::Any) {
                    Ok(_) => count += 1,
                    Err(Error::Full | Error::ByteLimit) => break,
                    Err(e) => return Err(message(e)),
                }
            }
            U64(count)
        }
        _ => return Err("invalid shared table arguments or batch size (maximum 256 keys)".into()),
    })
}
