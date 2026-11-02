# Ownership P0: live-edge move/borrow checks

> **Status:** implementation-source checkpoint, not an accepted sound borrow checker. No Cargo, LLVM, native execution, CI, fuzzing or sanitizer runs have been performed for this change.

## Front-end contract

The standalone ownership pass (`ucellc-ownership`) runs on the parsed .cer AST **after scalar generic monomorphization**. The user-facing `ucellc check`, `build`, `emit-llvm` and project counterparts invoke it alongside HIR/effects validation. An ownership diagnostic blocks compilation; the pass does **not** override or silently reinterpret HIR types.

Each in-scope local is conservatively described by:

- `Kind = Copy | Owned | Borrow` (this is still an AST approximation, not typed MIR layout).
- A `moved` bit: `Owned` consumption transfers ownership, making subsequent reads invalid until a valid assignment reinitializes the binding.
- `borrowed_from`: a finite set of local roots potentially referenced by a live borrow. Paths are merged by **union**, never by choosing the last branch.

The following errors are now diagnosed:

| Diagnostic | Condition |
|---|---|
| `UseAfterMove` | Owned local consumed and read again without reinitialization |
| `MoveWhileBorrowed` | Move of an owned root while an accessible live borrow references it |
| `AssignWhileBorrowed` | Overwrite of a root that is still borrowed |
| `EscapingLocalBorrow` | A reference to a shorter-lived lexical local leaves a block or a loop by break/continue |
| `BorrowAcrossSuspend`, `BorrowIntoAwait` | Borrow cannot survive await or be passed into the suspended effect |
| `NotSend` | Borrow cannot cross the modeled Actor send/spawn boundary |
| `OwnershipLoopAnalysisLimit` | Fixed-point loop analysis hit its work bound; reject rather than assume it is safe |

## Control-flow joins

`return`, `break` and `continue` terminate their *current* source path. The analyzer does not process statements after such a terminator on that path, and it does not propagate that terminated path's move state to an unrelated fallthrough branch. Break/continue environments are separately recorded on the innermost loop frame.

At an `if/else` join, only branches that reach the following statement contribute. For an exhaustive `match`, only its live arms contribute; a potentially non-exhaustive match adds the unmatched original path conservatively. Locals introduced in a block do not escape its lexical scope. Assignments to existing locals take their **latest** state at a sequential block exit: a complete reinitialization clears a prior move bit.

A constant-false `&&` or constant-true `||` means the RHS is unreachable, so an ownership move there is not recorded. For nonconstant LHS expressions, RHS is conservatively treated as reachable.

## Cyclic ownership analysis

For a `while` loop, the pass computes a conservative fixed point over the header state:

1. Start with the entry environment (the zero-iteration possibility).
2. Evaluate the condition and retain its state as a possible exit.
3. Analyze the body, recording normal fallthrough, `continue` backedges and `break` exits separately.
4. Join normal/backedge states with entry state to form the next header environment.
5. Repeat until stable or the bounded safety budget is exhausted.

The join is monotone in consumed/borrow facts. This catches a value consumed in iteration one and used again in iteration two. A source-local reinitialized before its next use is permitted, provided all reachable paths reinitialize it.

## Boundaries and future implementation

The AST checker is deliberately conservative. It does **not** yet prove a Rust-style, field-sensitive ownership system; it cannot establish full native/FFI alias provenance, nonlexical reference lifetimes, arbitrary data-structure borrows or multithreaded Send/Sync rules. Some valid programs may be rejected. An actual soundness claim requires typed MIR ownership regions, explicit drop/cleanup insertion, call/FFI effect summaries, loop worklist scaling, lexical scope IDs, native ABI testing and concurrency/fuzz validation.

Most importantly, this implementation must never be described as runtime memory safety verification. The `.cer` compiler must continue to reject unlowered forms rather than permit unchecked native escapes.


## Related migration safety

Actor state upgrades may now use
`ucell_upgrade::migrate_additive_batch_checkpointed_bounded` to receive a
`BatchMigrationReceipt` from the same snapshots used by the successful
migration CAS. Its all-or-nothing `rollback` validates the exact target
release ID and every Actor revision under sorted locks. It does not
undo external I/O or native side effects; callers must first quiesce
handlers, prevent new ingress and coordinate CodeImage pins/callbacks.
