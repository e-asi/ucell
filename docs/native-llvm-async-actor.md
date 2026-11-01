# Native LLVM Async Actor — read-only snapshot integration

Development branch: `feature/runtime-s0`.
Status: **source-only**, no compilation, runtime test, CI, sanitizer,
native unload test or benchmark has been performed.

## Implemented compiler → Host path

```text
.cer actor state / async on Handler
  |
  +-> validate unique state IDs, handler IDs, scalar field/argument types
  +-> rewrite each read of state.field to immutable snapshot frame slot
  +-> explicitly reject state mutation or unsupported raw field access
  +-> typed async MIR / explicit await transitions
  +-> native LLVM scalar state-machine (machine.ll)
  +-> GuestAsyncV1 Rust canonical frame/effect/reply bridge
  |
  +-> actor-async-contract.bin (canonical signed-release manifest)
  |
  v
VersionedActorRef.snapshot_ticket()
  |
  v
ReleaseManager.spawn_native_actor_snapshot(...)
  |
  +-> match StateTicket.release_id to a still-prepared CodeImage
  +-> match Actor type ID + exact Schema generation
  +-> retain Continuation ImagePin against that CodeImage
  +-> decode manifest and validate state/handler/argument fields
  +-> construct canonical GuestAsyncV1 START frame
  +-> NativeMachine validates native library type/schema table
  +-> AsyncHost Actor mailbox turns / awaited effect / reply correlation
```

## Single-CodeImage Hybrid Actor profile

The `ucellc actor-hybrid-llvm-generate` backend now combines
one or more synchronous LLVM handlers with **1–64** distinct
asynchronous LLVM Handlers in a single generated Rust cdylib.
It emits two native IR files (`actor.ll` and `machine.ll`),
with a separate machine function and canonical continuation FRAME_ID
for each asynchronous Handler, then links both compiled objects and
both ABI bridges into ONE CodeImage.

```shell
ucellc actor-hybrid-llvm-generate wallet.cer Wallet 1 OUT_DIR
ucellc actor-hybrid-llvm-build wallet.cer Wallet 1 OUT_DIR
```

Only the synchronous Rust bridge exports `ucell_guest_v1`.
The asynchronous bridges live in separate nested Rust modules,
hide their duplicate ABI entrypoints and expose their independently
generated `FRAME_ID` and C ABI resume only to the parent dispatcher.
Exactly ONE public `ucell_guest_async_v1` export selects the
correct nested Handler.

The signed ARB carries one canonical
`metadata/actor-async-contract.bin` resource containing a bounded
`AsyncActorDirectory` of typed Handler contracts. START frames have
the extra `Record[3]=U64(method_id)` selector. The dispatcher
validates it against the generated Handler ID table, strips field 3
and forwards the legacy 2-field START frame to the selected bridge.

On REPLY/TIMEOUT, a continuation's saved frame contains
`Record[5]=Bytes(FRAME_ID)` as produced by its original LLVM
machine. Dispatch compares the exact 32-byte fingerprint and resumes
ONLY that native Handler, even if two Handlers share an await ordinal.
Unknown frame IDs fail closed; no native function pointer or state
reference is included in the frame.

The signed CodeImage is the common unload/retention root.
`ReleaseManager::spawn_actor_async_message` accepts a
`VersionedActorRef` and canonical message, atomically snapshots
the current Actor via `StateTicket`, then selects the matching
signed directory entry and old/current prepared CodeImage without
blocking an Actor scheduler worker.

The synchronous MessageCatalog currently lists only synchronous
Handlers. Asynchronous admission remains a separate explicit API;
ordinary `VersionedActorRef::send` does NOT transparently start
an AsyncSession yet.

## Snapshot semantics

An async Handler **reads state from the moment of launch**, not live
mutable Actor state at each resume. This is a deliberate consistency
choice: there is no `&mut ActorState` or native pointer in its serialized
continuation frame. Each `state.field` read maps to a compiler-reserved
scalar parameter (i64/u64/bool). All snapshot parameters are listed
before Handler message parameters.

The Host uses `VersionedActorRef::snapshot_ticket()` to capture
the Actor's original state and release identity atomically under its
existing lock. The ticket includes release ID, Actor type ID, Schema
version, revision, and canonical bytes.

`AsyncActorSnapshotContract::make_start_frame` validates and
materializes the state under the exact declared schema, checks the
canonical `message[0]=U64(handler_id)` and all numbered arguments,
then emits:
`Record { 1:U64(instance), 2:Array(snapshot_fields ++ message_args) }`.

A continuation can finish using this old immutable snapshot even
after other messages mutate the Actor or a newer default release is
activated. It **cannot directly commit stale state**; to introduce
state-changing await semantics, the resumed turn must submit a
separate `StateTicket` optimistic commit to the Actor mailbox,
which rejects any changed release/revision/state bytes. Direct
`state.field += value` within async is presently rejected.

## Signed CodeImage identity

