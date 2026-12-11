# Shared data, dynamic code, and observability

## Resource registry and permissions

A managed domain tracks resource type, owner, access mode, and slot state. It reserves capacity before publishing a handle. Closure or owner exit removes visibility, while active readers can retain storage until retirement. Names and handles must resolve to the same domain and an active instance. Tables with an eligible heir can transfer ownership during retirement.

## Shared tables and operation semantics

| Table | Operation and boundary |
| --- | --- |
| Set | One row per key, with conditional updates, versions, and counters. Sharding reduces contention across separate keys. |
| OrderedSet | One row per key with ordered ranges. Respect inclusive/exclusive bounds and continuation rules. Concurrent page reads do not form a snapshot. |
| Bag | Several distinct full objects per key. Object identity controls deduplication and deletion. |
| DuplicateBag | Repeated objects under the same key. Deleting an object and deleting its key have different scope. |
| CacheTable | Sharded access, millisecond TTL, and approximate sampled LRU at capacity. Misses can require rebuilding a value. |
| ZSet | Member scores, ranks, and ranges. Consult the module for tie ordering and range limits. |

Writes account for entries and payload bytes. A batch reports the prefix committed in input order. Conditional writes help avoid lost updates. Multi-key invariants need a coordinated application protocol or a shared lock.

## Atomics, turn locks, and the process dictionary

Atomics provide sequentially consistent scalar operations. Turn locks attach ownership to a handler turn and suspend waiting actors. Timeout, cancellation, and turn retirement withdraw or release access. External operations completed inside the critical section follow their own commit contract. The process dictionary stores instance-local values across turns and is reclaimed when the actor retires.

## Dynamic code service

Each VM keeps an ordered path and a visible module snapshot separately from linked entry code. It resolves modules from source, built-ins, or a package. Reload validates a dependency graph before publishing a new snapshot. Subsequent dynamic calls can see the new version while old frames retain the previous image.

`apply` checks the public export and argument shape. A loaded target can use a local call path. A missing module is fetched and verified through the code service within the caller's execution limits. Actor state transitions use the dedicated release path. See [module loading](../guide/模块加载与Observer.md).

## Observer and execution diagnostics

Observer samples scheduler, actor, I/O, and table views as requested. Large tables, frames, and messages use bounded previews, and a live system can change between pages. Include sampling rate and active page when comparing measurements.

The UI loads over HTTP and receives data through an authenticated WebSocket. The CLI also exposes JSON execution reports, backend statistics and periodic status. Distinguish waiting for I/O or another actor, queued work, and active execution. See [Observer setup](../guide/模块加载与Observer.md#start-browser-observer).
