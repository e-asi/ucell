# Native LLVM Async Actor — state snapshot contract

This example demonstrates compiler-generated LLVM continuation state
machines with a **read-only snapshot** of an Actor's scalar state,
validated under the same stable Actor type ID and schema version.

The compiler now has two source-generation modes. For a
standalone async-only GuestAsyncV1 library:

```shell
cargo run -p ucellc -- actor-async-llvm-generate examples/cer-llvm-async-actor/main.cer Wallet.Quote 1 ./out/async-wallet
```

For the **recommended restricted hybrid** using ONE native CodeImage
for both `Deposit` (sync GuestV1) and `Quote` (async GuestAsyncV1):

```shell
cargo run -p ucellc -- actor-hybrid-llvm-generate examples/cer-llvm-async-actor/main.cer Wallet 1 ./out/hybrid-wallet
```

Both commands generate sources only; the matching `-build` commands
run Cargo and Clang during a later explicit validation stage.

The generated projects contain:

- `machine.ll`: compiled native scalar continuation
- `actor.ll`: native synchronous Handler cores (hybrid mode only)
- `src/lib.rs`: canonical GuestAsyncV1 frame/effect/reply bridge;
  hybrid mode also exports the canonical synchronous GuestV1 ABI
- `build.rs`: links the LLVM body into the async guest cdylib
- `actor-async-contract.bin`: canonical, versioned Host-side
  snapshot/argument admission manifest
- `async-schema.txt`: human-readable frame and handler metadata

The release packager places the generated file at the signed ARB
resource path `metadata/actor-async-contract.bin` (kind 2).
`ReleaseManager::prepare` verifies its Ed25519 signature and exact
Actor Schema, and rejects a library lacking a compatible
`ucell_guest_async_v1` export. The release manager retains the
authenticated bytes itself; no loose, caller-supplied contract is
allowed in its high-level spawn API.

Obtain a consistent `VersionedActorRef::snapshot_ticket()` and
invoke `ReleaseManager::spawn_native_actor_snapshot` with that
ticket, canonical Actor message, instance ID and the ticket's
prepared release ID. This checks original old-release identity and
pins that CodeImage across the entire continuation, even after a
new global default release has been activated.

The Actor snapshot is immutable across await. If the Actor changes
state or upgrades meanwhile, this asynchronous operation may finish
using its old snapshot, but cannot overwrite the current Actor state.
Any future async state write requires a separate mailbox commit using
the original StateTicket/revision fence. No direct mutable state
pointer survives await.

This is **source-only and uncompiled**. Hybrid mode builds both
entrypoints into the same CodeImage but still supports only ONE async
Handler, and async messages need explicit Host-side routing (not the
ordinary synchronous wire dispatch). Pending work: multiple async handlers,
atomic packaging of manifests with signed bundles, direct Actor
mailbox integration, reliable effect quotas, scheduler fairness,
and an end-to-end native hot-upgrade test.