The generated Actor async project has its own GuestAsyncV1 native
library and canonical `actor-async-contract.bin` metadata. The
manifest contains a format tag, full u128 Actor type ID, schema
version, Handler ID, qualified name, state IDs/types in *declared
order* and parameter types in *declared order*.

The manifest is a canonical bounded ucell-schema Value binary.
Both compiler and Host reuse the same encode/decode and strict
validation library. A `Continuation` ImagePin must be retained,
and `NativeMachine::new` checks GuestAsyncV1 type/schema identity.

**Signed-release integration now exists:** package
`actor-async-contract.bin` under the ARB entry path
`metadata/actor-async-contract.bin` with resource kind 2.
`ReleaseManager::prepare` verifies the Ed25519-signed ARB first,
then decodes and validates this exact entry against the prepared
Actor Schema. If this metadata exists, prepare also demands a
compatible `ucell_guest_async_v1` native export BEFORE publication.
The authenticated manifest bytes are retained in Prepared release
metadata. `ReleaseManager::spawn_native_actor_snapshot` reads them
from this entry rather than accepting a free-floating sidecar.

The lower-level `ucell_async_host::spawn_native_actor_snapshot_pinned`
still accepts supplied bytes, for trusted Host integrations only.
Callers using it directly MUST independently authenticate those
bytes as part of the SAME signed release; field/type checks alone
are not cryptographic authentication.

The signed CodeImage pin survives suspend, resume, timeout,
cancellation and final continuation destruction.

Unlike new Actors, an existing old-version Actor remains tied to its
old `StateTicket.release_id` after the GLOBAL default release
switches. ReleaseManager allows its continuation if that old
CodeImage remains prepared and pinned, but never silently maps an
old snapshot into the new native library.

## CLI

```shell
ucellc actor-async-llvm-generate wallet.cer Wallet.Quote 1 OUT_DIR
ucellc actor-async-llvm-build    wallet.cer Wallet.Quote 1 OUT_DIR
```

Generated `src/lib.rs`, `machine.ll`, `Cargo.toml`,
`build.rs`, `async-schema.txt` and
`actor-async-contract.bin`. See
`examples/cer-llvm-async-actor/`.

## Mailbox-ordered routing and post-await state commits

The Host now has an opt-in signed routing façade,
`ReleaseManager::route_actor_message`. It chooses between
`RoutedActorMessage::Synchronous` and
`RoutedActorMessage::Asynchronous`, based on the signed prepared
CodeImage's method directory. Both routes participate in the
Actor's bounded mailbox:

- Sync: `submit_release_bound` checks the exact CodeImage release
  under the same state lock as dispatch, rejecting a competing
  migration with `GuestError::Version`.
- Async: `submit_snapshot` enqueues a ticket-capture turn after
  earlier sync messages. `PendingAsyncRoute::try_start` polls
  that receipt without blocking an Actor worker, checks the
  selected original release and then starts GuestAsyncV1.
- For a state-changing async operation, use
  `try_start_for_commit` (or
  `spawn_actor_async_message_for_commit`) and poll the resulting
  `AsyncCommitSession`. A trusted Host mapper translates the
  completed canonical result to a candidate next state; the
  Actor mailbox CAS compares the captured release/type/schema,
  state revision and exact previous snapshot.
- On mailbox-full admission, the candidate state remains owned
  by the coordinator and may be retried WITHOUT reexecuting the
  native async effect or mapper. A committed revision is terminal
  and not enqueued twice.

A native continuation's effects are not rolled back by cancellation
or timeout; exactly-once external I/O remains dependent on durable
effect identity and idempotency. Ordinary
`VersionedActorRef::send()` has NOT been silently redirected to
the Host router. See `docs/async-actor-mailbox-cas.md`.

## Deliberate restrictions

- Standalone native GuestAsyncV1 targets one Actor.Handler.
  Hybrid combines synchronous LLVM Handlers and 1–64 async Handlers
  in one CodeImage, with signed directory and FRAME_ID routing;
  ordinary Actor mailbox send-to-AsyncSession integration and
  truly concurrent stateful async Handler commits remain OPEN.
- Snapshot fields and Handler arguments are scalar i64/u64/bool,
  with at most 256 fields and 64 explicit message arguments.
- No async state writes, Actor constructor parameters, raw field
  pointers, arbitrary FFI calls, aggregate state or stored callbacks.
- Await is supported through existing typed continuation MIR and
  GuestAsyncV1, with its current straight-line/supported branch
  restrictions; arbitrary nested await/loops are not yet lowered.
- Verified ARB metadata extraction and hybrid code generation now exist,
  but the CLI still emits a standalone contract/directory file: automated packing of
  `metadata/actor-async-contract.bin` into the signed release,
  multi-handler hybrid packaging, direct Actor mailbox start
  routing, durable upgrade recovery, scheduler fairness, arbitrary
  effect safety and native unload proof remain incomplete.
- Some unverified compiler source and regression tests may still
  need changes once the unified build/ABI validation stage starts.
