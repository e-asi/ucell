# Runtime, scheduling, and resources

## From admission to state commit

An actor group binds an instance identity to a directory entry and a code plan. Submission validates the target, handler, and argument shape before reserving capacity. A message then takes a direct delivery or queued path. At most one ordinary turn modifies an instance at a time. A successful turn commits candidate state before publishing its result, including a business `Err`. Faults, timeouts, and cancellation discard candidate state. External writes follow their own commit points.

```text
Admit -> Ready -> Run a turn -> Commit state and publish reply
             ^      |
             |      +-> Slice expires -> Ready
             |      +-> Save frame and wait -> Completion
                    +-> Fault or cancellation -> Discard pending state
```

Admission accounts for message count and queued bytes, with an 8 MiB default byte limit. Dequeuing releases byte capacity and finishing or discarding a turn releases the message slot. Control and ordinary messages follow separate paths. Runtime and instance identity prevent an old ref from addressing an actor that later reuses its slot.

## Workers and time slices

Workers use local queues, sharded external injection, and work stealing. Timer and reactor completions can enqueue from outside the worker pool. Workers periodically check external work and coordinate sleeping and waking with concurrent publication.

A turn retains pending state when its slice expires. While waiting for external completion, it releases the worker and becomes runnable after the completion arrives. Safe points vary across native stacks, resumable code, and host calls. A synchronous host call can occupy a worker, so preemption is cooperative. Keep dispatch slices, work accounting, and request deadlines separate.

## Waits, cancellation, and timers

Wait records contain the owner, source, ticket, deadline, code image, and result or buffer. Completion, expiry, closure, and cancellation race for one terminal state. Resume checks the result shape. Late callbacks release the associated resources instead of resuming a retired frame.

| Wait | Matching and lifetime |
| --- | --- |
| Local request and ref | Match by request identity. Receive timeout and request cancellation are separate. |
| I/O | Match the host operation token and ticket. Return buffers on terminal completion or retirement. |
| RPC | Match request identity and peer generation. Completions from an old session cannot satisfy a new request. |
| Timer | Use monotonic deadlines and sharded records. The ordering domain preserves the applicable equal-deadline order. |

See the [wait registry](../../src/cel-nested-vm/src/wait_registry.rs) and [Ref contract](../language/Ref与选择性接收.md).

## Value ownership and resources

Scalars and inline aggregates have typed layouts. Strings, binaries, and containers can share backing storage or use copy-on-write while preserving value semantics. Binary slices can retain the original buffer. Heap handles carry a layout, runtime domain, and slot generation, and require the appropriate bridge across checkpoints, wire formats, or the guest ABI.

The host registers tables, locks, atomics, and connections by domain and owner. Logical closure can precede physical reclamation while readers still hold storage. Code images follow the same principle. An active frame or callback retains an old image across a replacement.

Sharded tables enforce quotas. Atomicity of one table operation, resource lifetime, and cross-table application invariants are separate contracts. Measure logical values, frames, temporary codec storage, and process memory separately.

## Service scope and failures

A long-running control entry owns listeners and supervisors. Bounded business work includes queueing and child calls in its deadline. On scope exit, the runtime retires temporary refs, child work, and owned resources. Shutdown allows a grace period for existing work. Supervision applies the restart policy after an instance exits. Live updates need compatible plans, queues, active turns, and state migration. See [actor supervision](../services/actor.md) and the [release design](release-durability.md).
