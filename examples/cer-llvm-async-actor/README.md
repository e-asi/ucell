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

The Host must authenticate `actor-async-contract.bin` as belonging
to the **same signed release** as the async guest DLL/SO. Load the
manifest through `ucell_schema::AsyncActorSnapshotContract::decode`;
create a consistent `VersionedActorRef::snapshot_ticket()` and use
`ReleaseManager::spawn_native_actor_snapshot` to validate the Actor
release, schema and handler before spawning a continuation.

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
