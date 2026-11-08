# Native LLVM Actor Handler backend (source-first milestone)

Branch: `feature/runtime-s0`. No compilation, test execution, Clang
invocation, ABI audit, hot-upgrade execution or performance claim is made.

## Goal and implemented path

The default `actor-generate` command emits an experimental Rust
bootstrap GuestV1 implementation for synchronous scalar .cer Actors.
The new `actor-llvm-generate` / `actor-llvm-build` commands retain the
**same canonical GuestV1, schema, initial state, type identity, message
catalogue and migration behavior**, but move the actual Handler
arithmetic/control flow into LLVM native machine code.

```text
Actor .cer source
    |
    +-- actor schema and stable field/handler ID analysis
    |      -> canonical initial-state.bin
    |      -> message-catalog.bin
    |      -> state-schema.txt
    |      -> generated Rust GuestV1 bridge
    |
    +-- Actor state.field -> private scalar field binding
           -> verified CFG MIR (i64/u64/bool)
           -> checked native LLVM handler core(s)
           -> actor.ll
                  |
                  v
         build.rs -> target Clang object
                  |
                  v
    one versioned cdylib containing LLVM bodies + Rust GuestV1
                  |
                  v
    ReleaseManager / signed CodeImage / Actor handler residency
```

## Native scalar core calling convention

Each per-handler LLVM core exports exactly one
`ucell_actor_<Actor>_<Handler>_core` symbol with `i32` status.
Arguments comprise:

1. All Actor state fields, in source/schema order, one `i64` bit
   pattern per value.
2. All message arguments, in declaration order, one `i64` each.
3. One `ptr` output per Actor state field and, when a Handler
   returns a value, one additional `ptr` reply output.

The Rust ABI wrapper normalizes bool to 0/1; unsigned `u64` maps
bijectively to the same 64-bit `i64` bit pattern at the native FFI
boundary. Internally, LLVM type-checks bool as `i1` and uses proper
unsigned checked arithmetic and ordering for `u64`.

On successful completion, LLVM writes updated state fields and
optional reply into the provided private stack cells and returns
0. The canonical Rust bridge converts the scalars back into
`ucell_schema::Value` and serializes the complete next state and
reply. No native pointers are stored in Actor state or mailbox data.

Checked overflow/division errors and exhausted loop budget return
status 3, rather than calling LLVM `trap`: a malformed Actor message
must never terminate the entire multi-Actor VM. Every error path
reaches a status return *before* native output stores. The Rust bridge
refuses nonzero status and makes no canonical state commit.

## Version identity and hot-update boundary

A generated library contains its GuestV1 entry table, type ID,
schema version, canonical migration function and all LLVM Handler
machine-code symbols in the SAME cdylib. It does not dynamically
link a mutable second handler library into a stable Rust wrapper.

The existing ReleaseManager and `CodeImage` pinning rules still apply:
old async callbacks, pending messages, native receipts, Actor handlers
and native drop glue must retain the old signed CodeImage until
their last use. Adding a direct LLVM body does not waive this rule.

## Deliberate restrictions

- Synchronous scalar `i64`, `u64` and `bool` Actor fields,
  message parameters, locals and return values only.
- Checked arithmetic, conditional branches, loops with finite
  per-handler budget; source `state.field` references are rewritten
  into validated private MIR bindings.
- No direct effectful or foreign function calls, indirect calls,
  custom upgrade bodies, constructor parameters, generic/aggregate
  values, arbitrary field dereference, or async Actor Handler
  continuation integration yet.
- Boolean `&&` / `||` now use genuine short-circuit MIR CFG
  branches, including nested expressions; a non-selected RHS never
  evaluates, including its potential arithmetic or call errors.
- The model is *not* a fully direct C/LLVM-only GuestV1 implementation:
  canonical schema/wire/migration/ABI lives in the trusted generated
  Rust bridge. The computational Handler body is native LLVM.
- No direct compiler-generated Actor scheduler yield/preemption:
  a finite Handler loop-budget failure still aborts that Handler
  rather than suspending it to resume in the scheduler.
- Rust guest migration and C ABI output buffer alias/overlap safety
  require the deferred executable validation and adversarial tests.
  The generated GuestV1 bridge now also checks descriptor and writable
  output-buffer overlap before copying canonical state/reply bytes.
  Existing signed release and safety gates remain unverified.

## New commands and artifacts

```shell
ucellc actor-llvm-generate input.cer ACTOR VERSION OUT_DIR
ucellc actor-llvm-build    input.cer ACTOR VERSION OUT_DIR
```

The generator creates `src/lib.rs`, `actor.ll`, `build.rs`,
`Cargo.toml`, `initial-state.bin`, `state-schema.txt` and
`message-catalog.bin`.

The build command is available for the later verification phase;
it has **not been executed**. The source example is in
`examples/cer-llvm-actor/`.

Source-only regression fixtures compare the original bootstrap
Schema, initial bytes and catalogue against the new LLVM backend.
They also assert exact FFI symbol shapes, nontrapping error paths,
independent multiple Handler symbols and explicit rejection of
unlowered features.

## Next implementation goals

1. Typed unit calls, aggregates and richer Actor expression forms.
2. Native async Actor Handler continuation + mailbox/effect protocol.
3. Direct compiler-generated Actor dispatch scheduling budget/yield.
4. Native CodeImage unload stress, ABI compatibility, signed release
   upgrades, migration rollback and cross-platform Clang validation.
5. Remove bootstrap Rust Handler execution only after parity, safety
   and performance gates are met.
