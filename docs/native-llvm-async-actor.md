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

The new `ucellc actor-hybrid-llvm-generate` backend combines
one or more synchronous scalar LLVM handlers with **exactly one**
asynchronous LLVM Handler in a single generated Rust cdylib. It
emits two native IR files (`actor.ll` and `machine.ll`), then
links both compiled objects and both ABI bridges into ONE CodeImage.

```shell
ucellc actor-hybrid-llvm-generate wallet.cer Wallet 1 OUT_DIR
ucellc actor-hybrid-llvm-build wallet.cer Wallet 1 OUT_DIR
```

Only the synchronous Rust bridge exports `ucell_guest_v1`.
The asynchronous bridge lives in a nested Rust module, hides its
otherwise duplicated reject-sync GuestV1 entry, and exports exactly
one `ucell_guest_async_v1`. Both type ID/schema identities are
compared during generation, and the single signed ARB carries
`metadata/actor-async-contract.bin` for the async entry.

This design makes both native Handler kinds part of the same
signed CodeImage and subject to the same version pinning/unload
barrier. The synchronous MessageCatalog currently lists only
synchronous Handlers; asynchronous method admission must use the
explicit Host StateTicket/AsyncSession route. Multi-async routing
inside one hybrid image is not yet implemented.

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

## Deliberate restrictions

- Standalone native GuestAsyncV1 targets one Actor.Handler.
  The new restricted hybrid library combines sync native Handlers
  with ONE async Handler in the same CodeImage; full multi-async
  message multiplexing and automatic Actor mailbox routing
  remain unsupported.
- Snapshot fields and Handler arguments are scalar i64/u64/bool,
  with at most 256 fields and 64 explicit message arguments.
- No async state writes, Actor constructor parameters, raw field
  pointers, arbitrary FFI calls, aggregate state or stored callbacks.
- Await is supported through existing typed continuation MIR and
  GuestAsyncV1, with its current straight-line/supported branch
  restrictions; arbitrary nested await/loops are not yet lowered.
- Verified ARB metadata extraction and hybrid code generation now exist,
  but the CLI still emits a standalone contract file: automated packing of
  `metadata/actor-async-contract.bin` into the signed release,
  multi-handler hybrid packaging, direct Actor mailbox start
  routing, durable upgrade recovery, scheduler fairness, arbitrary
  effect safety and native unload proof remain incomplete.
- Some unverified compiler source and regression tests may still
  need changes once the unified build/ABI validation stage starts.
