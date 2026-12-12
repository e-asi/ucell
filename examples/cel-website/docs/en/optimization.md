# Cel performance optimizations

A small actor request can spend more time in mailbox coordination, scheduling, temporary allocations, and wakeups than in the handler's arithmetic. Longer handlers also need to yield and later continue from their saved state. The [runtime design](runtime-design.md) describes those boundaries.

## Compilation and JIT

- **Constant dispatch tables.** Eligible constant clauses lower to read-only MIR data. Dense integer keys use indexing from the smallest key. Sparse integers and atoms use lookup tables. A miss preserves the original fallback. Guards and dynamic clauses retain their language semantics.
- **Proven bounds.** A fact such as `i < len(v)` can eliminate a later bounds check for the same unsigned index and unchanged vector length. An alternate path without that fact still needs a check.
- **Vector producer and consumer fusion.** If a temporary vector never escapes and compatible loops produce and consume it exactly once, the optimizer can consume each element without storing the intermediate vector.
- **Funded scalar loops.** A verified resumable loop can check the next iteration's budget in advance and retain values in registers across blocks. Actual executed edges determine accounting. The precise path handles short remaining budgets, effects, cancellation, and faults. One-off async entries without loops can use prebound operations to avoid machine-code preparation overhead.

## Actor mailboxes and scheduling

Direct mailbox delivery uses a multi-producer, single-consumer queue with lazy initialization and reusable nodes. Eligible repeated scalar sends to an unbounded mailbox can publish the first message immediately and then publish a short chain at once. Individual messages keep their count and sender order.

An idle local actor with an eligible synchronous handler can execute on the caller's worker when no earlier work must run. Contention falls back to scheduling. A yielding turn carries existing progress back to the scheduler. Local queues, sharded external injection, and stealing reduce shared scheduling contention. Actor directory pages use sparse or dense storage according to occupancy.

## Value copies and shared tables

| Operation | Optimization and condition |
| --- | --- |
| Slice or append a binary | Inline short values and share backing storage for larger slices. A tail view can append under the relevant ownership and pinning conditions. A small retained view can extend the lifetime of a larger buffer. |
| Update a map with a retained snapshot | Mutate uniquely owned nodes in place. A shared persistent tree copies the path to the changed value. Insertion and removal also maintain indexes and order. |
| Look up a shared table by a short key | Protect the matching directory slot and validate its generation. `SmallBytes` stores up to 15 bytes inline, and lookup can borrow key bytes. Measure handle resolution separately from lookup. |
| Update distinct keys of an OrderedSet | Partition the tree by byte-key range. Point operations on separate partitions can proceed concurrently. Hot writes to the same key still serialize. Splits and whole-table operations coordinate through the directory. |

An eligible handler whose only use of the lookup result is `len` can fuse the lookup and length read. Preserve the distinct missing-key and failure branches. Measure this path from a `.cer` request. A native Rust table benchmark bypasses the language boundary.

## Waits, timers, and network I/O

Suspended work releases its worker and retains a continuation and ticket. Completion, cancellation, and expiry race for one transition. Sharded wait registries reduce unrelated contention. Hierarchical timer wheels group deadlines and use a bitmap to find active buckets. Shards reserve capacity in batches and only wake a sleeping timer thread when a newly scheduled operation requires an earlier wake.

An eligible frame of up to 16 KiB on an idle connection can try one nonblocking vectored write using separate header and payload slices. A full write skips a queue handoff and emits a local receipt. A partial write records progress for the reactor. Measure remote processing separately from this local write receipt.

## Measured gains and costs

These historical comparisons use alternating Release builds on Windows with a Ryzen 9 7950X.

| Workload and boundary | Before | After |
| --- | ---: | ---: |
| 8192 iterations, warm resumable JIT, one diagnostic poll | 154.40 µs | 77.45 µs |
| Same work, full actor with a 256-step slice and one in-flight request | 213.53 µs | 164.15 µs |
| First machine-code preparation for the lowered handler | 8.20 ms | 9.83 ms |
| Native OrderedSet, 10 million rows, 8 actors updating disjoint keys | 3.56 million rows/s | 24.53 million rows/s |
| Native OrderedSet, 1 million rows, one actor deleting | 17.27 million rows/s | 16.86 million rows/s |

The November 26 JIT experiment also measured short requests during saturation. On one worker, long throughput rose from 4880 to 7396 per second and short mailbox P99 rose from 4.55 to 5.45 µs. Warm speed and startup cost differ. The December 2 table data shows disjoint-key concurrency and a small single-worker deletion regression. It measures the native storage path. See the [JIT report](../../tests/performance/handler-jit/history/2026-11-26/report.md) and [OrderedSet report](../../tests/performance/tables/history/2026-12-02/optimization.md).

### Recheck and reproduce

```sh
node tests/performance/handler-jit/analyze.mjs
node tests/performance/run.cjs --quick --suite actors --suite tables --suite timers
```

The first command rechecks archived figures. The second measures the current checkout. Record backend, actual slice size, worker count, key distribution, message counts, and warmup. Alternate builds for version comparisons.
