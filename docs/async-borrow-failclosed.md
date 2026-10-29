# Fail-closed borrow checks at await effect arguments

The experimental AST-level ownership checker now rejects two cases
previously missing from the conservative suspension boundary scan:
- Newly created borrows, such as `await send(&local)`, even when no
  borrowed binding exists before the await statement.
- Direct Actor state references in awaited calls, such as
  `await update(state.count)`, because mutable actor state must not
  escape as an unmanaged reference across suspension.

The checks recurse through nested calls, binary/unary expressions, groups
and field accesses. Copying an Actor field into a declared, canonical
owned local before awaiting is the intended pattern, subject to the typed
MIR/effect/actor-state transaction verifier.

These are conservative diagnostics, NOT a sound MIR-based borrow checker.
Sound cross-await liveness, partial moves, regions, sendability, native
resource destructors, aliasing and mutable Actor state transaction rules
remain open P0 work. Source-only regressions were added but not run.
