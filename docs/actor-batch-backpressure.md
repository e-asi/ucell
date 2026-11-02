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
