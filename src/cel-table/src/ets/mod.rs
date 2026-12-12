//! Erlang-ETS-aligned typed row tables (`EtsSet`, `EtsOrderedSet`, `EtsBag`, `EtsDuplicateBag`).
//!
//! All four table types share zero-cost row layouts (`RowSchema`, `RowPayload`, `RowEntry`),
//! borrowed query keys (`KeyRef`), and pushed-down row predicates (`RowFilter`), while each table
//! owns its own specialized concurrent index structure with zero runtime kind-branching on hot
//! paths and zero mandatory quota leasing overhead.

pub mod bag;
pub mod duplicate_bag;
pub mod filter;
pub mod ordered_set;
pub mod row;
pub mod set;

pub use bag::EtsBag;
pub use duplicate_bag::EtsDuplicateBag;
pub use filter::{CmpOp, RowFilter, RowProjection};
pub use ordered_set::EtsOrderedSet;
pub use row::{
    CellValue, ColDesc, ColSlot, ColType, CounterOp, KeyAtom, KeyKind, KeyRef, RowEntry,
    RowPayload, RowSchema, ScalarKind, VarKind,
};
pub use set::EtsSet;

/// The four Erlang-ETS-aligned table kinds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EtsTableKind {
    Set,
    OrderedSet,
    Bag,
    DuplicateBag,
}

/// Typed row + monotonic version returned by `lookup_versioned_row()`.
#[derive(Clone, Debug)]
pub struct VersionedRow {
    pub version: u64,
    pub row: RowPayload,
}

/// Paginated `select_page()` result with an opaque stateless continuation cursor.
///
/// Pass `0` for the first page. When `continuation` is `Some(cursor)`, pass `cursor`
/// to fetch the next page; `None` indicates the scan has reached the end of the table.
#[derive(Clone, Debug)]
pub struct SelectPage {
    pub rows: Vec<RowPayload>,
    pub continuation: Option<u64>,
}

/// Runtime metadata snapshot returned by `info()`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EtsInfo {
    pub kind: EtsTableKind,
    pub len: usize,
    pub approx_bytes: usize,
    pub shards: usize,
    pub key_cols: usize,
    pub col_count: usize,
    pub fixed: bool,
}

/// Errors returned by ETS row operations.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EtsError {
    /// Column index is out of bounds for the table's `RowSchema`.
    InvalidColumn(usize),
    /// Attempting to mutate a key column in-place (`update_element` / `update_counter`).
    ImmutableKeyColumn(usize),
    /// Supplied value kind does not match the target column's declared `ColType`.
    TypeMismatch { col: usize },
    /// `update_counter` targeted a non-integer column.
    NotACounterColumn(usize),
    /// Signed or unsigned integer arithmetic overflow during `update_counter`.
    Overflow,
    /// `update_counter` on a missing key without a default row.
    KeyNotFound,
    /// Query key does not match the table's `KeyKind`.
    KeyKindMismatch,
    /// Row payload shape does not match the table's `RowSchema`.
    RowShapeMismatch,
}

#[cfg(test)]
mod tests;
