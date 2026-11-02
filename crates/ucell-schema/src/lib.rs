//! Canonical, bounded, platform-independent Actor state and wire values.
//! This is a provisional schema representation; it is not the frozen ARB wire ABI.
use std::collections::BTreeMap;
pub mod async_snapshot;
pub use async_snapshot::AsyncActorSnapshotContract;
pub mod async_directory;
pub use async_directory::AsyncActorDirectory;
pub mod async_state_patch;
pub use async_state_patch::{AsyncStatePatchPlan,FieldPatch,PatchOp,PatchInput};
pub mod async_patch_directory;
pub use async_patch_directory::AsyncStatePatchDirectory;

pub const MAX_DEPTH: usize = 32;
pub const MAX_FIELDS: usize = 4096;
pub const MAX_BYTES: usize = 16 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    Null,
    Bool(bool),
    I64(i64),
    U64(u64),
    Text(String),
    Bytes(Vec<u8>),
    Array(Vec<Value>),
    Record(BTreeMap<u32, Value>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind { Bool, I64, U64, Text, Bytes, Array, Record }

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Field {
    pub id: u32,
    pub name: String,
    pub kind: Kind,
    pub default: Option<Value>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Schema {
    /// Explicit, stable logical identity, not inferred from module symbols.
    pub type_id: u128,
    pub version: u32,
    pub fields: Vec<Field>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    Invalid, Truncated, Limit, DuplicateField(u32), MissingField(u32),
    WrongType(u32), WrongIdentity, Incompatible(u32), TrailingData,
}

fn write(out: &mut Vec<u8>, input: &[u8]) -> Result<(), Error> {
    if out.len().checked_add(input.len()).is_none_or(|len| len > MAX_BYTES) {
        return Err(Error::Limit);
    }
    out.extend_from_slice(input);
    Ok(())
}
fn number(out: &mut Vec<u8>, x: u32) -> Result<(), Error> { write(out, &x.to_le_bytes()) }
fn checked_len(len: usize) -> Result<u32, Error> {
    u32::try_from(len).map_err(|_| Error::Limit)
}
fn encode_into(v: &Value, out: &mut Vec<u8>, depth: usize) -> Result<(), Error> {
    if depth > MAX_DEPTH { return Err(Error::Limit); }
    match v {
        Value::Null => write(out, &[0]),
        Value::Bool(v) => write(out, &[1, u8::from(*v)]),
        Value::I64(v) => { write(out, &[2])?; write(out, &v.to_le_bytes()) },
        Value::U64(v) => { write(out, &[3])?; write(out, &v.to_le_bytes()) },
        Value::Text(v) => {
            write(out, &[4])?;
            number(out, checked_len(v.len())?)?;
            write(out, v.as_bytes())
        }
        Value::Bytes(v) => {
            write(out, &[5])?;
            number(out, checked_len(v.len())?)?;
            write(out, v)
        }
        Value::Array(v) => {
            if v.len() > MAX_FIELDS { return Err(Error::Limit); }
            write(out, &[6])?;
            number(out, checked_len(v.len())?)?;
            for item in v { encode_into(item, out, depth + 1)?; }
            Ok(())
        }
        Value::Record(v) => {
            if v.len() > MAX_FIELDS { return Err(Error::Limit); }
            write(out, &[7])?;
            number(out, checked_len(v.len())?)?;
            for (id, item) in v {
                number(out, *id)?;
                encode_into(item, out, depth + 1)?;
            }
            Ok(())
        }
    }
}

/// Compute the exact canonical wire length without allocating a
/// serialized copy. Checks the same depth, array, field and maximum byte
/// bounds as encode(). This is suitable for Actor migration admission.
pub fn encoded_size(value:&Value)->Result<usize,Error>{
    fn add(a:usize,b:usize)->Result<usize,Error>{
        let result=a.checked_add(b).ok_or(Error::Limit)?;
        if result>MAX_BYTES {return Err(Error::Limit);}
        Ok(result)
    }
    fn walk(value:&Value,depth:usize)->Result<usize,Error>{
        if depth>MAX_DEPTH {return Err(Error::Limit);}
        match value {
            Value::Null=>Ok(1),
            Value::Bool(_)=>Ok(2),
            Value::I64(_)|Value::U64(_)=>Ok(9),
            Value::Text(value)=>{
                checked_len(value.len())?;
                add(5,value.len())
            }
            Value::Bytes(value)=>{
                checked_len(value.len())?;
                add(5,value.len())
            }
            Value::Array(values)=>{
                if values.len()>MAX_FIELDS{return Err(Error::Limit);}
                let mut size=5;
                for value in values{
                    size=add(size,walk(value,depth+1)?)?;
                }
                Ok(size)
            }
            Value::Record(values)=>{
                if values.len()>MAX_FIELDS{return Err(Error::Limit);}
                let mut size=5;
                for value in values.values(){
                    size=add(add(size,4)?,walk(value,depth+1)?)?;
                }
                Ok(size)
            }
        }
    }
    walk(value,0)
}

pub fn encode(v: &Value) -> Result<Vec<u8>, Error> {
    let mut out = Vec::new();
    encode_into(v, &mut out, 0)?;
    Ok(out)
}

struct Reader<'a> { input: &'a [u8], offset: usize }
impl<'a> Reader<'a> {
    fn take(&mut self, count: usize) -> Result<&'a [u8], Error> {
        let end = self.offset.checked_add(count).ok_or(Error::Limit)?;
        let bytes = self.input.get(self.offset..end).ok_or(Error::Truncated)?;
        self.offset = end;
        Ok(bytes)
    }
    fn u32(&mut self) -> Result<u32, Error> {
        let bytes: [u8; 4] = self.take(4)?.try_into().map_err(|_| Error::Truncated)?;
        Ok(u32::from_le_bytes(bytes))
    }
    fn value(&mut self, depth: usize) -> Result<Value, Error> {
        if depth > MAX_DEPTH { return Err(Error::Limit); }
        let tag = self.take(1)?[0];
        match tag {
            0 => Ok(Value::Null),
            1 => match self.take(1)?[0] {
                0 => Ok(Value::Bool(false)),
                1 => Ok(Value::Bool(true)),
                _ => Err(Error::Invalid),
            },
            2 => Ok(Value::I64(i64::from_le_bytes(self.take(8)?.try_into().map_err(|_| Error::Truncated)?))),
            3 => Ok(Value::U64(u64::from_le_bytes(self.take(8)?.try_into().map_err(|_| Error::Truncated)?))),
            4 => {
                let len = self.u32()? as usize;
                let s = std::str::from_utf8(self.take(len)?).map_err(|_| Error::Invalid)?;
                Ok(Value::Text(s.to_owned()))
            }
            5 => {
                let len = self.u32()? as usize;
                Ok(Value::Bytes(self.take(len)?.to_vec()))
            }
            6 => {
                let len = self.u32()? as usize;
                if len > MAX_FIELDS { return Err(Error::Limit); }
                let mut result = Vec::with_capacity(len);
                for _ in 0..len { result.push(self.value(depth + 1)?); }
                Ok(Value::Array(result))
            }
            7 => {
                let len = self.u32()? as usize;
                if len > MAX_FIELDS { return Err(Error::Limit); }
                let mut result = BTreeMap::new();
                for _ in 0..len {
                    let id = self.u32()?;
                    if result.contains_key(&id) { return Err(Error::DuplicateField(id)); }
                    result.insert(id, self.value(depth + 1)?);
                }
                Ok(Value::Record(result))
            }
            _ => Err(Error::Invalid),
        }
    }
}

