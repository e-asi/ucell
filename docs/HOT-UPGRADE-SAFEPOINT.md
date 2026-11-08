# ucell Actor hot-upgrade safepoint — P1/P2 implementation contract

> **Current status: SOURCE ONLY.** This contract describes newly committed Rust source, not an accepted hot-update transaction. No Cargo build/check, unit tests, CI, LLVM verifier, sanitizer, native execution or benchmark was run during this development round.

## Goal

Allow a running Actor to reach a **reversible, non-terminal safepoint** while preserving its existing ActorId and handler allocation. This is different from `close_after_drain()`, which permanently exits the Actor and emits its one-shot exit notification. Reversible pause is intended for state/code-image cutovers whose target ABI has been verified independently.

## Runtime API

- `ActorRef<M>::request_pause_after_drain() -> Result<ActorPause<M>, PauseError>` closes **new** message admission immediately, but permits all already queued messages to execute to completion. It does not preempt native handlers.
- The issued `ActorPause` is an **exclusive, non-cloneable epoch capability**; the Actor can have at most one active pause request.
- `ActorPause::is_quiescent()` reports true only after there is no running handler, no scheduled token and no pending inbox message, while the Actor is still alive.
- `ActorPause::resume(self)` is the only public way to reopen admission after such a pause; it also permits canceling a not-yet-complete pause. The correct epoch must still be pending and the runtime/Actor must not have stopped.
- Dropping the pause token **does not resume** the Actor: unexpected exit from an upgrade path fails closed. Callers that lose the capability must close/recover the Actor under supervision rather than accepting messages into a possibly mixed release.
- `ActorRef::is_paused()` and `ActorStatus::{pause_requested,paused}` are **observations**, not resume privileges.
- Terminal `close()`, `close_after_drain()`, handler Stop/panic and runtime shutdown override a pending pause and cannot be undone by a token.

The scheduling implementation records `paused` under the same mailbox lock as a completed Handler turn. It uses that captured decision to return the old scheduling token instead of rereading a possibly resumed state and accidentally executing the next turn concurrently with a new ready token.

## Paused batch state migration

`ucell-upgrade` now depends on `ucell-runtime` for the capability type and exposes:

- `migrate_additive_paused_batch(&[(&ActorPause<M>, &VersionedCell)], target, schema)`
- `migrate_additive_paused_batch_bounded(..., max_prepared_bytes)`

Before preparing ANY new Actor state, both require:

1. Every supplied Actor pause capability is **quiescent**, not just requested.
2. Every ActorId is unique (one pause per Actor).
3. The existing bounded, all-cell compare-and-swap migration preflight: state type/schema, old version, revision, duplicate state cell and prepared-byte budget.
4. The new release `CodeImage` and schema must correspond; separate signed release verification and native ABI admission remain the release manager's responsibility.

On success, `BatchMigrationReceipt` contains the exact old code images, schemas, values and revisions used by the committed transaction. `verify_published(&cells)` checks that target version, target **Release ID** and Actor revisions still match. `rollback(&cells)` restores **all** previous states only if no intervening Actor turn/upgrade conflicts, and never partially restores a subset.

## Host-controlled release sequence

The release coordinator (not an Actor worker) should:

1. Verify package signature, full native ABI compatibility, schema adapter and release epoch. Pin both old and staged code images.
2. Request `ActorPause` for every participating Actor and retain the capabilities.
3. Poll `is_quiescent()` on each capability with a bounded timeout. Do not migrate yet if any Actor is still executing, stopped or unable to reach a safepoint.
4. Fence every in-flight async I/O, timer, FFI and external side effect that still belongs to the old release. **Current ActorPause only covers Actor handler turns**.
5. Call the paused batch migration function; keep its receipt and the pause tokens alive.
6. Check `verify_published()`, install/activate the new CodeImage with the release registry and route future callbacks to the correct code generation. Prevent outside callers from directly mutating the versioned state during the gate.
7. If the health/activation gate fails, invoke receipt `rollback()` **while the Actor pause tokens are still held**. A revision/release mismatch fails closed; do not silently resume or overwrite newer state.
8. Only after publication/health succeeds, call `ActorPause::resume()` for each Actor. Explicitly handle a failed resume (Actor closed/shutdown) as a restart/recovery decision.

The above steps are not yet implemented as a single global atomic transaction. Multi-Actor resume/publication can fail partway through, and external network/disk side effects cannot be rolled back by VersionedCell. Cross-node message movement, distributed consensus and schema-aware in-flight callback translation remain separate P2 work.

