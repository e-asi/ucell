# Bounded RPC deadline index in WireCallBook

The Mio client previously recalculated its next timeout by scanning every
entry in `WireCallBook.pending` on each event-loop turn. With high RPC
concurrency, that read path was O(pending_calls), including turns where
no deadline expired.

The call book now maintains TWO coordinated structures under the same
mutex:

- `HashMap<request_id, Pending>` for response matching and cancellation.
- `BTreeSet<(Instant, request_id)>` for ordered absolute deadlines.
  Request ID is a deterministic tie-breaker for identical Instant values.

Registration inserts both entries. Reply completion (including expired
reply completion), caller cancellation, and CallReceipt drop remove
both indices atomically under the mutex. Book close clears deadlines and
drains all pending receipts. Expiration repeatedly pops the oldest
indexed entry while its deadline is <= now, without inspecting later
calls.

The index is EAGERLY cleaned: it contains no lazy/stale heap tombstones
and its size cannot exceed `max_pending_calls`. Earliest-deadline
lookup is O(1) for the first ordered item (plus mutex acquisition).
Registration/removal cost O(log n) for the secondary index; expiring
k calls costs O(k log n), compared with repeated O(n) full scans.
The added ordered index has a modest per-call memory and write cost;
actual throughput gains have NOT been measured.

A source-only regression checks equal deadlines, cancellation, receipt
drop, valid completion, expiration and book shutdown, including the
index/pending size invariant. No build/tests/benchmarks have been
executed under the ongoing development policy.
