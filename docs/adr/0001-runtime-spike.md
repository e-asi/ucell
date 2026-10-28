# ADR-0001 — ucell S0 Runtime Spike

Status: experimental. Tasks: partial RT-01, MSG-01, RT-02.

The v2.2 plan requires S0 Runtime before ucellc. This commit implements only a foundation for Actor admission and scheduling; it **does not** satisfy the S0 hot-upgrade milestone.

## Current semantics and invariants

1. Actor messages are processed FIFO from a fixed-capacity mailbox. Capacity counts waiting messages only; an in-flight handler is not counted.
2. Admission linearization point is insertion under scheduler ready-queue lock then mailbox lock. The scheduled token prevents double dispatch and lost wakeups.
3. A worker releases the mailbox lock before running user code. It either requeues at the end of a scheduling budget, or clears scheduled under the mailbox lock. It never locks the ready queue while holding the mailbox.
4. There are N OS threads running M Actor tasks using a **global ready FIFO queue**, not yet work-stealing. There is no CPU preemption: a blocking handler blocks that worker.
5. Actor IDs reserve a generation, but S0 never reuses a slot and always emits generation 1.
6. Actor panic via Rust unwind closes that Actor, discards queued messages, and leaves other worker threads alive. Aborting panics, SIGSEGV and FFI memory faults are outside this guarantee.
7. A successful local send confirms admission, not durable processing. Runtime shutdown discards queued work. Backpressure returns the original unaccepted message.

## Required next implementation checkpoints

- RT-01: full lifecycle, generation reuse, cancellation and drain.
- RT-02: local deques, stealing, fairness/park-wake tests, benchmarks.
- MSG-01: Loom verification of enqueue/schedule races and bounded memory under load.
- SPEC-02/RFC-0003: CodeImage reference guards including callback, drop glue and continuation lifetime.
- LDR-01/HOT-01: versioned native image loading, canonical shadow-state migration, rollback and old-code retention.
- Gate S0: upgrade V1 to V2 without dropping TCP sessions, verify no mixed layouts or premature unload, and run Linux + Windows regression tests.

## Verification status

Not compiled or tested in the originating execution environment (Rust toolchain not installed). Run:

    cargo fmt --all -- --check
    cargo test --workspace
    cargo clippy --workspace --all-targets -- -D warnings
    cargo run -p actor-counter

Do not merge to main until these pass.