## Tests added as unexecuted Rust source

- Pausing idle and busy Actors, FIFO completion of accepted messages and rejection of new ingress.
- Resume from a live pause and cancellation before existing handler completion.
- Handler panic during pending pause invalidating the capability.
- Permanent close overriding pause.
- Dropped token retaining frozen admission (fail closed).
- No simultaneous Handler execution when canceling pause near scheduler exit.
- Paused-only additive batch migration success/rollback.
- Rejecting mixed batches with any not-yet-quiescent Actor before mutating other cells.
- Receipt verification rejecting reordered cell bindings, later turns and wrong Release IDs.

## Next acceptance gates

**Required before release:** compile and run all changed Rust crates, unit/integration tests across Windows and Linux, LLVM native verifier on actual .cer images, scheduler race stress, simulated shutdown/upgrade/async completion races, fault injection during rollback, sanitizer/Miri where applicable, and measured fairness/latency with increasing Actor counts.

The project intentionally keeps SQL/PostgreSQL out of the core scheduling, state migration and cross-Actor coordination path.


## 2026-11-03: PausedReleaseSession and native handler route integration

### Full **process-local**, homogeneously typed flow (source-only)

1. Verify the signed package and native ABI externally. Construct an
   `UpgradeCoordinator`, call `prepare_verified(CodeImage)` and
   `preflight(version)`. `preflight_image()` exposes the pinned exact
   candidate only while the coordinator remains at `Preflight`.
2. Ensure each Actor runs through `VersionedActorRoute<M>` if it will
   continue existing in-place after the release. This wrapper snapshots
   its HandlerVersion once per turn and holds the corresponding
   `Arc<CodeImage>` pin through the ENTIRE callback invocation.
3. Call `PausedReleaseSession::begin(coordinator, &[(actor,cell)], schema,
   max_prepared_bytes)`. This rejects duplicate state cells and oversized
   batches before acquiring any pause, while `ActorPauseBatch::acquire`
   rejects duplicate ActorIds and cancels already acquired pauses on
   partial admission failure. Do not share a VersionedCell across distinct
   Actors unless the higher-level protocol explicitly supports it.
4. Poll `session.all_quiescent()` with a bounded **management-thread**
   deadline. No migration may begin before all Handler turns have
   finished. The pause tokens remain exclusively held by the session;
   a forgotten unfinished session fails closed.
5. Call `session.migrate_and_activate()`. It runs the bounded
   all-cell CAS migration, retains an exact rollback receipt, verifies
   its state snapshot, and only then CAS-activates the preflighted
   CodeImage against the saved registry publication epoch. If
   publication fails, it tries to roll back ALL states before returning.
   Failure to roll back leaves the group PAUSED for manual recovery.
6. Rebind **each** `VersionedActorRoute` using its matching
   `session.paused_actors()` token and explicit *previous* and *target*
   Release IDs. The new Handler closure must be produced by the signed,
   ABI-validated native adapter. Each successful rebind returns a
   `HandlerRebindReceipt<M>` retaining the old Handler and CodeImage
   until the release health outcome is known.
7. Verify the entire group: `session.verify_published()` for state,
   plus `session.verify_handler_routes(&routes, registry)` for exact
   ActorId-to-handler and active-image pin correspondence. A single
   stale or omitted handler blocks healthy publication.
8. On success call
   `session.finish_healthy_with_routes(&routes, registry)`.
   It commits the coordinator ONLY after rechecking both gates and
   returns `ActorPauseBatch<M>` **without resuming anything**.
   Drop the old Handler receipts only after the deployment controller
   accepts the release; perform a final
   `verify_paused_routes(&pauses, &routes, registry)`, then explicitly
   invoke `pauses.resume_all()`. The host MUST keep all competing
   CodeRegistry publishers fenced through this last step.
9. On health failure call `session.rollback_unhealthy()` to CAS-restore
   the old Actor states and default CodeImage while still paused.
   Roll back every changed Handler using
   `HandlerRebindReceipt::rollback(&matching_pause)`, verify the
   original routes against the restored registry, then resume old
   Actors. If any rollback conflicts, leave the Actors frozen and use
   supervision/manual recovery; do not silently reopen message ingress.

### Native pin ownership and destructor ordering

