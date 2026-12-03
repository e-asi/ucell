//! Ephemeral, Actor-owned dictionary. Access runs under the Actor turn lock.
use std::collections::HashMap;

use celc_mir::sum_layout::{SharedBytes, Value};

const MAX_ENTRIES: usize = 4096;
const MAX_BYTES: usize = 1 << 20;
const MAX_KEY: usize = 4096;
const MAX_VALUE: usize = 512 << 10;

#[derive(Default)]
pub(crate) struct Dictionary {
    entries: HashMap<Box<[u8]>, SharedBytes>,
    bytes: usize,
}

fn binary(value: &Value, limit: usize) -> Result<&[u8], String> {
    match value {
        Value::Bytes(bytes) if bytes.len() <= limit => Ok(bytes.as_slice()),
        _ => Err(format!("expected Binary up to {limit} bytes")),
    }
}

fn option(value: Option<SharedBytes>) -> Value {
    value.map_or(Value::None, |bytes| Value::Some(Box::new(Value::Bytes(bytes))))
}

fn pair(key: Vec<u8>, value: SharedBytes) -> Value {
    Value::Record(vec![Value::bytes(key), Value::Bytes(value)])
}

fn vector(elements: Vec<Value>) -> Value {
    Value::Vector { capacity: elements.capacity(), elements }
}

impl Dictionary {
    fn put(&mut self, key: &[u8], value: &mut Value, len: usize) -> Result<Value, String> {
        let full = self.entries.len() >= MAX_ENTRIES;
        let existing = self.entries.get_mut(key);
        let without_old = match &existing {
            Some(old) => self.bytes - old.len(),
            None if full => return Err("process dictionary entry limit reached".into()),
            None => self.bytes + key.len(),
        };
        if without_old + len > MAX_BYTES {
            return Err("process dictionary byte limit reached".into());
        }
        let Value::Bytes(value) = std::mem::replace(value, Value::None) else {
            unreachable!("dictionary value was validated");
        };
        // Do not pin a large vector capacity or a shared batch through a small slice.
        let mut vec = value.into_vec();
        if vec.capacity() != vec.len() {
            vec.shrink_to_fit();
        }
        let bytes = SharedBytes::from(vec);
        let old = match existing {
            Some(old) => Some(std::mem::replace(old, bytes)),
            None => self.entries.insert(key.into(), bytes),
        };
        self.bytes = without_old + len;
        Ok(option(old))
    }

    fn erase(&mut self, key: &[u8]) -> Option<SharedBytes> {
        let value = self.entries.remove(key)?;
        self.bytes -= key.len() + value.len();
        Some(value)
    }
}

pub(crate) fn execute(
    dictionary: &mut Option<Box<Dictionary>>,
    op: &str,
    args: &mut [Value],
) -> Result<Value, String> {
    match (op, args) {
        ("get", [key]) => {
            let key = binary(key, MAX_KEY)?;
            Ok(option(dictionary.as_ref().and_then(|data| data.entries.get(key)).cloned()))
        }
        ("put", [key, value]) => {
            let key = binary(key, MAX_KEY)?;
            let len = binary(value, MAX_VALUE)?.len();
            dictionary.get_or_insert_with(Box::default).put(key, value, len)
        }
        ("erase", [key]) => {
            let key = binary(key, MAX_KEY)?;
            Ok(option(dictionary.as_mut().and_then(|data| data.erase(key))))
        }
        ("entries", []) => Ok(vector(dictionary.as_ref().map_or_else(Vec::new, |data| {
            data.entries.iter().map(|(key, value)| pair(key.to_vec(), value.clone())).collect()
        }))),
        ("erase_all", []) => Ok(vector(dictionary.take().map_or_else(Vec::new, |data| {
            data.entries.into_iter().map(|(key, value)| pair(key.into_vec(), value)).collect()
        }))),
        ("size", []) => Ok(Value::U64(dictionary.as_ref().map_or(0, |data| data.entries.len() as u64))),
        _ => Err("invalid process dictionary operation".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(dict: &mut Option<Box<Dictionary>>, key: Vec<u8>, len: usize) -> Result<Value, String> {
        execute(dict, "put", &mut [Value::bytes(key), Value::bytes(vec![7; len])])
    }

    #[test]
    fn quotas_reject_without_mutating_and_capacity_is_reclaimed() {
        let mut dict = None;
        assert_eq!(execute(&mut dict, "get", &mut [Value::bytes(vec![1])]).unwrap(), Value::None);
        assert!(dict.is_none());

        put(&mut dict, vec![1], MAX_VALUE).unwrap();
        put(&mut dict, vec![2], MAX_VALUE - 2).unwrap();
        assert!(put(&mut dict, vec![2], MAX_VALUE - 1).is_err());
        assert!(put(&mut dict, vec![3], 0).is_err());
        assert_eq!(dict.as_ref().unwrap().bytes, MAX_BYTES);
        assert_eq!(dict.as_ref().unwrap().entries.get(&[2][..]).unwrap().len(), MAX_VALUE - 2);
        execute(&mut dict, "erase", &mut [Value::bytes(vec![1])]).unwrap();
        put(&mut dict, vec![3], MAX_VALUE).unwrap();
        assert!(put(&mut dict, vec![4; MAX_KEY + 1], 0).is_err());
        assert!(put(&mut dict, vec![4], MAX_VALUE + 1).is_err());
        execute(&mut dict, "erase_all", &mut []).unwrap();
        assert!(dict.is_none());
    }

    #[test]
    fn a_full_dictionary_can_replace_an_existing_key() {
        let mut dict = None;
        for key in 0..MAX_ENTRIES {
            put(&mut dict, key.to_be_bytes().to_vec(), 0).unwrap();
        }
        assert!(put(&mut dict, MAX_ENTRIES.to_be_bytes().to_vec(), 0).is_err());
        assert_eq!(put(&mut dict, 0usize.to_be_bytes().to_vec(), 1).unwrap(), option(Some(SharedBytes::new())));
        assert_eq!(dict.unwrap().entries.len(), MAX_ENTRIES);
    }
}
