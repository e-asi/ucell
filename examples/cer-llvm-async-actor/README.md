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
for `Deposit` (sync GuestV1), `Quote` and `Audit`
(both async GuestAsyncV1) in one signed native library:

```shell
cargo run -p ucellc -- actor-hybrid-llvm-generate examples/cer-llvm-async-actor/main.cer Wallet 1 ./out/hybrid-wallet
```

Both commands generate sources only; the matching `-build` commands
run Cargo and Clang during a later explicit validation stage.

The generated projects contain:

- `machine.ll`: compiled native scalar continuation
- `actor.ll`: native synchronous Handler cores (hybrid mode only)
- `src/lib.rs`: canonical GuestAsyncV1 frame/effect/reply bridge;
  hybrid mode also exports the canonical synchronous GuestV1 ABI,
  with a single dispatcher for all native async handlers
- `build.rs`: links the LLVM body into the async guest cdylib
- `actor-async-contract.bin`: canonical signed Hybrid
  AsyncActorDirectory containing both Quote and Audit IDs,
  field snapshots, parameters and Schema identity
- `async-schema.txt`: human-readable frame and handler metadata

The release packager places the generated file at the signed ARB
resource path `metadata/actor-async-contract.bin` (kind 2).
`ReleaseManager::prepare` verifies its Ed25519 signature and exact
Actor Schema, and rejects a library lacking a compatible
`ucell_guest_async_v1` export. The release manager retains the
authenticated bytes itself; no loose, caller-supplied contract is
allowed in its high-level spawn API.

Obtain a consistent `VersionedActorRef::snapshot_ticket()` and
invoke `ReleaseManager::spawn_actor_async_message` with the
`VersionedActorRef`, canonical Actor message and instance ID,
or use `spawn_native_actor_snapshot` with an explicitly captured
ticket. The signed directory selects the Handler by message ID,
and the same prepared CodeImage is pinned across awaits. This checks original old-release identity and
pins that CodeImage across the entire continuation, even after a
new global default release has been activated.

The Actor snapshot is immutable across await. If the Actor changes
state or upgrades meanwhile, this asynchronous operation may finish
using its old snapshot, but cannot overwrite the current Actor state.
Any future async state write requires a separate mailbox commit using
the original StateTicket/revision fence. No direct mutable state
pointer survives await.

This is **source-only and uncompiled**. Hybrid mode builds both
entrypoints into the same CodeImage but now supports 1–64 async Handlers sharing ONE
GuestAsyncV1 export, with FRAME_ID-isolated resume routing.
Async messages still need explicit Host-side admission (not the
ordinary synchronous wire dispatch). Pending work: authenticated
multi-Handler hot-upgrade execution tests,
atomic packaging of manifests with signed bundles, direct Actor
mailbox integration, reliable effect quotas, scheduler fairness,
and an end-to-end native hot-upgrade test.
