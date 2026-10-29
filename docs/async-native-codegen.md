# Bootstrap .cer -> native GuestAsyncV1 generator

New compiler commands:

    cargo run -p ucellc -- async-generate INPUT.cer Work 1 OUT_DIR
    cargo run -p ucellc -- async-build INPUT.cer Work 1 OUT_DIR

For async Actor handlers, use the qualified name Actor.Handler.
The generator accepts ONLY a restricted top-level async/await subset.
It rejects nested control flow, unsupported field accesses/direct calls,
unverified await sites and non-scalar frame values. It generates:
- Cargo.toml and src/lib.rs (Rust cdylib with optional async ABI);
- async-schema.txt (Actor type ID, schema version and start frame contract).

The generated native library exports BOTH ucell_guest_v1 (sync rejection
stub needed by the current loader) and ucell_guest_async_v1 (actual
resumable frame entry). It embeds the checked .cer source and lazily
constructs its validated ContinuationPlan, then serializes every
per-invocation PlanMachine state into a canonical owned byte frame.
The Host must pass a Start frame containing:
Value::Record({1: Value::U64(instance), 2: Value::Array(parameters)}).
The initial frame is NOT a raw pointer or process-specific allocation.

All external effects are emitted as descriptions and dispatched only
by the Actor Host AFTER an output frame is fully committed. Restoring a
frame uses the exact original CodeImage; no suspended frame is migrated
to a different library. The prototype is an AOT-PACKAGED interpreter,
not the final direct LLVM Actor/async native compiler. End-to-end
build/run verification is deferred until the user's final gate.
