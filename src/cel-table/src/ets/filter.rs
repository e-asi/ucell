//! Pushed-down row predicate IR and projection evaluator shared across all four ETS tables.
//!
//! Evaluates directly against `RowPayload`'s fixed slots and `SmallBytes` vars under the shard
//! lock without allocating or reconstructing a full row, enabling zero-copy `select_count` and
//! `select_delete` as well as column-projected `select`.

use crate::ets::row::{
    canonical_f64_bits, cmp_term_bytes, CellValue, ColSlot, RowSchema, RowView, ScalarKind,
    VarKind,
};
use crate::ets::EtsError;
use crate::small_bytes::SmallBytes;
use std::cmp::Ordering;

/// Comparison operator for pushed-down column predicates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CmpOp {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    StartsWith,
}

/// Pushed-down row predicate evaluated in-place under the shard/partition lock.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RowFilter {
    /// Always matches every row.
    True,
    /// Compare a fixed scalar column against a 64-bit immediate (interpreted per `ScalarKind`).
    ColScalar { col: usize, op: CmpOp, value: u64 },
    /// Compare a `String`/`Binary`/`Term`/`Encoded` column against a byte slice.
    ColBytes { col: usize, op: CmpOp, value: SmallBytes },
    /// Inclusive or half-open integer range check on a signed `I64` or unsigned `U64` column.
    ColRange { col: usize, min: i64, max: i64, inclusive: bool },
    /// Logical conjunction (short-circuiting).
    And(Vec<RowFilter>),
    /// Logical disjunction (short-circuiting).
    Or(Vec<RowFilter>),
    /// Logical negation.
    Not(Box<RowFilter>),
}

/// Output projection for `select` queries.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RowProjection {
    FullRow,
    Cols(Vec<usize>),
}

impl RowFilter {
    #[inline(always)]
    pub fn eq_u64(col: usize, v: u64) -> Self {
        Self::ColScalar { col, op: CmpOp::Eq, value: v }
    }

    #[inline(always)]
    pub fn gt_i64(col: usize, v: i64) -> Self {
        Self::ColScalar { col, op: CmpOp::Gt, value: v as u64 }
    }

    #[inline(always)]
    pub fn ge_i64(col: usize, v: i64) -> Self {
        Self::ColScalar { col, op: CmpOp::Ge, value: v as u64 }
    }

    #[inline(always)]
    pub fn lt_i64(col: usize, v: i64) -> Self {
        Self::ColScalar { col, op: CmpOp::Lt, value: v as u64 }
    }

    #[inline(always)]
    pub fn eq_bytes(col: usize, b: &[u8]) -> Self {
        Self::ColBytes { col, op: CmpOp::Eq, value: SmallBytes::from_slice(b) }
    }

    #[inline(always)]
    pub fn starts_with(col: usize, prefix: &[u8]) -> Self {
        Self::ColBytes { col, op: CmpOp::StartsWith, value: SmallBytes::from_slice(prefix) }
    }

    /// Evaluate this filter against `row` in-place with zero heap allocation.
    #[inline]
    pub fn matches<R: RowView>(&self, schema: &RowSchema, row: &R) -> bool {
        match self {
            Self::True => true,
            Self::ColScalar { col, op, value } => {
                let Some(desc) = schema.cols.get(*col) else {
                    return false;
                };
                let ColSlot::Fixed { slot, kind } = desc.slot else {
                    return false;
                };
                let lhs = row.fixed_at(slot as usize);
                eval_scalar(kind, lhs, *op, *value)
            }
            Self::ColBytes { col, op, value } => {
                let Some(desc) = schema.cols.get(*col) else {
                    return false;
                };
                let ColSlot::Var { slot, kind } = desc.slot else {
                    return false;
                };
                let lhs = row.var_at(slot as usize).as_slice();
                let rhs = value.as_slice();
                eval_bytes(kind, lhs, *op, rhs)
            }
            Self::ColRange { col, min, max, inclusive } => {
                let Some(desc) = schema.cols.get(*col) else {
                    return false;
                };
                let ColSlot::Fixed { slot, kind } = desc.slot else {
                    return false;
                };
                let raw = row.fixed_at(slot as usize);
                match kind {
                    ScalarKind::I64 => {
                        let v = raw as i64;
                        if *inclusive { v >= *min && v <= *max } else { v >= *min && v < *max }
                    }
                    ScalarKind::U64 => {
                        if *max < 0 {
                            return false;
                        }
                        let lo = (*min).max(0) as u64;
                        let hi = *max as u64;
                        if *inclusive { raw >= lo && raw <= hi } else { raw >= lo && raw < hi }
                    }
                    _ => false,
                }
            }
            Self::And(preds) => preds.iter().all(|p| p.matches(schema, row)),
            Self::Or(preds) => preds.iter().any(|p| p.matches(schema, row)),
            Self::Not(pred) => !pred.matches(schema, row),
        }
    }
}