pub fn decode(bytes: &[u8]) -> Result<Value, Error> {
    if bytes.len() > MAX_BYTES { return Err(Error::Limit); }
    let mut reader = Reader { input: bytes, offset: 0 };
    let value = reader.value(0)?;
    if reader.offset != bytes.len() { return Err(Error::TrailingData); }
    // Canonical input: enforce strictly ascending record field ids by re-encoding.
    if encode(&value)? != bytes { return Err(Error::Invalid); }
    Ok(value)
}

fn kind_matches(v: &Value, kind: Kind) -> bool {
    matches!((v, kind),
        (Value::Bool(_), Kind::Bool) |
        (Value::I64(_), Kind::I64) |
        (Value::U64(_), Kind::U64) |
        (Value::Text(_), Kind::Text) |
        (Value::Bytes(_), Kind::Bytes) |
        (Value::Array(_), Kind::Array) |
        (Value::Record(_), Kind::Record))
}

impl Schema {
    /// Validate the schema declaration independently from a particular
    /// state/argument value. Required (non-defaulted) fields remain legal.
    pub fn validate_definition(&self) -> Result<(), Error> {
        if self.version == 0 || self.type_id == 0 { return Err(Error::Invalid); }
        if self.fields.len() > MAX_FIELDS { return Err(Error::Limit); }
        let mut definitions = BTreeMap::new();
        for field in &self.fields {
            if field.id == 0 { return Err(Error::Invalid); }
            if definitions.insert(field.id, field).is_some() {
                return Err(Error::DuplicateField(field.id));
            }
            if let Some(default) = &field.default {
                if !kind_matches(default, field.kind) {
                    return Err(Error::WrongType(field.id));
                }
            }
        }
        Ok(())
    }
    pub fn validate(&self, value: &Value) -> Result<(), Error> {
        self.validate_definition()?;
        let Value::Record(record) = value else { return Err(Error::Invalid); };
        let mut definitions = BTreeMap::new();
        for field in &self.fields { definitions.insert(field.id, field); }
        for field in &self.fields {
            match record.get(&field.id) {
                Some(value) if kind_matches(value, field.kind) => {},
                Some(_) => return Err(Error::WrongType(field.id)),
                None if field.default.is_some() => {},
                None => return Err(Error::MissingField(field.id)),
            }
        }
        for id in record.keys() {
            if !definitions.contains_key(id) { return Err(Error::Incompatible(*id)); }
        }
        Ok(())
    }