`VersionedActorRoute` publishes an immutable `Arc<HandlerVersion>`
pointer per handler generation. Active turns snapshot that Arc under
a short RwLock, then execute without holding the route lock. A handler
contains both its native call closure and a pin to its associated
CodeImage. Handler destructor cleanup is isolated and runs **before**
the CodeImage pin is relinquished; panicking user Drop must not strand
release maintenance. `HandlerRebindReceipt` allows restoring an exact
old Handler and detects if an unrelated rebind replaced the installed
new route. Both a changed previous Release ID and an unexpected target
Release ID are rejected before the route is overwritten.

`CodeRegistry::reclaim` and `retire_if_unpinned` now isolate
panicking native keepalive destructors outside their mutexes and
continue reclaiming other retired images. The coordinator's rejected,
canceled and retired image drops are also isolated. These safeguards
protect against Rust unwinds, NOT undefined native FFI behavior,
SIGSEGV, `abort` or untracked raw code pointers.

### Remaining boundaries

This flow is **not** a single-lock transaction across all components.
The registry, state cells and Actor handler slots have independent
locks. The host must ensure ONE release publisher per process and
prevent unrelated VersionedCell writers during the health gate.
A rollback can fail after any outside mutation and then must not
reopen ingress. Native async completions, network writes, FFI callbacks,
external side effects, timer ownership and distributed routing still
require additional explicit fencing. Different message types require
separate homogeneous pause batches; mixed-type Actor coordination is
still a future feature.

A `VersionedActorRoute` adds a per-turn route snapshot and Handler
mutex; no throughput or latency improvement is claimed until measured.
All new integration and fault regressions are **unexecuted** Rust source.


## 2026-11-03: native async/FFI work lease as part of safepoint

`ActorPause::is_quiescent()` now requires not only zero running
Handlers and an empty scheduled mailbox, but **zero registered external
operations**. The runtime owns an `external_work` counter protected by the
same mailbox mutex as the admission and pause flags.

- `ActorRef<M>::try_begin_external_work()` obtains an exclusive
  `ActorWorkGuard<M>` while ingress is open. It refuses new registration
  if the Actor is closed, draining, paused, or its runtime is stopped.
  Registration and pause are linearized on the same mutex. A fixed
  `MAX_ACTOR_EXTERNAL_WORK=65536` limit prevents unbounded registered
  operations; exceeding it yields `ExternalWorkError::Full`.
- The `ActorWorkGuard` is non-cloneable, must be held through the
  completion/cancellation path, and decrements the counter on Drop or
  explicit `complete(self)`. A terminal Actor exit notification is
  withheld until the LAST external work lease, in addition to all
  Handler and message-destructor barriers, finishes.
- `ActorStatus::external_work` exposes the in-flight count.
  `ActorStatus::paused` and `ActorRef::is_paused()` only report
  quiescence once all external work is completed.
- `VersionedActorRoute<M>::try_begin_native_work()` is the supported
  **pinned** adapter: it atomically acquires an Actor external work
  lease before snapshotting an `Arc<HandlerVersion<M>>`. This
  `NativeWorkLease<M>` ties the asynchronous work to its originating
  CodeImage even if the global CodeRegistry default changes.
- The lease can register one or more
  `NativeWorkLease::with_cleanup(FnOnce + Send)` callbacks for native
  I/O resources, canceled timers, GPU buffers or FFI-owned handles.
  **All callbacks run at completion**, in registration order, before
  the old HandlerVersion/CodeImage pin is released; the Actor's
  external-work counter is released LAST. Every callback panic is
  isolated so later cleanups and the Actor safepoint still progress.
- The lease is a lifecycle token, **not** an I/O driver: it does not
  implement epoll/io_uring/IOCP, wakeups, timer cancellation,
  transport protocols or native ABI validation. The executor must
  retain the lease until its callback and cleanup have really
  finished. Unregistered raw native pointers, detached threads and
  untracked system callbacks remain outside this safepoint.

### Registered completion requirements

For each native request:

1. Acquire the `NativeWorkLease` before the actual async submission.
   On `ExternalWorkError::Closed` or `Full`, do not submit the
   untracked native operation.
2. Transfer the lease with the request into the actual completion
   or cancellation owner; no executor may clone or drop it early.
3. On successful completion, callback failure, deadline expiry, or
   cancellation: finish native callback execution and cleanup hooks,
   then drop/complete the lease.
