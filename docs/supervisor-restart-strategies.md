# Supervisor restart strategies and policies (source-only)

The bounded ucell Actor supervisor now supports three structural restart
strategies (without changing the original `Supervisor::new` API):

| Strategy | On a restartable child exit |
|---|---|
| `OneForOne` | Only the failed child is replaced. |
| `OneForAll` | All siblings are closed in reverse order; eligible children are replaced in declaration order. |
| `RestForOne` | From the earliest failed child to the final child, close in reverse order and replace in declaration order. |

`Supervisor::with_strategy(rt,max_restarts,within,strategy)` selects a
strategy. `Supervisor::new` defaults to `OneForOne`.

Each child can specify a `RestartPolicy` via `add_with_policy`:

- `Permanent`: restart on `Panicked` or normal `HandlerStopped`.
- `Transient`: restart on `Panicked` only. Default for `add`.
- `Temporary`: never automatically restart, even when a sibling
  triggers a `OneForAll` or `RestForOne` group shutdown.
- `ExplicitClose` from an administrative close is never a trigger
  and cannot be resurrected by a later sibling failure. An already
  stopped transient child is likewise not revived.

The supervisor detects eligible child exits when `poll()` is called
or a bounded one-slot Actor-exit channel wakes `wait_and_poll(timeout)`.
It determines the affected group, decides which children may be
*replaced*, then checks the entire batch against a sliding-window budget
BEFORE closing a healthy sibling. Every individual replacement counts
toward the restart budget. An exceeded budget becomes a persistent
`RestartLimit` error. Notifications are coalesced: the management
thread always rereads the authoritative Actor status after awakening.

Children are closed before replacement publication. The batch remains
pending until EVERY affected old Actor has acknowledged quiescence:
its handler stack has returned and all abandoned mailbox messages have
finished dropping outside the mailbox lock. No healthy sibling can be
replaced while another sibling is still executing. A new Actor
registers its monitor before replacement address publication. 
SupervisedRef keeps a shared pointer to each child and serializes
sending with address replacement, so subsequent lookups use the new ActorId.
A child factory panic is isolated with `catch_unwind` on the supervisor
management caller, and any failed replacement leaves a persistent
`Spawn` or `FactoryPanicked` error instead of falsely declaring
a healthy supervision tree. The Host must reconstruct or shut down a
terminally failed supervisor; there is no automatic retry of a partial
batch.


## Checked initial child construction

Use `Supervisor::try_add(capacity,factory)` or
`Supervisor::try_add_with_policy(capacity,policy,factory)` when a Host
cannot tolerate arbitrary user factory panics escaping a management thread.
These methods catch Rust unwinding panics, returning
`SupervisorError::FactoryPanicked`. The factory must return a handler
and the Runtime spawn must succeed before a new child/address is
published; failures do not leave a half-registered child.

Unlike a failed replacement of an existing tree, an initial factory
panic leaves the supervisor usable: the caller can correct the factory
and add another child. `SupervisorError::Spawn` preserves the Runtime
error, and `Closed` or the stored terminal error are surfaced if
the tree is no longer accepting new children.

The original `add` and `add_with_policy` methods are kept for source
compatibility. They retain their earlier `RuntimeError` return types,
and their initial user factory execution remains non-isolated.
Prefer the checked APIs in new Host orchestration.

## Supervisor ownership and shutdown

`shutdown()` is idempotent, closes child message admission in reverse
declaration order, and marks the supervisor stopped. After shutdown,
`poll()` returns `SupervisorError::Closed` and `add`/
`add_with_policy` reject further child admission. Dropping the
`Supervisor` also calls shutdown, so a management Host dropping a
supervision tree cannot leave its owned Actors accepting messages.
Existing cloned `SupervisedRef` handles then return `SendError::Closed`.

Shutdown does not force an in-flight handler to stop executing or
reclaim its outstanding native side effects. The runtime's Actor
handler cancellation/acknowledgement barrier is still future work.
Restart factory panics are caught and converted to sticky
`FactoryPanicked` errors; the initial factory passed to `add`
remains subject to the existing non-isolated construction API.

## Critical limitations

This is STILL a source-only prototype; it is not OTP-complete:

- Host-driven event delivery uses a bounded, coalesced channel. The
  Host must invoke `wait_and_poll(timeout)` or `poll()` on its
  management thread; there is no independently hosted supervisor actor.
- An Actor `close()` prevents **new** mailbox admission but does NOT
  preempt a running native handler. Restart now waits for that handler
  to finish and for abandoned mailbox destructors to complete; a
  handler that never returns therefore stalls its restart batch.
  Background effects or external callbacks detached from the Actor
  are NOT covered by this barrier. No distributed/transactional fence.
- No durable state/queued message migration, children dynamic
  deletion, multi-node supervisor recovery, automatic backoff,
  or process-tree lifetime escalation on terminal errors.
- User-defined initial factory execution in `add` is not yet
  panic-isolated. Aborting/native faults are not catchable by Rust
  `catch_unwind`.
- `Temporary` children stay as closed supervised addresses after a
  group shutdown. Full dynamic child-spec removal is not yet modeled.

Added source regression coverage for all three restart strategies,
restart budget preflight, policy distinctions, administrative close,
and restart-factory panic. No compilation, tests or benchmarking were
performed per user-requested development order.