    /// Convert any valid record into the complete canonical in-memory
    /// representation, filling all omitted defaulted fields. Host state
    /// must be stored in this materialized form; guests may not interpret
    /// absent defaulted fields as uninitialized memory or invalid state.
    pub fn materialize(&self, input: &Value) -> Result<Value, Error> {
        self.validate(input)?;
        let Value::Record(record) = input else { return Err(Error::Invalid); };
        let mut completed = record.clone();
        for field in &self.fields {
            if let std::collections::btree_map::Entry::Vacant(entry) =
                completed.entry(field.id)
            {
                let Some(default) = &field.default else {
                    return Err(Error::MissingField(field.id));
                };
                entry.insert(default.clone());
            }
        }
        let output = Value::Record(completed);
        self.validate(&output)?;
        Ok(output)
    }

    /// Strict, explicit field-number-preserving translation. Removed fields are
    /// rejected rather than silently dropping live state.
    pub fn adapt(&self, target: &Schema, source: &Value) -> Result<Value, Error> {
        if self.type_id != target.type_id { return Err(Error::WrongIdentity); }
        if target.version < self.version { return Err(Error::Incompatible(0)); }
        self.validate(source)?;
        let Value::Record(old) = source else { return Err(Error::Invalid); };
        // Validate once, then build a log-time target field index.
        // Repeated .iter().find() for every state field was quadratic.
        target.validate_definition()?;
        let target_fields: BTreeMap<u32,&Field> =
            target.fields.iter().map(|field|(field.id,field)).collect();
        let mut next = BTreeMap::new();
        for (id, value) in old {
            let field=target_fields.get(id).ok_or(Error::Incompatible(*id))?;
            if !kind_matches(value, field.kind) { return Err(Error::Incompatible(*id)); }
            next.insert(*id, value.clone());
        }
        for field in &target.fields {
            if let std::collections::btree_map::Entry::Vacant(entry) = next.entry(field.id) {
                entry.insert(field.default.clone().ok_or(Error::MissingField(field.id))?);
            }
        }
        let migrated = Value::Record(next);
        target.validate(&migrated)?;
        Ok(migrated)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn encoded_size_matches_actual_wire_bytes_without_serializing(){
        let cases=[
            Value::Null, Value::Bool(true), Value::I64(-42), Value::U64(123),
            Value::Text("中文".into()), Value::Bytes(vec![0,1,255]),
            Value::Array(vec![Value::Null,Value::Bool(false)]),
            Value::Record(BTreeMap::from([
                (2,Value::Array(vec![Value::I64(5)])),
                (8,Value::Text("hello".into()))
            ])),
        ];
        for value in &cases {
            assert_eq!(encoded_size(value).unwrap(),encode(value).unwrap().len());
        }
        let oversized=Value::Bytes(vec![0;MAX_BYTES]);
        assert_eq!(encoded_size(&oversized),Err(Error::Limit));
        assert_eq!(encode(&oversized),Err(Error::Limit));
    }
    #[test]
    fn encoded_size_rejects_excess_depth_and_fields(){
        let mut value=Value::Null;
        for _ in 0..MAX_DEPTH+1 {value=Value::Array(vec![value]);}
        assert_eq!(encoded_size(&value),Err(Error::Limit));
        let too_many=Value::Array(vec![Value::Null;MAX_FIELDS+1]);
        assert_eq!(encoded_size(&too_many),Err(Error::Limit));
    }
    #[test]
    fn canonical_round_trip() {
        let value = Value::Record(BTreeMap::from([
            (2, Value::Text("你好".into())), (9, Value::Array(vec![Value::I64(-7)]))
        ]));
        assert_eq!(decode(&encode(&value).unwrap()).unwrap(), value);
    }
    #[test]
    fn duplicate_and_unsorted_rejected() {
        let unsorted = [7, 2, 0, 0, 0, 2, 0, 0, 0, 0, 1, 0, 0, 0, 0];
        assert_eq!(decode(&unsorted), Err(Error::Invalid));
    }
    #[test]
    fn materializes_optional_fields_into_canonical_state() {
        let schema = Schema { type_id: 7, version: 1, fields: vec![
            Field { id: 1, name: "gold".into(), kind: Kind::I64, default: None },
            Field { id: 2, name: "energy".into(), kind: Kind::U64,
                default: Some(Value::U64(100)) },
        ] };
        let input = Value::Record(BTreeMap::from([(1, Value::I64(5))]));
        assert_eq!(schema.materialize(&input).unwrap(),
            Value::Record(BTreeMap::from([
                (1,Value::I64(5)), (2,Value::U64(100))
            ])));
    }
    #[test]
    fn additive_defaults_without_loss() {
        let v1 = Schema { type_id: 7, version: 1, fields: vec![
            Field { id: 1, name: "gold".into(), kind: Kind::I64, default: None },
        ]};
        let v2 = Schema { type_id: 7, version: 2, fields: vec![
            v1.fields[0].clone(),
            Field { id: 2, name: "energy".into(), kind: Kind::U64, default: Some(Value::U64(100)) },
        ]};
        let old = Value::Record(BTreeMap::from([(1, Value::I64(22))]));
        let new = v1.adapt(&v2, &old).unwrap();
        assert_eq!(new, Value::Record(BTreeMap::from([(1, Value::I64(22)), (2, Value::U64(100))])));
        assert!(v2.adapt(&v1, &new).is_err());
    }
}
