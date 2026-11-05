# Actor Native Effect execution — bounded offload and deadlines

> **2026-11-05 架构更新：**对外统一称 **ucell VM**（虚拟机运行时）。下文历史描述的 Host 执行层即 VM 内部执行层；`Host`/ `Guest` ABI 符号保持兼容。已取消崩溃后持久化恢复、WAL、durable effect journal、结果跨进程重放等规划。仅保留进程内异步续体、背压和热更新状态迁移。下文涉及持久化恢复的内容为历史讨论，不再是开发目标。详见 `docs/CORE-ROADMAP.md`。


Branch: `feature/runtime-s0`  
Status: **source implementation only**, not compiled/tested/benchmarked.

## Purpose

The `.cer` native Actor continuation must never call a blocking
database, filesystem, HTTP or other external API directly on the
Actor scheduler worker. An `await` suspends the continuation, but a
synchronous Host effect callback can otherwise block that scheduler
turn while preparing the external operation.

The new `EffectAdmission` separates this boundary:

```text
GuestAsyncV1 -> AwaitRequest
    |
    v
Actor scheduler turn (nonblocking)
    + reserve per-Actor and global Effect credit
    + optionally schedule deadline at ADMISSION
    + submit callback to bounded EffectHandle worker queue
    |
    v
Worker executor (not an Actor scheduler worker)
    + skip work that expired before worker pickup
    + skip if parent Actor is already closed
    + invoke Host callback under panic containment
    + callback sends request-correlated Reply/Timeout/Cancel
    + destroy callbacks/native drop glue while Callback pin held
    + refund Effect credit after callback termination
    |
    v
GuestAsyncV1 resume on Actor scheduler
```

No callback runs inline as a fallback when the worker queue is full.

## Public APIs

`ReleaseManager::set_actor_effect_limits(global,per_actor)`
atomically changes the Effect callback caps; limits must be nonzero.
`actor_effect_stats()` exposes active queued/running callbacks,
active Actor count and the number of quota, worker-queue, panic,
and deadline admission failures.

Current defaults: **4096 global queued/running callbacks**, **64 per
ActorId**. Separate limits in `AsyncAdmission` control
pending/running continuations themselves (1024 global, 32 per Actor
by default).

Call one of the following on a mailbox-admitted
`PendingAsyncRoute` after the signed method and snapshot have
been selected:

- `try_start_offloaded`: bounded external callback execution,
  with native Callback pinning.
- `try_start_for_commit_offloaded`: the same, followed by
  StateTicket mailbox CAS after the async result.
- `try_start_offloaded_timed`: the same, with a shared bounded
  `TimerService` and request deadline.
- `try_start_for_commit_offloaded_timed`: timed callback plus
  the original state-ticket CAS.

A full credit pool, full/closed worker queue, callback panic or
timer scheduling failure requests cancellation of the waiting
continuation and never runs the rejected external callback inline.
These are terminal failures for that particular await, not
transparent retries of an unknown external effect.

## Deadline model

The optional timer is scheduled when the Guest's await request
reaches Effect admission — **before the worker queue is consumed**.
The deadline is attached to the original `request_id`.
The timer sends `ReplyPort::timeout(request_id)`; the continuation
frame itself rejects stale/duplicate timeout or response IDs.

A worker checks the same deadline and atomic expired flag BEFORE
calling external Effect code. Thus callbacks that spent their
whole deadline in the queue are skipped instead of executing after
a timeout.

Limitations that must not be hidden:

- This is not OS preemption. A callback that has already entered
  blocking `read`, `connect`, `recv` or provider SDK code must
  also set its own OS/network deadline or issue native cancellation.
- The timed offload path now registers the timer with the
  continuation's shared request-ID control registry. A successful
  ReplyPort::reply cancels its TimerId as soon as the reply is
  admitted to the continuation mailbox. Terminal continuation
  cleanup also cancels all outstanding tracked timer IDs.
  A timer which already fired may still race with an accepted reply;
  the Frame validates request-ID correlation and ignores stale
  timeout/reply events.
- If the continuation mailbox itself is full/stopped, a
  best-effort timer/cancel event may not be admitted. Native
  IOCP/epoll cancellation and a guaranteed supervisor terminal
  path remain open milestones.
- Timer scheduling failure fails closed; the operation is never
  dispatched as an untimed fallback.

## Actor close and CodeImage safety

Before executing an offloaded task, the wrapper checks
`VersionedActorRef::is_closed()`. If the originating Actor has
already closed, it requests cancellation rather than invoking
its external Host callback.

Signed routed sessions now also install detachable Actor-exit
subscriptions. When the parent Actor reaches its quiescent exit
barrier (AFTER queued message/destructor cleanup), its exit
callback sends a nonblocking Cancel to each linked continuation,
falling back to close if the private child mailbox is saturated.
The continuation's terminal cleanup unregisters that watch,
so long-lived Actors do not accumulate old task subscriptions.
When the child is externally force-closed, its own exit notifier
clears timer slots and parent watchers as well.

Each offloaded worker task additionally retains a separate
`RetainReason::Callback` pin from the Actor's **original signed
CodeImage**. This is necessary because a pending continuation may
timeout or cancel while its callback is still running and holding
native drop glue. A newly activated CodeImage must not be used
to complete the old callback.

When a signed routed `AsyncSession` owner is dropped, AsyncHost
requests cancellation. If the continuation mailbox is saturated
and cannot accept Cancel, it closes that dedicated continuation
Actor as a fallback. External in-flight callback pins and Effect
credits remain retained by the worker until the callback exits.

Merely notifying cancellation is not proof an external side
effect was rolled back. Durable `IntentLogged` effects continue
to require provider-level idempotency, reconciliation and
persistent request correlation.

## Important scope boundary

`EffectAdmission` counts **queued and executing Host callbacks**,
not every detached asynchronous network request that a callback
might initiate. Such drivers must keep a separate in-flight
operation limit until their definitive OS completion packet.

These caps apply to the new signed Host offload APIs, not to
the low-level legacy `spawn_native_pinned` or raw
`VersionedActorRef::send()` pathways. One common route
and default effect executor policy remain future integration work.

## Follow-up validation

Compiler+Clang ABIs, callback/drop pin lifetimes, timer saturation,
actor-close races, effect worker panics, native cancellation, network
deadlines, hot DSO unloading, multi-version recovery and QPS are
not yet validated by executable tests.

## Terminal observer design and known gaps

The runtime now exposes a detachable `ActorExitWatch` callback
subscription. Callbacks run strictly after an Actor becomes
quiescent and outside the mailbox lock; dropped subscriptions
unsubscribe without waiting for parent termination. Native async
sessions keep the subscription in their shared continuation control
state and release it when the continuation completes, fails or
closes. Late registration against an already-exited Actor invokes
the callback immediately.

This is a notification-based safety barrier rather than kernel
preemption. A blocking Effect already running on an external worker
must still be interrupted or timed out by its real OS/provider I/O
backend. A forced continuation close does not forcibly destroy that
worker's independent Callback pin. As with other steps in this
project, these new paths have only regression SOURCE, no executed
acceptance tests.

## Concurrent reply and timer-registration barrier

`ReplyPort::reply` now records the exact request ID of an accepted
reply before removing its tracked TimerId. If timer scheduling races
with that acknowledgement, the insertion path checks the reply
identity/terminal flag under the registry lock and cancels the just
scheduled timer without retaining an obsolete entry. Timer callback
destruction is always outside the control mutex to allow reentrant
native Drop glue. The continuation still checks request IDs when
processing queued responses; the control registry is not a substitute
for Frame-level event validation.
