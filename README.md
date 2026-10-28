# ucell — Experimental Runtime S0

Proposed native statically typed Actor language with single-file packaging and safe hot upgrades. The authoritative baseline is the ucell v2.2 development plan in the repository root.

**Status: early implementation, not production ready.** No .cer compiler, LLVM backend, .arb builder, native hot loader, migration, network backend or supervision tree exists yet.

## What is implemented

- A Rust-only, dependency-free initial Actor runtime in crates/ucell-runtime
- ActorId (slot, generation); process-local typed ActorRef addresses
- Bounded FIFO mailbox with MPSC admission and explicit backpressure
- N cooperative scheduling threads with messages-per-turn fairness budget
- Single actor, single handler execution; worker survives Rust panic unwinding
- Tests for ordering, mailbox capacity, parallel senders and shutdown
- Example runnable counter in examples/actor-counter

## Run

    cargo fmt --all -- --check
    cargo test --workspace
    cargo clippy --workspace --all-targets -- -D warnings
    cargo run -p actor-counter

This initial S0 slice has not passed CI or local Rust compilation yet. It is isolated on feature/runtime-s0 pending validation.

The next S0 gates are a true work-stealing scheduler, lifecycle/cancellation, native versioned .so/.dll loader with CodeImage guards and a non-destructive shadow-state migration validated under active TCP sessions. See docs/adr/0001-runtime-spike.md.
