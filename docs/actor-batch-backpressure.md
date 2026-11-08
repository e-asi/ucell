# Actor batched admission and mailbox backpressure

**Status:** source-only development checkpoint. No compilations, unit tests, LLVM/native verification or performance benchmarks have been run.

## `ucell-runtime::ActorRef<M>`

- `try_send(message)` remains the single-message admission operation.
- `try_send_batch(Vec<M>) -> Result<(), SendBatchError<M>>` is an **all-or-nothing** FIFO admission: one mailbox mutex acquisition, one pending-capacity check and at most one scheduler ready-token publication.
- Capacity limits queued messages, **not** the currently executing handler message. For a pending count `p`, batch length `n` and configured capacity `c`, the batch is accepted only if `n <= c.saturating_sub(p)`.
- No partial admission: `Full(Vec<M>)`, `Closed(Vec<M>)` or `RuntimeStopped(Vec<M>)` gives the original messages back in their original order. The caller can retry, redirect, prioritize or drop them **outside the mailbox lock**.
- `available_capacity() -> usize` is an informational snapshot, NOT a reservation. Multiple producers must always handle the authoritative result of `try_send_batch`. A stopped/closed mailbox reports zero.
- An empty batch is a successful no-op, including after Actor close/shutdown.

## `ucell-mailbox::TaggedMailbox<M>`

- `try_send_batch(Vec<(Tag,M)>)` atomically appends tag/message pairs to the global intrusive FIFO and per-tag queues, preserving selective-receive semantics. Each pair is moved once; the method does not clone payloads.
- The batch checks capacity and the **entire future u64 sequence range** before the first mutation. Exhausted sequence space rejects the whole batch as `SequenceExhausted`; the queue remains untouched.
- Empty batches are successful no-ops. On close, nonempty batches return `Closed` with all original (tag, payload) values.
- `available_capacity` is a non-reserving snapshot. `try_recv_any_batch` and `try_recv_tag_batch` remain bounded receiver-side operations; an indexed receive must not reorder unrelated global messages.

## Runtime invariants

1. No Actor runs two handler turns concurrently. The scheduled-token invariant and mailbox mutex still govern batch admission.
2. Scheduler wakeup happens once for a newly scheduled Actor, even for a large batch; existing scheduled Actors need no redundant wakeup.
3. Failure returns ownership to the producer and must never dispose native messages under the mailbox mutex. A regression's message destructor re-enters Actor status.
4. Shutdown closes mailbox ingress; queued messages are drained outside locks. An already running native handler is not forcibly interrupted.
5. Sequence range checks must be overflow-safe and all-or-nothing. Never attempt to write the first N−1 records and then discover the Nth counter overflowed.

## Remaining work

- Real benchmark/alloc-profile comparison of single-send versus batches, under Windows and Linux and with mixed message sizes.
- High-level producer-side batching policy (latency budget, retry, priority, fairness) and distributed routing/backpressure; **do not** make storage or PostgreSQL a language runtime dependency.
- Integration of typed Actor IDs and native hot-code image pins with cross-node envelopes.
- Compile, run, fuzz and race-test the source changes before any production-readiness claim.


## Multi-tag selective receive

`TaggedMailbox` supports `try_recv_select(&[Tag])`,
`recv_select(&[Tag], Duration)` and
`try_recv_select_batch(&[Tag], max)`. Each operation considers the
**head sequence of every selected tag**, and selects the minimum sequence.
Thus the earliest globally enqueued matching message wins. This has
O(number of requested tags) selection cost rather than walking the mailbox
backlog, while retaining the global FIFO for unmatched messages. Repeated
tags are harmless but duplicate the lookup work.

For an empty selection, nonblocking receive returns no message;
blocking receive fails immediately with `RecvError::Timeout`.
A closed, drained mailbox yields `RecvError::Closed`. All blocking
receive operations use the same mutex/Condvar predicate and are notified
after send, transfer or close; the condition is always rechecked on wake.

## Local hot-update / restart message handoff

- `close_and_take_pending()` closes ingress and atomically detaches all
  still-queued messages; the caller receives them in FIFO order. In-flight
  messages already taken by a consumer are **not** recalled.
- `try_handoff_to(&destination)` is an **all-or-nothing, same-process**
  move of pending messages between same-type `TaggedMailbox<M>` queues.
  It appends messages after any older destination messages and closes
  the source on success. If target is full, closed, its sequence range
  would overflow, allocation preflight fails, or source equals destination,
  nothing moves; the source retains its prior open/closed state.
- For deadlock freedom, the source and destination mutexes are acquired in
  stable address order. The capacity check and sequence validation include
  *every* transferred message before any mutation. Reserve operations run
  before the transfer to minimize risk of partial updates from allocation.
- No guest callback or message destructor runs under these locks.
  Messages retain their exact ownership and native code-image pins through
  the move; the target's caller subsequently controls destruction.
- Transfer is O(pending message count) and holds both queue locks throughout
  the move. It is for infrequent hot-upgrade/restart handoff, **not** a
  high-frequency cross-Actor send or distributed migration protocol.
- This is a **queue handoff primitive**, not an end-to-end Actor hot-update
  transaction. A real upgrade also requires stopping/reaching safepoints
  of in-flight handlers, checking schema/ABI compatibility, coordinating
  code pins and state migrations, and rolling back if admission fails.

Source-only regression cases cover multi-tag ordering, blocked waiters,
two-way concurrent lock-order safety, full/closed/sequence-exhausted target
rejection, FIFO preservation across moves, and native payload ownership
without destructor calls during transfer. These fixtures have **not run**.


