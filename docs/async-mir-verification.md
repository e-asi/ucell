# Verifying typed async MIR before any native code generation

ucellc-async-mir::verify is now a real defensive gate rather than just
a state-number sanity check. It recursively validates every expression
and its stated type, numeric/logical operator semantics, declared slot
existence, definite initialization before reads, assignments and await
arguments, result types, terminal returns, canonical state transitions,
resume slot birth states and bounded graph/expression sizes.

Each await boundary must have a value for every already-introduced
frame slot, because the native Guest serializes the entire born slot set
into canonical bytes. This eliminates silent reads of zero-initialized
native memory in malformed or optimizer-produced MIR.

The verifier must be called after every IR transformation, not only
when lowering source AST. Both direct Rust and LLVM Guest generators
already call it before emission. It is not a full Rust-equivalent borrow
checker: regions, ownership, mutable aliasing, native handle drop glue
and Actor state transaction soundness remain P0 work.

Regression cases for forged/uninitialized typed MIR are source only and
were not run in the current implementation phase.
