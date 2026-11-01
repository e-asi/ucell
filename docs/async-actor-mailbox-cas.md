# Actor async mailbox routing and optimistic state commit

Status: committed **source only** in `feature/runtime-s0`. No code
compilation, tests, CI, native execution, native unloading, runtime
fuzzing or performance benchmarks have been run for this milestone.

## Why the mailbox boundary matters

An Actor is serialized by one Actor mailbox. A Host-side snapshot
taken ahead of already-enqueued synchronous requests could observe
older state. Similarly, choosing an async message handler from a
release observed outside the mailbox and executing the message after
migration could invoke a different version's synchronous function.

Two Actor mailbox commands now close these gaps:

- `submit_snapshot()` enqueues a pure snapshot operation. At this
  command's mailbox turn, ProgramCell reads state bytes, state
  revision, Actor type ID, schema version and the EXACT release ID
  under one lock. It does not execute Guest code or modify state.
- `submit_release_bound(expected_release, message)` enqueues a
  synchronous call. At the turn's execution, it checks the
  expected release against the actual installed CodeImage while
  holding the same migration/dispatch lock. A mismatch returns
  `GuestError::Version` without executing a handler.

Both operations are bounded by the existing Actor mailbox capacity.
`SnapshotReceipt` and `BoundCallReceipt` have nonblocking
`try_result()` methods; blocking `wait` is only for external
Host threads, never an Actor worker.

## Signed Host routing

`ReleaseManager::route_actor_message(actor,message)` is an
explicit Host-ingress route that reads only method metadata from the
verified Prepared release. It distinguishes registered async
MethodIds from other/synchronous messages.

- Synchronous => `RoutedActorMessage::Synchronous(BoundCallReceipt)`
  and release-bound execution under the Actor mailbox lock.
- Asynchronous => `RoutedActorMessage::Asynchronous(PendingAsyncRoute)`
  and a mailbox-ordered state-snapshot command.
- Full/stopped/closed mailbox => `RouteReject` retains the ORIGINAL
  canonical Value for Host retry or explicit overload rejection.
- A competing migration => synchronous turn is rejected before
  handler execution, or asynchronous snapshot/launch is rejected
  if its release differs from the selected signed CodeImage.

`PendingAsyncRoute::try_start()` is polled by a Host I/O/control
worker. It does not busy-wait. When its snapshot receipt arrives,
it resolves the original prepared release and signed async
directory, then starts one pinned GuestAsyncV1 continuation.

`PendingAsyncRoute::try_start_for_commit()` uses exactly that same
ticket and returns an `AsyncCommitSession`. Native spawn failure
is treated as terminal for that route: the caller must never
blindly replay potentially admitted effects.

This is **opt-in Host routing**. Normal
`VersionedActorRef::send()` remains synchronous; registering the
router automatically as every Actor's default sender, and
unifying all network ingress paths, are separate milestones.

## Await-completion → Actor state CAS

Native async handlers in this profile observe immutable state
snapshots across awaits. To write state, the Host MUST use the
existing Actor mailbox commit command rather than assigning
fields inside the continuation or mutating an Actor pointer.

`ReleaseManager::spawn_actor_async_message_for_commit()` captures
one ticket for both the start and eventual commit. Alternatively,
`PendingAsyncRoute::try_start_for_commit()` captures the ticket
in the mailbox-ordered async snapshot turn.

`AsyncCommitSession::poll_with(mapper)` is a nonblocking state
machine:

```text
Running native AsyncSession
       |
       | terminal success: canonical result Value decoded once
       v
Map(original StateTicket, result) -> candidate Actor Value
       |
       | mailbox full: retain SAME candidate; retry admission later
       v
Actor mailbox Commit(original StateTicket, candidate)
       |
       | mailbox execution checks release/type/schema/revision AND
       | exact original snapshot; materializes candidate via schema
       v
Committed(new_revision) OR StateConflict / Version / invalid schema
```