#[inline(always)]
fn eval_scalar(kind: ScalarKind, lhs: u64, op: CmpOp, rhs: u64) -> bool {
    match kind {
        ScalarKind::I64 => {
            let a = lhs as i64;
            let b = rhs as i64;
            match op {
                CmpOp::Eq => a == b,
                CmpOp::Ne => a != b,
                CmpOp::Lt => a < b,
                CmpOp::Le => a <= b,
                CmpOp::Gt => a > b,
                CmpOp::Ge => a >= b,
                CmpOp::StartsWith => false,
            }
        }
        ScalarKind::F64 => {
            let a = f64::from_bits(canonical_f64_bits(f64::from_bits(lhs)));
            let b = f64::from_bits(canonical_f64_bits(f64::from_bits(rhs)));
            match op {
                CmpOp::Eq => a.to_bits() == b.to_bits(),
                CmpOp::Ne => a.to_bits() != b.to_bits(),
                CmpOp::Lt => a.total_cmp(&b) == Ordering::Less,
                CmpOp::Le => a.total_cmp(&b) != Ordering::Greater,
                CmpOp::Gt => a.total_cmp(&b) == Ordering::Greater,
                CmpOp::Ge => a.total_cmp(&b) != Ordering::Less,
                CmpOp::StartsWith => false,
            }
        }
        ScalarKind::U64 | ScalarKind::Bool | ScalarKind::Atom | ScalarKind::Char => match op {
            CmpOp::Eq => lhs == rhs,
            CmpOp::Ne => lhs != rhs,
            CmpOp::Lt => lhs < rhs,
            CmpOp::Le => lhs <= rhs,
            CmpOp::Gt => lhs > rhs,
            CmpOp::Ge => lhs >= rhs,
            CmpOp::StartsWith => false,
        },
    }
}

#[inline(always)]
fn eval_bytes(kind: VarKind, lhs: &[u8], op: CmpOp, rhs: &[u8]) -> bool {
    match op {
        CmpOp::Eq => lhs == rhs,
        CmpOp::Ne => lhs != rhs,
        CmpOp::StartsWith => lhs.starts_with(rhs),
        CmpOp::Lt | CmpOp::Le | CmpOp::Gt | CmpOp::Ge => {
            let ord = match kind {
                VarKind::Term => cmp_term_bytes(lhs, rhs),
                _ => lhs.cmp(rhs),
            };
            match op {
                CmpOp::Lt => ord == Ordering::Less,
                CmpOp::Le => ord != Ordering::Greater,
                CmpOp::Gt => ord == Ordering::Greater,
                CmpOp::Ge => ord != Ordering::Less,
                _ => unreachable!(),
            }
        }
    }
}

/// Extract projected columns from `row`.
#[inline]
pub fn project_cols<R: RowView>(
    schema: &RowSchema,
    row: &R,
    cols: &[usize],
) -> Result<Vec<CellValue>, EtsError> {
    let mut out = Vec::with_capacity(cols.len());
    for &c in cols {
        out.push(match schema.col_desc(c)?.slot { ColSlot::Fixed { slot, .. } => CellValue::Scalar(row.fixed_at(slot as usize)), ColSlot::Var { slot, .. } => CellValue::Bytes(row.var_at(slot as usize).clone()) });
    }
    Ok(out)
}
