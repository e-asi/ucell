# Actors, messages, and supervision

## A stateful actor

Save this example as `counter.cer`. The `Add` handler updates state owned by one instance. `Get` reads the state committed by a previous turn.

```cer
actor Counter {
    state { total: i64 = 0 }

    Add(value: i64): i64 ->
        state.total += value,
        state.total.

    Get(): i64 -> state.total.
}

main(): Result<i64, String> ->
    counter = spawn(Counter),
    reply = request(counter, Counter::Add(42)),
    result: Result<i64, String> = receive reply of
        value -> Ok(value);
        Err(reason) -> Err(reason)
    after 1000 ->
        cancel_request(reply),
        Err("timed out")
    end,
    stop(counter, Counter),
    result.
```

```powershell
cel run counter.cer --json
cel run counter.cer --actor Counter --handler Add --arg 42 --json
@('Add(20)', 'Add(22)', 'Get()', ':stop') | cel serve counter.cer --actor Counter
```

The first command runs `main/0` and returns `Ok(42)`. The second calls the handler once on a fresh instance. The service retains its instance between lines and returns `20`, `42`, and `42`. See [actor syntax](../language/语言参考.md#actors-messages-and-replies).

## Choose how to send a message

| Operation | Caller contract |
| --- | --- |
| `send(target, Actor::Handler(args))` | Submit a one-way message. Use an acknowledgement or verify business state if you need to know that work completed. |
| `call(target, Actor::Handler(args))` | Submit and wait for the result, subject to the call deadline and cancellation. |
| `request(...)` and `receive ... of` | Keep the returned `Ref` and wait for it later. Submit several requests and use `select` to find the first ready reply. |
| `receive(ref, Actor::Handler, timeout_ms)` | Return a reply, timeout, or failure as `Result<Option<T>, String>`. |
| `cancel_request(ref)` | Attempt cancellation of unfinished work. Completion can win the race. |
| `target.Handler(...)` | Resolve the message from the target's actor type. See the language reference for the supported forms. |

Selective receive leaves messages for other refs in the mailbox. The compiler can infer the selector if it can trace a ref to its request. Use an explicit selector when the ref's origin is unknown. A timeout can leave a late reply available. See [Refs and selective receive](../language/Ref与选择性接收.md).

## State, shared data, and errors

A handler accesses private instance state as `state.field`. A normal turn commits its state, including a turn that returns a business `Err`. A fault, cancellation, or resource-limit failure discards pending state changes. External operations that already completed require business-level reconciliation or idempotent retry.

Use messages to delegate updates to an actor. For queryable shared data, use a shared table with conditional writes. For scalar updates, use atomic values. For turn-scoped exclusion, use a managed lock. Handles are checked against their runtime domain and owner. See [standard library conventions](../api/使用约定.md) and [value ownership and resources](../architecture/runtime-design.md#value-ownership-and-resources).

## Supervision and shutdown

Monitors observe exits. Links propagate failures according to their exit policy. A supervisor keeps child specifications and can restart one child, a group, or affected successors within a bounded restart window. Initialize an instance before publishing it. A replacement instance needs a fresh reference obtained through the application's discovery mechanism.

During shutdown, stop admitting new work and close listeners. Let eligible requests drain, then release resources and stop workers. A draining supervisor stops starting children under its old restart policy. Control handlers own long-lived connections, while short requests release their handles at the end of their scope.

Runnable examples include [local lifecycle](../../examples/actor-lifecycle/README.md), [refs and timeouts](../../examples/receive-ref/README.md), [a supervised connection pool](../../examples/supervised-pool/README.md), and the [HTTP reference service](../../examples/http-service/README.md).