4. The release coordinator retains `ActorPauseBatch` and waits for
   `all_quiescent()` before migrating ANY Actor state or rebinding
   HandlerVersion. Existing registered requests may continue to
   completion; new ones cannot start after pause admission.
5. A stuck native request must be cancelled or resolved by the Host.
   An arbitrary timeout cannot safely release a lease while a native
   function still dereferences its CodeImage or buffers.

The source-only regression fixtures exercise external admission versus
pause races, final terminal-exit delivery after multiple leases,
asynchronous completion on a separate thread, CodeImage pin retention,
completion cleanup panic isolation, and a full state + native Handler
cutover blocked until outstanding work finishes. **None have been run.**

### Publication conflict safety

`UpgradeCoordinator::verify_rollback_publication()` now preflights
the exact `(target version, publication epoch)` before a failed
release restores ANY Actor state. A foreign publisher that superseded
the target prevents even the initial rollback, leaving the Actor group
paused for explicit recovery.

This preflight is NOT a release-writer reservation. Another publisher
can still race *after* preflight and before `commit(false)`, because
registry publication and VersionedCell mutation use independent locks.
A future process-wide release writer permit must serialize the
publication epoch through all state, Handler, callback, and ingress
steps before a stronger atomicity claim is made.

No Cargo/LLVM compilation, tests, benchmark, sanitizer or native
execution was performed during this source-only milestone.


## 2026-11-03: process-local exclusive CodeRegistry publisher

A CodeRegistry has an independent long-lived **publication mutex**, distinct
from its short-lived image map mutex. All three public image activation
operations (`activate`, `activate_if_active`,
`activate_if_snapshot`) now first try to obtain the exclusive publisher
gate. If a `PublicationPermit` is already held they return
`RegistryError::PublicationBusy` immediately. They do not block Actor
scheduler threads or silently overwrite a partially migrated release.
Read-only image pins, active snapshots, and registered native callback
execution do not acquire this gate.

The coordinator provides `acquire_publication()`,
`verify_preflight_publication(&permit)`, `activate_permitted(&permit)`
and `commit_permitted(healthy,&permit)` so a single transaction can
perform its own CAS publications without deadlocking on its own gate.
The permit identifies the exact CodeRegistry instance: a permit from
another registry is never valid for this coordinator.

`PausedReleaseSession::begin()` performs these steps in order:

1. Validate the target preflight image, schema and Actor-to-state
   bindings; reject duplicate state cells or an oversized batch.
2. Acquire one exclusive publication permit BEFORE freezing any Actor.
   A competing coordinator fails with `UpgradeError::PublicationBusy`
   and leaves every candidate Actor unchanged.
3. Recheck the preflight baseline version **and epoch** while owning
   that permit. A baseline changed even to the same version (ABA)
   fails with `ConcurrentActivation` before pausing any Actor.
4. Only then acquire the ActorPauseBatch and wait for full quiescence.
   Calls to migrate/activate and rollback/commit use the SAME permit.
5. On successful or failed health finalization, return a
   `PublishedActorBatch` containing BOTH remaining Actor pauses and
   the same exclusive CodeRegistry permit. The management host verifies
   the exact current Handler bindings, then calls
   `PublishedActorBatch::resume_all()`. Only after successful resume
   is the writer permit released.
6. On partial Actor resume failure, the result returns the remaining
   pause group PLUS the publication permit to support supervised
   recovery. Dropping an unresumed group releases the writer permit,
   but its Actor pause tokens do **not** reopen ingress (fail closed).
7. Cancelling a still-preflighted release explicitly resumes all
   acquired Actor pauses before dropping its writer permit.

**Scope and limits:** this serializes registry **publications** inside
one process and makes earlier registry-epoch ABA conflicts observable
before any Actor is frozen. It does NOT lock arbitrary external
VersionedCell writers, guarantee a simultaneous multi-Actor resume,
prevent raw native pointer use, or coordinate independent CodeRegistry
instances in different processes/nodes. The process-level release Host
must still validate signed native ABI, associated HandlerRebindReceipts,
async callback leases and side-effect-safe recovery.

New **unexecuted** Rust regression fixtures cover overlapping
coordinators, stale preflight ABA, all public direct-activation paths,
cross-thread busy rejection with read-only progress, rollback while
a competing publisher is rejected, success publication keeping the
permit through final Actor resume, and an unresumed group failing closed.
No compilation, execution, CI, race sanitizer or benchmark was run.
