# ucellc compiler status (experimental)

Language files use the .cer suffix; compiler executable: ucellc.

Implemented: UTF-8 lexer with byte spans, function/Actor/upgrade syntax, preliminary name/type checking, i64 arithmetic lowering with explicit overflow checks, clang-based native build for the scalar function subset.

Usage:

    cargo run -p ucellc -- check examples/hello/main.cer
    cargo run -p ucellc -- emit-llvm examples/hello/main.cer
    cargo run -p ucellc -- build examples/hello/main.cer
    cargo run -p ucellc -- run examples/hello/main.cer

Missing: Actor codegen, stackless continuation ABI, comprehensive HIR/MIR, borrowing/ownership, generic functions, all match/effect checks, semantic state-schema generation, official ABI, LSP, and complete ARB integration. No compile/test performed at this stage.

## Typed scalar MIR and LLVM calling convention (source milestone)

The scalar compiler now builds a complete module-level function
signature table **before** lowering bodies. Direct i64, u64 and bool
functions can call one another, with exact argument/return checks in
MIR. Nonnegative integer literals may be explicitly coerced to u64
when the destination function parameter is known to be unsigned.

LLVM uses `i1` for bool function arguments and returns, and `i64`
for i64/u64 (signed versus unsigned arithmetic/ordering is preserved
by the MIR operator and LLVM instruction). The synthetic C `main`
wrapper extends a bool `i1` result to `i32` rather than incorrectly
treating it as a 64-bit return value.

`ucellc emit-mir` now lowers the synchronous scalar functions with
their full module-level signatures. It does not silently include Actor
or async entries in the scalar backend. The native Actor GuestV1 and
async GuestAsyncV1 paths remain separate experimental compilers.

Type checking still does **not** implement generic functions,
stateful Actor CFG lowering, typed unit-returning call expressions,
indirect native function pointers, aggregate ABI, full ownership
analysis or native hot-code unload proof. No compiler invocation or
unit/golden test has been executed in this phase.

## Native Actor bootstrap

A temporary codegen backend now translates synchronous scalar Actor handlers
to a Rust cdylib implementing the same trusted guest ABI as the handwritten
native example. This is an incremental bridge, not the final LLVM Actor
compiler. The generated source is explicit and inspectable; it rejects
unsupported async handlers, function calls, constructor parameters, custom
upgrade blocks and non-scalar state rather than silently ignoring them.

All state fields and handlers require stable, unique nonzero IDs:
- state { @id(1) gold: i64 = 0 }
- on @id(1) Deposit(amount: i64) -> i64 { ... }

A conservative, source-only compatibility command checks previously
published field IDs and handler signatures. Versioned default migration
adds only fields with typed defaults and verifies the canonical result.

The generated ABI descriptor carries the native Actor TYPE ID in two 64-bit
C-compatible halves and a schema version. The host refuses a mismatched
type identity, even when schema version matches.

Source-only demonstrations and scripts are in examples/cer-player,
examples/cer-native-upgrade and scripts/cer-native-spike-*.

## Direct LLVM native synchronous Actor Handler source backend

The new `ucellc actor-llvm-generate` command translates the synchronous
scalar Actor Handler body directly to LLVM machine-code IR, while
retaining the canonical GuestV1 ABI in a Rust bridge. Each handler
gets a stable `ucell_actor_<Actor>_<Handler>_core` native symbol.
Its inputs and outputs are i64 bit patterns (bool normalized 0/1);
checked overflow/division and loop-budget failures return GuestStatus
Failed rather than calling a host-killing LLVM trap.

The compiler packages native handler objects, generated Rust GuestV1
bridge, canonical Schema, type ID, migration, initial state and
MessageCatalog into the same cdylib. The output ABI bridge checks
overlapping writable spans and descriptor buffers before copying
canonical encoded state/replies. The original Rust bootstrap Actor
backend remains available separately.

The generic MIR and Actor MIR now lower Boolean `&&` and `||` using
real CFG short-circuit branches rather than eagerly evaluating RHS.

```text
ucellc actor-llvm-generate main.cer ACTOR VERSION OUT_DIR
ucellc actor-llvm-build main.cer ACTOR VERSION OUT_DIR
```

See `docs/native-llvm-actor.md` and `examples/cer-llvm-actor/`.
**SOURCE ONLY:** This implementation has not been compiled or run.
Direct Actor Async/await, arbitrary calls, aggregate state, native
yield/resume scheduling, linking and unload stress tests remain open.

## Read-only Async Actor native LLVM snapshot profile

The compiler can now lower an Actor's `async on @id(...)`
Handler with scalar state reads into the existing LLVM-native
GuestAsyncV1 state machine. Each `state.field` is rewritten to
a private immutable frame parameter, supplied from an atomically
captured `VersionedActorRef::snapshot_ticket()`. Direct async
mutation of Actor state, raw state borrows and unsupported
nested awaits are explicitly rejected.

The new `actor-async-llvm-generate` command outputs both native
LLVM continuation source and a canonical
`actor-async-contract.bin` manifest. The shared `ucell-schema`
contract validates Actor type ID, schema version, Handler ID,
ordered state field IDs/kinds and message argument kinds.

The Host and ReleaseManager now support version-bound admission:
a verified ARB entry
`metadata/actor-async-contract.bin` (kind 2) is parsed during
signed prepare; an associated GuestAsyncV1 export is required
before publication. A `StateTicket` tied to an old still-prepared
release can start on its own old CodeImage even after a newer
default release is activated.

See `docs/native-llvm-async-actor.md` and
`examples/cer-llvm-async-actor/`. Source implementation only:
NO compilation, tests or runtime execution was performed.
Multiple async handlers in one hybrid image, async state writes
via mailbox CAS, autonomous routing, complete hot-upgrade restore
and performance validation remain incomplete.

## One-CodeImage LLVM hybrid Actor profile

The compiler now has a restricted hybrid project generator:

```text
ucellc actor-hybrid-llvm-generate source.cer ACTOR VERSION OUT_DIR
ucellc actor-hybrid-llvm-build source.cer ACTOR VERSION OUT_DIR
```

It compiles one or more synchronous scalar Actor Handlers using the
direct LLVM Actor CFG backend and up to 64 independent `async on`
Handlers using typed LLVM continuations, then links the native
objects into ONE GuestV1 + GuestAsyncV1 cdylib/CodeImage.
Only one public GuestAsyncV1 table exists. START frames are dispatched
by signed Handler message IDs; resumed frames are dispatched by
the original machine's 32-byte FRAME_ID, ensuring precise
version/Handler routing across outstanding await operations.
The generated Rust bridge retains canonical state Schema, migration,
GuestV1 and the read-only Async Actor snapshot frame protocol.
Both ABI tables must match the same Actor type ID/schema version.

The generated project emits `actor.ll`, `machine.ll`,
a bounded `AsyncActorDirectory` in `actor-async-contract.bin`,
`build.rs`, `src/lib.rs`, state and synchronous message metadata. The release packager must
place the contract at `metadata/actor-async-contract.bin`
inside the Ed25519-signed ARB. The ReleaseManager now rejects
metadata that does not match the schema or a compatible
GuestAsyncV1 export BEFORE publishing the CodeImage.

Current restrictions: no automatic async dispatch from ordinary
synchronous wire MessageCatalog; explicit
`ReleaseManager::spawn_actor_async_message` now snapshots the
Actor and routes its signed async Handler without blocking
scheduler workers. No async state mutation/transaction CAS lowering, no general-purpose FFI, aggregate state or complete
scheduler yield/resume. All work remains SOURCE ONLY:
no compilation/tests/CI/benchmarks were run.
