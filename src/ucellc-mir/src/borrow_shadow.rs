//! Typed MIR borrow/move shadow checker (`AUD-02` / `EX-06`).
//!
//! Performs forward CFG dataflow analysis over verified `nested::Function` SSA
//! graphs using exact `ValueShape` Copy/Move classification. Runs in
//! non-blocking shadow mode so diagnostics can be audited against the entire
//! `.cer` corpus without rejecting valid programs during migration from the
//! conservative AST scanner in `ucellc-ownership`.

use std::collections::VecDeque;

use crate::codecs;
use crate::nested::{
    defined_register_iter, Block, Exit, Function, Op, Reg, SourceLoc, STACKTRACE,
};
use crate::sum_layout::ValueShape;

/// Category of ownership violation detected on Typed MIR.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BorrowDiagnosticKind {
    /// A non-Copy register was read after it may have been moved.
    UseAfterMove,
    /// A non-Copy register was moved a second time without redefinition.
    DoubleMove,
}

/// One shadow-checker finding with MIR coordinates and optional source location.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BorrowDiagnostic {
    pub function: String,
    pub kind: BorrowDiagnosticKind,
    pub reg: Reg,
    pub block: Block,
    pub op: Option<usize>,
    pub location: Option<SourceLoc>,
    pub message: String,
}

/// Summary across a batch of checked Typed MIR functions.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ShadowReport {
    pub functions_checked: usize,
    pub non_copy_registers: usize,
    pub diagnostics: Vec<BorrowDiagnostic>,
}

