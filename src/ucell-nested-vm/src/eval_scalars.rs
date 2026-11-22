use ucellc_mir::sum_layout::{FloatKind, FloatValue, Value, ValueShape};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ScalarKind {
    I64,
    U64,
    Bool,
    F32,
    F64,
}

impl ScalarKind {
    pub fn of(shape: &ValueShape) -> Option<Self> {
        match shape {
            ValueShape::I64 => Some(Self::I64),
            ValueShape::U64 => Some(Self::U64),
            ValueShape::Bool => Some(Self::Bool),
            ValueShape::Float(FloatKind::F32) => Some(Self::F32),
            ValueShape::Float(FloatKind::F64) => Some(Self::F64),
            _ => None,
        }
    }

    pub fn bits(self, value: &Value) -> Option<u64> {
        match (self, value) {
            (Self::I64, Value::I64(value)) => Some(*value as u64),
            (Self::U64, Value::U64(value)) => Some(*value),
            (Self::Bool, Value::Bool(value)) => Some(u64::from(*value)),
            (Self::F32, Value::Float(FloatValue::F32(bits))) => Some(u64::from(*bits)),
            (Self::F64, Value::Float(FloatValue::F64(bits))) => Some(*bits),
            _ => None,
        }
    }

    pub fn value(self, bits: u64) -> Value {
        match self {
            Self::I64 => Value::I64(bits as i64),
            Self::U64 => Value::U64(bits),
            Self::Bool => Value::Bool(bits != 0),
            Self::F32 => Value::Float(FloatValue::F32(bits as u32)),
            Self::F64 => Value::Float(FloatValue::F64(bits)),
        }
    }
}

/// The verified register type determines how the word is used. For an inline
/// scalar it is the value's bits. For a generic register it is the metered work.
/// Zero bytes marks an unavailable slot, independently of the scalar's bits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct RegisterSlot {
    pub bytes: usize,
    pub word: u64,
}

impl RegisterSlot {
    pub fn scalar(bits: u64) -> Self {
        Self {
            bytes: std::mem::size_of::<Value>(),
            word: bits,
        }
    }
}
