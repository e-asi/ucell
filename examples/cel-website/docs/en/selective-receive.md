# Refs and selective receive

A successfully admitted request returns a `Ref` for selecting its reply. `ActorRef` addresses an actor and `MonitorRef` identifies a monitor. The compiler infers the suspension effects of requests and receives. See the [language reference](语言参考.md).

## Identity and types

A `Ref` is an opaque, copyable 24-byte identity composed of a random 128-bit process-instance ID and a process-wide, monotonic 64-bit sequence. Allocation failure and sequence exhaustion are reported. Remote requests use a local ref for replies while the transport manages peer identity, generation, authentication, and request IDs.

Refs can appear in parameters, results, and aggregate fields. `ref_eq` compares the complete identity. The JSON representation is `{"kind":"Ref","id":"..."}`. The runtime creates refs.

## Request and receive

```cer
reference = request(worker, Worker::Double(21));
reply: Result<i64, String> = receive reference of
    value -> Ok(value);
    Err(reason) -> Err(reason)
after 1000 ->
    Err("worker timed out")
end;
```

`request` returns after admission. The reply enters the caller's ref mailbox. `receive(reference, Worker::Double, 1000)` returns `Ok(Some(value))` for a reply, `Ok(None)` for a timeout, or `Err(reason)` for a failure. A mismatched selector leaves the message queued.

Timeouts are `u64` milliseconds on a monotonic clock. Zero checks replies already queued by the deadline. On supported paths, the maximum `u64` means no additional receive deadline. Calls can still end earlier through cancellation or their overall deadline. A late reply can be read using the same ref in a later receive.

`receive ref, Actor::Handler of … after timeout -> … end` consumes one reply, then tries patterns in source order. Guards run after their patterns match. Unguarded coverage is required. The inferred form can omit `Actor::Handler` when the compiler can trace an unchanged binding to the request. A ref passed through an unknown source needs an explicit selector. The Shell can retain that information across submissions. See [local replies in the Shell](../guide/Shell.md#receive-local-actor-replies) and [reply patterns](语言参考.md#reply-patterns-and-guards).

`post(receiver, reference, Actor::Handler(value))` posts a value under a ref without invoking the handler. The selector determines the schema. Type, actor identity, and runtime ownership are checked. A suspended handler retains its continuation and ordinary handlers on that actor wait until the active turn has finished.

## Ordering and indexing guarantees

- The mailbox assigns a monotonic arrival sequence. A doubly linked chain records global order and each ref has its own FIFO chain.
- Exact-ref lookup finds that chain's head by hash lookup and unlinks it in expected constant time, without scanning unrelated replies. Payload encoding and delivery can still cost time proportional to payload size.
- `select(refs, timeout_ms)` and `wait_any(refs, timeout_ms)` examine each listed head and return the input index of the earliest queued candidate.
- Delivery reserves the original node and capacity slot until the wait registry accepts it. Cancellation, encoding errors, or backpressure can return it to its original position. A later reply for the same ref cannot overtake it.
- Atomic migration returns Busy while a node is claimed. Closing and destruction run payload cleanup outside the queue lock.

`TaggedMailbox<M,K=Tag>` retains ordinary kind tags. `RefMailbox<M>` uses the separate request identity as the index key. Index and chain updates share a lock.

## Capacity, lifetime, and validation

`remote_request` returns a local ref for selective receive. Transport validation separately checks target identity, schema, session generation, and whether the business value can be encoded. See [distributed nodes](../services/network.md#distributed-nodes).

The general ref mailbox shares the configured item limit and can reserve bytes and reply slots before admission. Current general limits are 1 MiB per reply, 256 MiB per caller, and 1 GiB per group. A provably bounded static shape can reserve less. Direct replies have their own delivery and reclamation path. Track encoded bytes, runtime frames, process RSS, and network credit separately.

If publication of a ref fails, the runtime cancels the work and releases reserved capacity. A published ref can retain a late reply until it is consumed or its owner exits. Previously committed business effects follow their own contract. Try the [Ref example](../../examples/receive-ref/README.md), the [Windows integration checks](../../tests/integration/dynamic-checks-windows.ps1), and the [mailbox tests](../../src/cel-mailbox/src/).
