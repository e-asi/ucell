# Portable source VM ContinuationPlan fingerprint v1

The source PlanMachine now computes its frame type/plan fingerprint from
ucellc-continuation::fingerprint, an explicitly tagged canonical SHA256
encoding of function identity, result/parameter signatures, slot IDs and
types, state IDs, all statement AST operations and await edge ordinals.

All integers are little-endian and text strings length-prefixed in UTF-8.
Recursive expressions, typed locals, control structures and nested calls
are encoded using distinct tags; the signature is independent of
compiler Debug output, map iteration order and native struct padding.
Expression/statement nesting is bounded to 128 levels.

Source VM frames written using the old Debug-based fingerprint are NOT
implicitly compatible with this format. A migration adapter must
authenticate the original signed release and explicitly validate old
frames before conversion. Typed native Rust/LLVM async MIR uses a
separate UCELL-TYPED-ASYNC-MIR-v1 fingerprint and remains incompatible
without an explicit migration profile.

This is an identity guard, NOT a cryptographic signature or disk
antirollback anchor. Source-only regression tests are not executed yet.