The mapper is trusted Host Rust code and must not block or use an
unpinned native function pointer. It is invoked at most once, even
if the Actor mailbox is full. Mapper panics are caught and reported
as `MapperPanicked`, not allowed to unwind through Actor code.

Once a Commit command has been queued, cancellation cannot
promise rollback. A timeout is not proof that an effect did not
happen. Successful `Committed(revision)` is cached as the terminal
session status; subsequent polls never send a duplicate commit.

This protects stale writes, but it is **not** a transaction with
external effects. Exactly-once external I/O still requires the
existing durable inbox/effect protocol and idempotent provider
operations. No automatic conflict retry/merge is performed.

## Crash-safe async instance allocation and admission credits

`ReleaseManager::route_actor_message` now reserves a nonzero native
async instance ID and a bounded credit **before** queuing the
Actor mailbox snapshot. Reservations count both waiting
`PendingAsyncRoute` objects and running native continuations.

The default limits are 1024 global and 32 per Actor; configure with
`set_actor_async_limits`. A full pool returns a `RouteReject`
containing the original canonical message, without starting a new
await or guessing an ID. Call `PendingAsyncRoute::instance()`
while the route is pending, or use the allocated start methods
to avoid passing IDs entirely.

Native IDs are reserved in durable 65536-ID blocks using a separate
private `CounterJournal`. Unused IDs are skipped after restart
rather than reused. The namespace is single-process and is NOT
yet safe against disk rollback or multi-process cluster reuse.

Pending routes support `cancel_pending()`. After native start,
the quota is held by the AsyncHost callback's lifetime, and
signed routed sessions enable best-effort cancel-on-drop.
Cancellation request does not imply effect rollback, terminal
cleanup or early quota release.

See `docs/async-instance-quota.md` for the persistent ID,
quota, cancellation and remaining multi-node fencing contract.

## Open items

- Automatic routing on ordinary Actor `send()` and all
  network/wire handlers without changing their version semantics.
- Per-Actor and global in-flight async/Effect credits, fairness,
  deadline enforcement and admission counters.
- First-class `.cer` syntax for transactional post-await state
  updates and compiler-generated candidate builders.
- Cluster-safe instance namespace/epoch fencing, active effect
  deadlines and coordinated cancellation after Actor termination
  or migration (single-process durable ID blocks now exist).
- End-to-end build and tests: LLVM IR validity, ABI compatibility,
  native frame routing, real rollback and race stress, ASAN/TSAN,
  DSO hot unload and performance compared with Erlang/OTP.

## Dedicated Effect workers and native callback protection

The signed Actor route now provides offloaded/timed variants for
native Effect callbacks. See `docs/async-effect-execution.md` for
global/per-Actor Effect quotas, bounded worker-pool scheduling,
admission-time deadlines, old CodeImage Callback pinning, parent
Actor close checks, and limits of best-effort cancellation.

## Parent exit-linked cancellation and stale timer cleanup

Routed AsyncSessions now register detachable Actor-exit callbacks
against the ORIGINAL parent Actor's quiescent-exit barrier. They
issue a nonblocking Cancel to the child continuation on parent
shutdown, with private-child close fallback for saturated mailboxes.
Each continuation drops its subscription on terminal cleanup,
including forced child closure. Replies admitted to the continuation
also cancel their corresponding tracked TimerId; an already-running
timer event can race but is rejected by the Frame request-ID fence.
See `docs/async-effect-execution.md` for full semantics.

## Unified network and Host sender façade

`ReleaseManager::bind_actor(actor)` now returns `RoutedActorRef`.
Its `send(Value)` method selects the signed synchronous or async
Actor message route automatically; `send_wire(WireEnvelope)`
performs versioned Schema conversion with an exact CodeImage release
fence and retains the original 128-bit request ID. `send_packet`
decodes canonical wire bytes and returns the EXACT input packet on
decode, version, signed routing or mailbox-admission failure, so
network ingress can apply its own overload and retry policy.
See `docs/unified-actor-send.md`. The old low-level
`VersionedActorRef::send` retains its synchronous semantics.
