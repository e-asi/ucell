# Native LLVM Async Actor — state snapshot contract

This example demonstrates compiler-generated LLVM continuation state
machines with a **read-only snapshot** of an Actor's scalar state,
validated under the same stable Actor type ID and schema version.

The new compiler command is:

```shell
cargo run -p ucellc -- actor-async-llvm-generate examples/cer-llvm-async-actor/main.cer Wallet.Quote 1 ./out/async-wallet
```

The generated project contains:

- `machine.ll`: compiled native scalar continuation
- `src/lib.rs`: canonical GuestAsyncV1 frame/effect/reply bridge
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

This is **source-only and uncompiled**. The async Actor has a separate
GuestAsyncV1 output library, not yet a single multi-handler hybrid
GuestV1/GuestAsyncV1 CodeImage. Pending work: multiple async handlers,
atomic packaging of manifests with signed bundles, direct Actor
mailbox integration, reliable effect quotas, scheduler fairness,
and an end-to-end native hot-upgrade test.