/// Language-level Copy classification for Typed MIR `ValueShape`.
///
/// Matches UCell's ownership semantics: scalars and `atom` are Copy even when
/// `atom` is heap-interned in the VM; owned heap containers (`HeapText`,
/// `Vector`, `Map`, `Binary`) and aggregates containing them are Move types.
pub fn is_copy_shape(shape: &ValueShape) -> bool {
    match shape {
        ValueShape::I64
        | ValueShape::U64
        | ValueShape::Narrow(_)
        | ValueShape::Wide(_)
        | ValueShape::Float(_)
        | ValueShape::Bool
        | ValueShape::Char
        | ValueShape::Atom => true,
        ValueShape::Text
        | ValueShape::HeapText
        | ValueShape::Vector(_)
        | ValueShape::Map(_)
        | ValueShape::Binary => false,
        ValueShape::Option(child) | ValueShape::Array(child, _) | ValueShape::Slice(child) => {
            is_copy_shape(child)
        }
        ValueShape::Result(ok, err) => is_copy_shape(ok) && is_copy_shape(err),
        ValueShape::Struct { name, fields } => {
            !name.starts_with(crate::owned_boundary::CARRIER_PREFIX)
                && fields.iter().all(|(_, field)| is_copy_shape(field))
        }
        ValueShape::Enum { variants, .. } => variants
            .iter()
            .all(|(_, payload)| payload.as_ref().is_none_or(is_copy_shape)),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Access {
    Read,
    Move,
}

/// Compact fixed-size bitset for tracking may-moved registers.
#[derive(Clone, PartialEq, Eq)]
struct RegBitSet {
    words: Vec<u64>,
}

impl RegBitSet {
    fn new(len: usize) -> Self {
        Self {
            words: vec![0; len.div_ceil(64)],
        }
    }

    #[inline]
    fn get(&self, reg: Reg) -> bool {
        let word = reg.0 / 64;
        let bit = reg.0 % 64;
        self.words
            .get(word)
            .is_some_and(|w| (w & (1u64 << bit)) != 0)
    }

    #[inline]
    fn set(&mut self, reg: Reg) {
        let word = reg.0 / 64;
        let bit = reg.0 % 64;
        if let Some(w) = self.words.get_mut(word) {
            *w |= 1u64 << bit;
        }
    }

    #[inline]
    fn clear(&mut self, reg: Reg) {
        let word = reg.0 / 64;
        let bit = reg.0 % 64;
        if let Some(w) = self.words.get_mut(word) {
            *w &= !(1u64 << bit);
        }
    }

    fn union_with(&mut self, other: &Self) -> bool {
        let mut changed = false;
        for (dst, src) in self.words.iter_mut().zip(&other.words) {
            let next = *dst | *src;
            if next != *dst {
                *dst = next;
                changed = true;
            }
        }
        changed
    }
}

fn is_readonly_callee(name: &str) -> bool {
    codecs::is_builtin(name)
        || ucellc_parser::value_builtins::signature(name).is_some()
        || matches!(
            name,
            "print"
                | "print_i64"
                | "print_u64"
                | "print_bool"
                | "assert"
                | "len"
                | "str_len"
                | "str_eq"
                | "str_concat"
                | "str_slice"
                | "str_clone"
                | "vec_clone"
                | "vec_capacity"
                | "vec_from"
                | "vec_is_empty"
                | "clone"
                | "map_get"
                | "map_has"
                | "map_is_empty"
                | "binary_concat"
                | "binary_slice"
                | "str_contains"
                | "str_starts_with"
                | "str_ends_with"
                | "str_find"
                | "str_is_empty"
                | STACKTRACE
                | ucellc_parser::list_patterns::MATCH_INDEXED_ITEM
                | ucellc_parser::list_patterns::MATCH_INDEXED_TAIL
        )
}

/// Visit every operand of `op` (excluding `Op::Phi`, which is handled on
/// predecessor edges) with its language-level `Access` mode.
fn visit_op_operands(op: &Op, mut f: impl FnMut(Reg, Access)) {
    match op {
        Op::Const { .. } | Op::MapNew { .. } | Op::BinaryNew { .. } | Op::Phi { .. } => {}
        Op::Len { source, .. }
        | Op::Capacity { source, .. }
        | Op::Clone { source, .. }
        | Op::VecClone { source, .. }
        | Op::TextClone { source, .. }
        | Op::VecFrom { source, .. }
        | Op::Field { source, .. }
        | Op::Test { source, .. }
        | Op::Extract { source, .. } => f(*source, Access::Read),
        Op::Unary { value, .. } => f(*value, Access::Read),
        Op::VecNew { capacity, .. } => f(*capacity, Access::Read),
        Op::Equal { left, right, .. }
        | Op::Binary { left, right, .. }
        | Op::TextConcat { left, right, .. }
        | Op::BinaryConcat { left, right, .. } => {
            f(*left, Access::Read);
            f(*right, Access::Read);
        }
        Op::TextQuery { source, needle, .. } => {
            f(*source, Access::Read);
            f(*needle, Access::Read);
        }
        Op::Index { source, index, .. } => {
            f(*source, Access::Read);
            f(*index, Access::Read);
        }
        Op::Slice {
            source, start, end, ..
        } => {
            f(*source, Access::Read);
            f(*start, Access::Read);
            f(*end, Access::Read);
        }
        Op::MapGet { source, key, .. } => {
            f(*source, Access::Read);
            f(*key, Access::Read);
        }
        // Container/record update operations consume the old receiver SSA
        // register and produce a fresh SSA register for the updated value.
        Op::WithIndex {
            source,
            index,
            value,
            ..
        }
        | Op::VecInsert {
            source,
            index,
            value,
            ..
        } => {
            f(*source, Access::Move);
            f(*index, Access::Read);
            f(*value, Access::Move);
        }
        Op::WithField { source, value, .. }
        | Op::VecPush { source, value, .. }
        | Op::BinaryPush { source, value, .. } => {
            f(*source, Access::Move);
            f(*value, Access::Move);
        }
        Op::MapPut {
            source, key, value, ..
        } => {
            f(*source, Access::Move);
            f(*key, Access::Read);
            f(*value, Access::Move);
        }
        Op::MapRemove { source, key, .. } => {
            f(*source, Access::Move);
            f(*key, Access::Read);
        }
        Op::VecReserve {
            source, additional, ..
        } => {
            f(*source, Access::Move);
            f(*additional, Access::Read);
        }
        Op::VecClear { source, .. }
        | Op::VecReverse { source, .. }
        | Op::VecPop { source, .. } => {
            f(*source, Access::Move);
        }
        Op::VecExtend { source, other, .. } => {
            f(*source, Access::Move);
            f(*other, Access::Read);
        }
        Op::VecTruncate { source, length, .. } | Op::TextTruncate { source, length, .. } => {
            f(*source, Access::Move);
            f(*length, Access::Read);
        }
        Op::VecSwap {
            source,
            left,
            right,
            ..
        } => {
            f(*source, Access::Move);
            f(*left, Access::Read);
            f(*right, Access::Read);
        }
        Op::VecRemove { source, index, .. } => {
            f(*source, Access::Move);
            f(*index, Access::Read);
        }
        Op::TextSplice {
            source,
            start,
            end,
            replacement,
            ..
        } => {
            f(*source, Access::Move);
            f(*start, Access::Read);
            f(*end, Access::Read);
            f(*replacement, Access::Read);
        }
        Op::Array { elements, .. } | Op::Record { fields: elements, .. } => {
            for &elem in elements {
                f(elem, Access::Move);
            }
        }
        Op::Make { payload, .. } => {
            if let Some(reg) = payload {
                f(*reg, Access::Move);
            }
        }
        Op::Call { name, args, .. } | Op::CallUnit { name, args } => {
            let mode = if is_readonly_callee(name) {
                Access::Read
            } else {
                Access::Move
            };
            for &arg in args {
                f(arg, mode);
            }
        }
    }
}

/// Analyze a single Typed MIR function in shadow mode and return all detected
/// move/borrow diagnostics. Never mutates or rejects the function.
/// Compute transitively live SSA registers so dead SSA merge Phis (emitted for
/// out-of-scope or already-moved locals at join blocks) do not spuriously
/// consume their incoming operands.
fn compute_live_regs(function: &Function) -> RegBitSet {
    let mut live = RegBitSet::new(function.kinds.len());
    let mut phis: Vec<(Reg, &[ (Block, Reg) ])> = Vec::new();
    for block in &function.blocks {
        for op in &block.operations {
            if let Op::Phi { dest, sources } = op {
                phis.push((*dest, sources.as_slice()));
                continue;
            }
            visit_op_operands(op, |reg, _| live.set(reg));
        }
        if let Some(exit) = &block.exit {
            match exit {
                Exit::Return(reg) | Exit::Branch { condition: reg, .. } => live.set(*reg),
                Exit::ReturnCaptured { reply, values } => {
                    if let Some(reg) = reply {
                        live.set(*reg);
                    }
                    for reg in values {
                        live.set(*reg);
                    }
                }
                Exit::Jump(_) | Exit::ReturnUnit | Exit::Trap => {}
            }
        }
    }
    let mut changed = true;
    while changed {
        changed = false;
        for &(dest, sources) in &phis {
            if !live.get(dest) {
                continue;
            }
            for &(_, src) in sources {
                if !live.get(src) {
                    live.set(src);
                    changed = true;
                }
            }
        }
    }
    live
}

pub fn check_function(function: &Function) -> Vec<BorrowDiagnostic> {
    if function.blocks.is_empty() || function.kinds.is_empty() {
        return Vec::new();
    }

    let is_owned: Vec<bool> = function.kinds.iter().map(|s| !is_copy_shape(s)).collect();
    if !is_owned.iter().any(|&owned| owned) {
        return Vec::new();
    }

    let live_regs = compute_live_regs(function);
    let num_blocks = function.blocks.len();
    let num_regs = function.kinds.len();
    let mut reachable = vec![false; num_blocks];
    let mut in_moved: Vec<RegBitSet> = (0..num_blocks).map(|_| RegBitSet::new(num_regs)).collect();
    let mut queue = VecDeque::new();
    let mut in_queue = vec![false; num_blocks];

    reachable[0] = true;
    queue.push_back(0usize);
    in_queue[0] = true;

    // Step 1: Forward fixed-point worklist for may-moved bitsets.
    while let Some(block_idx) = queue.pop_front() {
        in_queue[block_idx] = false;
        let block = &function.blocks[block_idx];
        let mut state = in_moved[block_idx].clone();

        for op in &block.operations {
            if let Op::Phi { dest, .. } = op {
                state.clear(*dest);
                continue;
            }
            visit_op_operands(op, |reg, access| {
                if access == Access::Move && is_owned.get(reg.0).copied().unwrap_or(false) {
                    state.set(reg);
                }
            });
            for dest in defined_register_iter(op) {
                state.clear(dest);
            }
        }

        if let Some(exit) = &block.exit {
            apply_exit_moves(exit, &is_owned, &mut state);
            for succ in exit_successors(exit) {
                if succ.0 >= num_blocks {
                    continue;
                }
                let mut edge_state = state.clone();
                apply_phi_edge(
                    &function.blocks[succ.0],
                    Block(block_idx),
                    &is_owned,
                    &live_regs,
                    &mut edge_state,
                    None,
                );
                let first_visit = !reachable[succ.0];
                reachable[succ.0] = true;
                let changed = in_moved[succ.0].union_with(&edge_state);
                if (first_visit || changed) && !in_queue[succ.0] {
                    in_queue[succ.0] = true;
                    queue.push_back(succ.0);
                }
            }
        }
    }

    // Step 2: Single diagnostic pass using the converged may-moved sets.
    let mut diagnostics = Vec::new();
    for (block_idx, block) in function.blocks.iter().enumerate() {
        if !reachable[block_idx] {
            continue;
        }
        let mut state = in_moved[block_idx].clone();
        for (op_idx, op) in block.operations.iter().enumerate() {
            if let Op::Phi { dest, .. } = op {
                state.clear(*dest);
                continue;
            }
            // Phase A: evaluate all Read operands in the pre-instruction state
            // before Move operands consume receivers (e.g. vec_extend(v, v)).
            visit_op_operands(op, |reg, access| {
                if access != Access::Read || !is_owned.get(reg.0).copied().unwrap_or(false) {
                    return;
                }
                if state.get(reg) {
                    diagnostics.push(BorrowDiagnostic {
                        function: function.name.clone(),
                        kind: BorrowDiagnosticKind::UseAfterMove,
                        reg,
                        block: Block(block_idx),
                        op: Some(op_idx),
                        location: function.location(block_idx, op_idx),
                        message: format!(
                            "use after move of r{} in {} (bb{}, op {})",
                            reg.0, function.name, block_idx, op_idx
                        ),
                    });
                }
            });
            // Phase B: check and apply Move operands sequentially so duplicate
            // moves in the same op (e.g. f(x, x)) are still caught.
            visit_op_operands(op, |reg, access| {
                if access != Access::Move || !is_owned.get(reg.0).copied().unwrap_or(false) {
                    return;
                }
                if state.get(reg) {
                    diagnostics.push(BorrowDiagnostic {
                        function: function.name.clone(),
                        kind: BorrowDiagnosticKind::DoubleMove,
                        reg,
                        block: Block(block_idx),
                        op: Some(op_idx),
                        location: function.location(block_idx, op_idx),
                        message: format!(
                            "double move of r{} in {} (bb{}, op {})",
                            reg.0, function.name, block_idx, op_idx
                        ),
                    });
                }
                state.set(reg);
            });
            for dest in defined_register_iter(op) {
                state.clear(dest);
            }
        }

        if let Some(exit) = &block.exit {
            check_and_apply_exit(
                function,
                Block(block_idx),
                exit,
                &is_owned,
                &mut state,
                &mut diagnostics,
            );
            for succ in exit_successors(exit) {
                if succ.0 >= num_blocks {
                    continue;
                }
                let mut edge_state = state.clone();
                apply_phi_edge(
                    &function.blocks[succ.0],
                    Block(block_idx),
                    &is_owned,
                    &live_regs,
                    &mut edge_state,
                    Some((function, succ, &mut diagnostics)),
                );
            }
        }
    }

    diagnostics
}

/// Analyze a slice of Typed MIR functions and return an aggregate report.
pub fn check_functions(functions: &[Function]) -> ShadowReport {
    let mut report = ShadowReport {
        functions_checked: functions.len(),
        ..Default::default()
    };
    for function in functions {
        report.non_copy_registers += function
            .kinds
            .iter()
            .filter(|shape| !is_copy_shape(shape))
            .count();
        report.diagnostics.extend(check_function(function));
    }
    report
}

fn exit_successors(exit: &Exit) -> impl Iterator<Item = Block> {
    let pair = match exit {
        Exit::Jump(target) => [Some(*target), None],
        Exit::Branch { yes, no, .. } => [Some(*yes), Some(*no)],
        Exit::Return(_) | Exit::ReturnUnit | Exit::ReturnCaptured { .. } | Exit::Trap => {
            [None, None]
        }
    };
    pair.into_iter().flatten()
}

fn apply_exit_moves(exit: &Exit, is_owned: &[bool], state: &mut RegBitSet) {
    match exit {
        Exit::Return(reg) => {
            if is_owned.get(reg.0).copied().unwrap_or(false) {
                state.set(*reg);
            }
        }
        Exit::ReturnCaptured { reply, values } => {
            if let Some(reg) = reply {
                if is_owned.get(reg.0).copied().unwrap_or(false) {
                    state.set(*reg);
                }
            }
            for reg in values {
                if is_owned.get(reg.0).copied().unwrap_or(false) {
                    state.set(*reg);
                }
            }
        }
        Exit::Branch { .. } | Exit::Jump(_) | Exit::ReturnUnit | Exit::Trap => {}
    }
}

fn check_and_apply_exit(
    function: &Function,
    block: Block,
    exit: &Exit,
    is_owned: &[bool],
    state: &mut RegBitSet,
    diagnostics: &mut Vec<BorrowDiagnostic>,
) {
    let mut check_move = |reg: Reg| {
        if !is_owned.get(reg.0).copied().unwrap_or(false) {
            return;
        }
        if state.get(reg) {
            diagnostics.push(BorrowDiagnostic {
                function: function.name.clone(),
                kind: BorrowDiagnosticKind::DoubleMove,
                reg,
                block,
                op: None,
                location: None,
                message: format!(
                    "return of already moved r{} in {} (bb{})",
                    reg.0, function.name, block.0
                ),
            });
        }
        state.set(reg);
    };

    match exit {
        Exit::Return(reg) => check_move(*reg),
        Exit::ReturnCaptured { reply, values } => {
            if let Some(reg) = reply {
                check_move(*reg);
            }
            for reg in values {
                check_move(*reg);
            }
        }
        Exit::Branch { condition, .. } => {
            if is_owned.get(condition.0).copied().unwrap_or(false) && state.get(*condition) {
                diagnostics.push(BorrowDiagnostic {
                    function: function.name.clone(),
                    kind: BorrowDiagnosticKind::UseAfterMove,
                    reg: *condition,
                    block,
                    op: None,
                    location: None,
                    message: format!(
                        "use after move of branch condition r{} in {} (bb{})",
                        condition.0, function.name, block.0
                    ),
                });
            }
        }
        Exit::Jump(_) | Exit::ReturnUnit | Exit::Trap => {}
    }
}

fn apply_phi_edge(
    succ_block: &crate::nested::BasicBlock,
    pred: Block,
    is_owned: &[bool],
    live_regs: &RegBitSet,
    edge_state: &mut RegBitSet,
    mut diag: Option<(&Function, Block, &mut Vec<BorrowDiagnostic>)>,
) {
    let mut defs = Vec::new();
    for (op_idx, op) in succ_block.operations.iter().enumerate() {
        let Op::Phi { dest, sources } = op else {
            break;
        };
        defs.push(*dest);
        if !live_regs.get(*dest) {
            continue;
        }
        if let Some((_, src)) = sources.iter().find(|(from, _)| *from == pred) {
            if is_owned.get(src.0).copied().unwrap_or(false) {
                if edge_state.get(*src) {
                    if let Some((function, succ, diagnostics)) = diag.as_mut() {
                        diagnostics.push(BorrowDiagnostic {
                            function: function.name.clone(),
                            kind: BorrowDiagnosticKind::DoubleMove,
                            reg: *src,
                            block: *succ,
                            op: Some(op_idx),
                            location: function.location(succ.0, op_idx),
                            message: format!(
                                "phi incoming r{} already moved on edge bb{} -> bb{} in {}",
                                src.0, pred.0, succ.0, function.name
                            ),
                        });
                    }
                }
                // A trivial loop-invariant pass-through Phi (all non-self
                // incoming edges carry the same SSA register) is an identity
                // alias emitted by SSA construction, not a consuming move.
                let mut distinct_non_self = None;
                let mut trivial = true;
                for &(_, candidate) in sources {
                    if candidate == *dest {
                        continue;
                    }
                    match distinct_non_self {
                        None => distinct_non_self = Some(candidate),
                        Some(prev) if prev == candidate => {}
                        Some(_) => {
                            trivial = false;
                            break;
                        }
                    }
                }
                if !trivial {
                    edge_state.set(*src);
                }
            }
        }
    }
    for dest in defs {
        edge_state.clear(dest);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nested::{BasicBlock, Binary, Signature};
    use crate::sum_layout::Value;

    fn make_fn(
        name: &str,
        params: Vec<(Reg, ValueShape)>,
        kinds: Vec<ValueShape>,
        blocks: Vec<BasicBlock>,
        result: Option<ValueShape>,
    ) -> Function {
        Function {
            name: name.to_owned(),
            signature: Signature {
                parameters: params.iter().map(|(_, s)| s.clone()).collect(),
                result,
            },
            parameters: params.into_iter().map(|(r, _)| r).collect(),
            kinds,
            blocks,
            captures: Vec::new(),
            recoverable: false,
            file: None,
            locations: Vec::new(),
        }
    }

    #[test]
    fn detects_straight_line_use_after_move() {
        // r0: String (param), r1: u64 (len after move into consume)
        let f = make_fn(
            "uam",
            vec![(Reg(0), ValueShape::HeapText)],
            vec![ValueShape::HeapText, ValueShape::U64],
            vec![BasicBlock {
                operations: vec![
                    Op::CallUnit {
                        name: "consume".into(),
                        args: vec![Reg(0)],
                    },
                    Op::Len {
                        dest: Reg(1),
                        source: Reg(0),
                    },
                ],
                exit: Some(Exit::Return(Reg(1))),
            }],
            Some(ValueShape::U64),
        );
        let diags = check_function(&f);
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].kind, BorrowDiagnosticKind::UseAfterMove);
        assert_eq!(diags[0].reg, Reg(0));
    }

    #[test]
    fn detects_double_move_in_same_call() {
        let f = make_fn(
            "dbl",
            vec![(Reg(0), ValueShape::Vector(Box::new(ValueShape::I64)))],
            vec![ValueShape::Vector(Box::new(ValueShape::I64))],
            vec![BasicBlock {
                operations: vec![Op::CallUnit {
                    name: "take_two".into(),
                    args: vec![Reg(0), Reg(0)],
                }],
                exit: Some(Exit::ReturnUnit),
            }],
            None,
        );
        let diags = check_function(&f);
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].kind, BorrowDiagnosticKind::DoubleMove);
        assert_eq!(diags[0].reg, Reg(0));
    }

    #[test]
    fn detects_conditional_branch_move_at_join() {
        // bb0: branch cond -> bb1 (move r1) | bb2 (noop)
        // bb3: len(r1) -> UseAfterMove!
        let f = make_fn(
            "branch_move",
            vec![
                (Reg(0), ValueShape::Bool),
                (Reg(1), ValueShape::HeapText),
            ],
            vec![ValueShape::Bool, ValueShape::HeapText, ValueShape::U64],
            vec![
                BasicBlock {
                    operations: vec![],
                    exit: Some(Exit::Branch {
                        condition: Reg(0),
                        yes: Block(1),
                        no: Block(2),
                    }),
                },
                BasicBlock {
                    operations: vec![Op::CallUnit {
                        name: "consume".into(),
                        args: vec![Reg(1)],
                    }],
                    exit: Some(Exit::Jump(Block(3))),
                },
                BasicBlock {
                    operations: vec![],
                    exit: Some(Exit::Jump(Block(3))),
                },
                BasicBlock {
                    operations: vec![Op::Len {
                        dest: Reg(2),
                        source: Reg(1),
                    }],
                    exit: Some(Exit::Return(Reg(2))),
                },
            ],
            Some(ValueShape::U64),
        );
        let diags = check_function(&f);
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].kind, BorrowDiagnosticKind::UseAfterMove);
        assert_eq!(diags[0].reg, Reg(1));
        assert_eq!(diags[0].block, Block(3));
    }

    #[test]
    fn detects_move_inside_loop_body_across_back_edge() {
        // r0: bool, r1: HeapText (outer). bb1: consume(r1); branch r0 -> bb1 | bb2
        let f = make_fn(
            "loop_move",
            vec![
                (Reg(0), ValueShape::Bool),
                (Reg(1), ValueShape::HeapText),
            ],
            vec![ValueShape::Bool, ValueShape::HeapText],
            vec![
                BasicBlock {
                    operations: vec![],
                    exit: Some(Exit::Jump(Block(1))),
                },
                BasicBlock {
                    operations: vec![Op::CallUnit {
                        name: "consume".into(),
                        args: vec![Reg(1)],
                    }],
                    exit: Some(Exit::Branch {
                        condition: Reg(0),
                        yes: Block(1),
                        no: Block(2),
                    }),
                },
                BasicBlock {
                    operations: vec![],
                    exit: Some(Exit::ReturnUnit),
                },
            ],
            None,
        );
        let diags = check_function(&f);
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].kind, BorrowDiagnosticKind::DoubleMove);
        assert_eq!(diags[0].reg, Reg(1));
        assert_eq!(diags[0].block, Block(1));
    }

    #[test]
    fn allows_loop_phi_rebinding_of_vec_push() {
        // r0: i64 (limit), r1: Vec<i64> (init), r2: i64 (0), r3: i64 (1)
        // bb1: r4 = Phi((0,r1),(2,r7)), r5 = Phi((0,r2),(2,r8)), r6 = r5 < r0; branch r6 -> bb2 | bb3
        // bb2: r7 = VecPush(r4, r5), r8 = r5 + r3; jump bb1
        // bb3: return r4
        let vec_i64 = ValueShape::Vector(Box::new(ValueShape::I64));
        let f = make_fn(
            "vec_loop",
            vec![(Reg(0), ValueShape::I64), (Reg(1), vec_i64.clone())],
            vec![
                ValueShape::I64,
                vec_i64.clone(),
                ValueShape::I64,
                ValueShape::I64,
                vec_i64.clone(),
                ValueShape::I64,
                ValueShape::Bool,
                vec_i64.clone(),
                ValueShape::I64,
            ],
            vec![
                BasicBlock {
                    operations: vec![
                        Op::Const {
                            dest: Reg(2),
                            value: Value::I64(0),
                        },
                        Op::Const {
                            dest: Reg(3),
                            value: Value::I64(1),
                        },
                    ],
                    exit: Some(Exit::Jump(Block(1))),
                },
                BasicBlock {
                    operations: vec![
                        Op::Phi {
                            dest: Reg(4),
                            sources: vec![(Block(0), Reg(1)), (Block(2), Reg(7))],
                        },
                        Op::Phi {
                            dest: Reg(5),
                            sources: vec![(Block(0), Reg(2)), (Block(2), Reg(8))],
                        },
                        Op::Binary {
                            dest: Reg(6),
                            op: Binary::Less,
                            left: Reg(5),
                            right: Reg(0),
                        },
                    ],
                    exit: Some(Exit::Branch {
                        condition: Reg(6),
                        yes: Block(2),
                        no: Block(3),
                    }),
                },
                BasicBlock {
                    operations: vec![
                        Op::VecPush {
                            dest: Reg(7),
                            source: Reg(4),
                            value: Reg(5),
                        },
                        Op::Binary {
                            dest: Reg(8),
                            op: Binary::Add,
                            left: Reg(5),
                            right: Reg(3),
                        },
                    ],
                    exit: Some(Exit::Jump(Block(1))),
                },
                BasicBlock {
                    operations: vec![],
                    exit: Some(Exit::Return(Reg(4))),
                },
            ],
            Some(vec_i64),
        );
        let diags = check_function(&f);
        assert!(diags.is_empty(), "unexpected diagnostics: {diags:?}");
    }

    #[test]
    fn allows_copy_types_atoms_and_clone_before_move() {
        let f = make_fn(
            "copy_and_clone",
            vec![
                (Reg(0), ValueShape::Atom),
                (Reg(1), ValueShape::HeapText),
            ],
            vec![
                ValueShape::Atom,
                ValueShape::HeapText,
                ValueShape::HeapText,
                ValueShape::U64,
            ],
            vec![BasicBlock {
                operations: vec![
                    Op::CallUnit {
                        name: "use_atom".into(),
                        args: vec![Reg(0), Reg(0)],
                    },
                    Op::Clone {
                        dest: Reg(2),
                        source: Reg(1),
                    },
                    Op::CallUnit {
                        name: "consume".into(),
                        args: vec![Reg(2)],
                    },
                    Op::Len {
                        dest: Reg(3),
                        source: Reg(1),
                    },
                ],
                exit: Some(Exit::Return(Reg(3))),
            }],
            Some(ValueShape::U64),
        );
        let diags = check_function(&f);
        assert!(diags.is_empty(), "unexpected diagnostics: {diags:?}");
    }
}
