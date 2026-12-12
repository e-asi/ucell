# Actor data ownership, copies, and reclamation

## Who owns the data

| Data | Owner and use |
| --- | --- |
| `state` and turn-local values | The individual actor instance. A normal turn commits its candidate state. |
| Messages and replies | A typed logical value moves or is retained as the contract requires. A local path can reuse owned memory and a network hop encodes it. |
| `ActorRef<T>`, `Ref` | Actor address and request identity. Neither grants access to the actor's private state. |
| Heap objects, strings, binary data, and containers | Follow move and borrow rules. `clone(value)` produces an independent logical value. |
| Tables, atomics, locks, and sockets | Host-owned resources with domain, identity, owner, and permission checks. |

## When values are copied

Small scalars, copyable aggregates, and snapshots have different costs. Passing ownership can move storage. A read borrow keeps the original value live. Some clones share storage until mutation. Binary slices can retain a backing buffer. Wire and persistence formats construct a separate encoding and a restored value. An address or local resource ID cannot grant capability in a remote runtime.

Verify value semantics, type identity, and evaluation order. Benchmark unique mutation, multiple readers, writes after sharing, and inter-actor transfer as separate paths. See [ownership rules](语义契约.md#ownership-and-cross-boundary-values).

## Choose storage by ownership

Use actor state or a private collection for one instance's business data. Use the process dictionary for instance-owned temporary values across requests. Shared tables fit queryable records across actors in the same domain, with version or conditional updates where needed. Atomics fit scalars and turn locks fit exclusive access. Snapshots crossing nodes or going to disk need a business schema or a suitable encoding such as [UCT](Term二进制格式.md).

Migrate former `Shared<T>` usage to an atomic, shared table, or actor-managed value according to the payload and lifetime.

## Reclamation boundaries

Values release storage when the owner, active frame, or final backing reference retires. Resources such as process dictionaries, connections, tables, and waits follow their own owner and runtime policies. Existing readers can defer physical reclamation after logical close. A cancelled turn can leave completed external effects requiring reconciliation. Old code stays available while active frames or native callbacks still refer to it.

See [runtime value ownership](../architecture/runtime-design.md#value-ownership-and-resources) and [shared resource conventions](../api/使用约定.md#shared-state-and-resources).
