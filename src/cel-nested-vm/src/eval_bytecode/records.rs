use std::mem::size_of;
use celc_mir::sum_layout::{Value, ValueShape};

use super::{add, Error, Options, ScalarKind, MAX_CACHED_ROWS, VALUE_BYTES};

const MAX_FIELDS: usize = 4;
pub(super) const ROW_BYTES: usize = size_of::<Row>();
pub(super) type Row = [u64; MAX_FIELDS];

/// The verified field types provide the interpretation of each word.
#[derive(Clone, Copy)]
pub(super) struct RecordLayout {
    kinds: [ScalarKind; MAX_FIELDS],
    len: u8,
}

impl RecordLayout {
    fn from_shape(shape: &ValueShape) -> Option<Self> {
        let ValueShape::Struct { fields, .. } = shape else {
            return None;
        };
        if fields.is_empty() || fields.len() > MAX_FIELDS {
            return None;
        }
        let mut kinds = [ScalarKind::U64; MAX_FIELDS];
        for (kind, (_, shape)) in kinds.iter_mut().zip(fields) {
            *kind = ScalarKind::of(shape)?;
        }
        Some(Self {
            kinds,
            len: fields.len() as u8,
        })
    }

    pub(super) fn pack(self, values: &[Value]) -> Result<Row, Error> {
        let mut row = Row::default();
        if values.len() != usize::from(self.len) {
            return Err(Error::InvalidValue("wrong number of struct fields".into()));
        }
        for ((word, kind), value) in row.iter_mut().zip(self.kinds).zip(values) {
            *word = kind
                .bits(value)
                .ok_or_else(|| Error::InvalidValue("wrong scalar struct field type".into()))?;
        }
        Ok(row)
    }

    fn unpack(self, row: Row) -> Value {
        Value::Record(
            self.kinds
                .into_iter()
                .zip(row)
                .take(usize::from(self.len))
                .map(|(kind, bits)| kind.value(bits))
                .collect(),
        )
    }
}

#[derive(Clone, Copy)]
pub(super) enum Layout {
    Generic,
    Record(RecordLayout),
    Vector(RecordLayout),
}

impl Layout {
    pub(super) fn of(shape: &ValueShape) -> Self {
        if let ValueShape::Vector(element) = shape {
            return RecordLayout::from_shape(element).map_or(Self::Generic, Self::Vector);
        }
        RecordLayout::from_shape(shape).map_or(Self::Generic, Self::Record)
    }
}

#[derive(Clone)]
pub(super) struct RecordBuffer {
    pub(super) rows: Vec<Row>,
    pub(super) capacity: usize,
}

impl RecordBuffer {
    pub(super) fn bytes(&self) -> Result<usize, Error> {
        self.capacity
            .max(self.rows.capacity())
            .checked_mul(ROW_BYTES)
            .ok_or(Error::MemoryExceeded)
    }
}

#[derive(Clone)]
pub(super) enum Stored {
    Value(Value),
    Record(Row),
    Records(RecordBuffer),
}

impl Stored {
    pub(super) fn from_value(
        value: Value,
        layout: Layout,
        options: &Options,
    ) -> Result<Self, Error> {
        match (value, layout) {
            (Value::Record(fields), Layout::Record(layout)) => {
                Ok(Self::Record(layout.pack(&fields)?))
            }
            (Value::Vector { elements, capacity }, Layout::Vector(layout)) => {
                let mut rows = Vec::new();
                rows.try_reserve_exact(elements.len())
                    .map_err(|_| Error::MemoryExceeded)?;
                for (index, value) in elements.into_iter().enumerate() {
                    if index % MAX_CACHED_ROWS == 0 {
                        options.check_control()?;
                    }
                    let Value::Record(fields) = value else {
                        return Err(Error::InvalidValue("wrong vector element type".into()));
                    };
                    rows.push(layout.pack(&fields)?);
                }
                Ok(Self::Records(RecordBuffer { rows, capacity }))
            }
            (value, Layout::Generic) => Ok(Self::Value(value)),
            _ => Err(Error::InvalidValue(
                "value does not match compact register layout".into(),
            )),
        }
    }

    /// Allow for both the outer element slots and each materialized field.
    pub(super) fn materialized_bytes(&self, layout: Layout) -> Result<usize, Error> {
        match (self, layout) {
            (Self::Record(_), Layout::Record(layout)) => Ok(usize::from(layout.len) * VALUE_BYTES),
            (Self::Records(buffer), Layout::Vector(layout)) => {
                let width = (1 + usize::from(layout.len)) * VALUE_BYTES;
                let live = buffer
                    .rows
                    .len()
                    .checked_mul(width)
                    .ok_or(Error::MemoryExceeded)?;
                add(live, VALUE_BYTES)
            }
            _ => Ok(0),
        }
    }

    pub(super) fn to_value(&self, layout: Layout, options: &Options) -> Result<Value, Error> {
        match (self, layout) {
            (Self::Value(value), _) => Ok(value.clone()),
            (Self::Record(row), Layout::Record(layout)) => Ok(layout.unpack(*row)),
            (Self::Records(buffer), Layout::Vector(layout)) => {
                let mut elements = Vec::new();
                elements
                    .try_reserve_exact(buffer.rows.len())
                    .map_err(|_| Error::MemoryExceeded)?;
                for chunk in buffer.rows.chunks(MAX_CACHED_ROWS) {
                    options.check_control()?;
                    elements.extend(chunk.iter().map(|&row| layout.unpack(row)));
                }
                Ok(Value::Vector {
                    elements: elements.into(),
                    capacity: buffer.capacity,
                })
            }
            _ => unreachable!("verified register layout"),
        }
    }

    pub(super) fn into_value(self, layout: Layout, options: &Options) -> Result<Value, Error> {
        match self {
            Self::Value(value) => Ok(value),
            stored => stored.to_value(layout, options),
        }
    }
}
