# Actor Async admission: bounded slots, durable IDs and cancellation

Status: **source implementation, not compiled or executed**.
Development branch `feature/runtime-s0`, as part of the S0 runtime
and LLVM Actor/GuestAsyncV1 implementation work.

## Instance identity

GuestAsyncV1 encodes await request correlation using a 32-bit instance
and a 32-bit await ordinal, yielding one `u64` request ID.
Supplying a guessed/recycled instance ID can make a late reply look
like a reply to a different native continuation.

The new `ucell_release::AsyncAdmission` allocates monotonically
increasing nonzero `u32` IDs. It is shared across all Actor slots,
generations and CodeImage releases managed by one ReleaseManager.

For normal production-path ReleaseManager instances the allocator
uses a **separate crash-consistent CounterJournal** at
`<private cache>/actor-async-instances.counterlog`. On first use
of a new block, it reserves up to 65536 future IDs by calling
`CounterJournal::advance(highest)` and waiting for the journal's
sync before publishing the first ID. Subsequent reservations in that
block are in-memory only. A process crash skips unused IDs in the
last durably reserved block.

A journal error rejects admission; the allocator must not issue
an ID from a block it has not reserved. `u32::MAX` is a hard
exhaustion boundary: no wraparound, modulo reuse or silent reset.

Security limitations: CounterJournal cannot detect rollback of
an entire disk snapshot, has no cross-process lock and does not
solve machine/cluster-wide ID allocation. Multiple Host processes,
durable continuation restoration across independently rolled-back
disks and replicated Actor ownership require an external epoch,
lease/consensus and stable instance namespace. Until that is
implemented, the same private cache must be exclusive to one
ReleaseManager process.

## Admission limits

Each ReleaseManager has a shared bounded pool. The default limits:

- 1024 outstanding routed/allocated Actor-native continuations
  across the Host;
- 32 outstanding routed/allocated continuations per ActorId
  (slot + generation).

`ReleaseManager::set_actor_async_limits(global,per_actor)` updates
limits atomically; zero is invalid. Lowering a limit does not kill
work already admitted. Every new reservation checks BOTH limits
under one mutex. `actor_async_stats()` reports active permits,
Actor count, next candidate ID and current limits.

These permits are reserved BEFORE a signed async message is queued
for its ordered Actor mailbox snapshot. A mailbox-full rejection
drops the permit and returns the exact original canonical message.
An unstarted `PendingAsyncRoute` owns its permit; dropping it or
calling `cancel_pending()` frees that permit without executing
any native effect.

Once `try_start_allocated()` or
`try_start_for_commit_allocated()` starts the continuation, the
permit is moved into the AsyncHost effect callback closure that
the continuation actor owns through terminal cleanup. Merely
dropping an `AsyncSession` receiver must not release an outstanding
quota, a native CodeImage pin or an in-flight effect.

The route's `instance()` returns `Some(id)` while pending,
and `None` after it is consumed. Legacy `try_start(id,...)`
still exists, but it rejects an ID different from its reserved
instance. The allocated variants are the preferred API.

The compatibility methods
`spawn_actor_async_message_allocated()` and
`spawn_actor_async_message_for_commit_allocated()` use the same
pool. They snapshot immediately rather than at a serialized mailbox
turn and should not be used as the ordinary message ingress route.

Legacy low-level methods that take arbitrary caller-supplied IDs
remain available for advanced integrations and currently BYPASS
this Host admission pool. They must provide independent identity
and quota guarantees; the new controls are not yet universal.

## Cancellation and release

For signed routed sessions, AsyncHost's opt-in
`cancel_when_dropped()` asks the continuation actor to cancel
if the result owner is abandoned. Ordinary standalone sessions
retain explicit-cancel behavior for backward compatibility.

A cancellation request may race with a queued callback, a full
Actor mailbox, external I/O or a completed effect. It is not
rollback or proof of termination. The permit is released only
when the native continuation's callback capture is actually
destroyed after terminal cleanup. An offloaded callback may
continue to hold that resource after the Actor has cancelled;
its own reference must be released before the quota is refunded.

`AsyncSession::cancel()` remains explicit, and effect backends
must still use real API deadlines, deduplicated request IDs,
fenced callbacks and properly bounded I/O drivers.

## Outstanding work

- Persisted and cluster-fenced Actor/instance epochs with
  safe multi-process allocation.
- Deadline enforcement, active effects per Actor, audit logs and
  automatic cancellation when the parent Actor closes.
- Automatic, nonblocking native async message dispatch from
  ordinary Actor `send()` and all wire ingress routes.
- Compilation, cross-platform Rust/LLVM/C ABI tests, fault
  injection across fsync boundaries, benchmark, native DLL unload,
  and high-contention concurrent cancellation stress tests.

The 65536-ID reservation block keeps the full u32 instance space
within the existing bounded CounterJournal size; small 4096-ID
blocks would fill that log before all available instance IDs were
issued. Unused reserved IDs are still skipped after a crash.
