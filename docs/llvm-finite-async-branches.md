# Finite branches inside native async resume states

The typed native .cer async backend now accepts non-suspending
if/else expressions that write ALREADY INITIALIZED scalar locals.
Branches may be nested up to 32 levels. Inside these branches,
new local declarations, await, return, unbounded while loops and
borrowed Actor state references are still explicitly rejected.

The typed MIR contains Action::Conditional nodes; its verifier
recursively checks Boolean conditions, target slot initialization,
frame born-state/type and finite nesting depth. The deterministic
MIR fingerprint records ordered branches, conditions and arm
boundaries. Existing straight-line fingerprints stay unchanged.

The direct LLVM backend emits actual conditional CFG diamonds with
both arms joining into shared canonical frame slots; no interpreter
execution or native pointer is placed into a suspended frame.
Checked scalar arithmetic still uses the overflow failure path.

This is a strict subset, NOT full general control flow with early
return, conditional await, dataflow Phi merges or safe loop
safepoints. Tests are source-only and have not run.