## Graceful supervised rolling restarts

`ActorRef::close_after_drain()` is a **cooperative admission barrier**:
new messages (including batches) are rejected, existing queued messages
are processed in order, and the Actor publishes exactly one terminal exit
after the final handler finishes. A long blocking native handler can delay
closure forever because this is not CPU preemption. An immediate
`ActorRef::close()` overrides graceful drain and discards queued messages.

`SupervisedRef<M>` exposes `try_send_batch`, `available_capacity`
and `close_after_drain` on its stable address. Use `Supervisor::
request_rolling_restart()` when restarting **all** supervised children
without discarding admitted messages:

1. Validate that supervision is active and no restart batch is pending.
2. Preflight the full replacement count against the restart intensity
   budget; rejection leaves all children accepting messages.
3. Stage a pending group, request graceful drain in reverse child order,
   and stop admitting new messages to old Actors.
4. Drive the existing management-thread `poll()` or `wait_and_poll()`.
   It returns zero while any old Actor is not quiescent. It publishes
   **no** replacement address until ALL affected old Actors have exited.
5. Recreate handlers from registered factories and publish replacements at
   the stable supervised addresses. A factory/spawn failure makes the
   supervisor terminal and closes children; it is not silently ignored.

This manual operation deliberately includes Temporary children: it is
an operator-initiated replacement, not a fault-policy restart.
`SupervisorError::RestartPending` rejects overlapping requests.
The full group consumes restart budget at publication.

**Limits:** This is a local Actor factory restart. It does NOT migrate
Actor state, does NOT switch CodeImage or transactional native ABI, does
NOT recall in-flight I/O or suspended callbacks, and does not provide a
multi-node or rollbackable hot-release transaction. It must be composed
with the separate code registry, schema migration and tagged-mailbox
handoff facilities behind an explicit release coordinator.


## Sequential low-disruption rolling restarts

The group-wide `request_rolling_restart()` described above deliberately
waits for ALL children to quiesce before publishing ANY replacement.
It is a coordinated **whole-group barrier**, not a sequential rollout.

For high-availability maintenance, the Supervisor ALSO supports
`request_sequential_restart()`:

1. Preflight the complete registered-child count against the sliding-window
   restart budget. If insufficient, fail without draining a single child.
2. Stage child 0 only. All other children remain fully addressable and can
   receive new messages during the first child’s drain.
3. Drive `poll()` or `wait_and_poll()` on a management thread. When
   child 0 quiesces, recreate and publish only that child.
4. Only *after* publication of child 0, request child 1 to drain, etc.
5. `sequential_restart_pending()` reports whether the multi-step rollout
   still has pending work. A concurrent group restart, second sequential
   rollout, or fault-restart batch is rejected with `RestartPending`.
6. Factory/spawn failure is terminal; future siblings stop being rolled
   forward and remaining published children are closed. This does **not**
   revert the already-published replacements or external side effects.

With N children, each successful `poll()` advances at most one
replacement in sequential mode. This reduces simultaneous downtime but
does not guarantee zero downtime for the one child being replaced. No
automatic traffic draining/proxy failover, state migration or native
CodeImage health gate is implied.

Source-only regressions cover stable address progression, simultaneous
group barrier behavior, untouched sibling admission, restart budget
preflight and terminal-state cleanup. No tests have been executed.


## Selected rolling deployments and mailbox fairness

`Supervisor::request_sequential_restart_children(&[usize])` lets an operator
replace only selected child slots in the supplied order. The complete set
is validated for duplicate/out-of-range indexes, and its total count
preflighted against restart intensity before any admission barrier is
activated. Adding new children while a restart batch is pending is rejected;
this prevents registration from changing planned child indexes.

`sequential_restart_progress()` is a non-reserving snapshot with total
targets, published replacements, currently draining child, remaining
children and old-handler quiescence. It is observational only, **not**
a health check or a cross-node upgrade acknowledgement.

For receive fairness, all three `try_recv_*_batch` variants limit one
call to `MAX_RECEIVE_BATCH` (4096). Even passing `usize::MAX` will not
lock the inbox for an arbitrarily long complete drain; call repeatedly
until the returned batch is shorter than the cap, and handle concurrent
producers rather than assuming the mailbox is empty.


## Optional health-gated sequential rollout

`request_sequential_restart_children_gated(&indices)` changes the regular
sequential rollout so that *after* each replacement is published, the
Supervisor pauses before draining the next old Actor. The deployment
controller performs its own health checks and then invokes
`approve_next_sequential_step()`. Approval also verifies that **every**
previously published replacement in the same rollout remains live and
accepting ingress. `sequential_restart_progress()` reports
`awaiting_approval`; `wait_and_poll()` does not block on the exit
channel during this gate.

`cancel_sequential_remaining()` is legal only while at an approval
boundary. It leaves all untouched Actors online and keeps any previously
published replacements. It does **not** roll back state, native CodeImage
changes or external effects. Source regressions exercise multiple
approvals, early cancellation, and an earlier child crashing before
a later approval.

## Reversible Actor quiescence

For *in-place* state/code migration (not Actor replacement), the runtime
now has `ActorRef::request_pause_after_drain()` which returns an
exclusive `ActorPause<M>` permit. Existing queued messages are processed;
new ingress is rejected; `is_quiescent()` becomes true only when the
handler and scheduling token have finished. `resume(self)` is explicitly
required to reopen ingress. Dropping the permit keeps the Actor frozen.
See `docs/HOT-UPGRADE-SAFEPOINT.md` for the paired CAS migration gate.
