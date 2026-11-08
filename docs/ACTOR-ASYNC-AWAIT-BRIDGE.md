# ucell 源级 async/await 与 Actor 等待票据调度贯通（SRC）

> **2026-11-05 架构更新：**对外统一称 **ucell VM**（虚拟机运行时）。下文历史描述的 Host 执行层即 VM 内部执行层；`Host`/ `Guest` ABI 符号保持兼容。已取消崩溃后持久化恢复、WAL、durable effect journal、结果跨进程重放等规划。仅保留进程内异步续体、背压和热更新状态迁移。下文涉及持久化恢复的内容为历史讨论，不再是开发目标。详见 `docs/CORE-ROADMAP.md`。


本次在 `ucell-nested-vm` 新增 `async_wake::AsyncWakeTask`：直接复用已有 `ucellc-continuation::lower`、`ucell-async-vm::PlanMachine` 和 `ucell-coro::Frame`，通过前一阶段的 `wait_registry::WaitRegistry` 实现 **受限 `.cer async fn` 到一次性等待、唤醒和恢复执行的完整进程内路径**。

这不是新的语言级 `await` 解析器，也不会将普通同步/递归 `Option/Result` Actor Handler 自动转换为异步函数。原先的 async 降级规则（显式局部类型、顶层有限 await、标量 frame、有限控制流）仍然适用。

## 示例

```cer
async fn query(id:i64)->i64 {
    let fetched:i64=await fetch(id);
    let scaled:i64=await multiply(fetched);
    return scaled+1;
}
```

完整示例位于 `examples/actor-async-wake-demo`：

```text
cargo run -p ucell-actor-async-wake-demo
```

示例将源码解析和降级为 ContinuationPlan，建立两个 M:N worker，启动 AsyncWakeTask。每次 `await` 只生成一个拥有唯一关联 ID 的 PendingEffect；Host 模拟外部回复并通过 `WaitRegistry::complete_rpc` 唤醒原有 Frame。第二个 effect 使用第一次回复产生的局部变量，证明**不是重复执行 await 之前的表达式**。最终通过 ucell-schema 的规范化字节编码接收返回值。此示例未运行。

## 任务状态机

1. `AsyncWakeTask::new` 使用 `PlanMachine::new` 做源程序验证，封装到 `Frame` 并固定原 `Arc<CodeImage>`。
2. `start()` 只允许一次，首次执行与后续回复使用 WaitRegistry 持有的**同一个 Scheduler**。纯计算预算耗尽会返回 `Step::Yield`，Scheduler 在下个执行片继续。
3. 到达 `Step::Waiting(request_id)` 时，任务从 RequestOutbox 取出效果请求，将关联 ID 编成 `(actor_namespace:u64 << 64) | original_request_id:u64`。namespace 必须非零，因而同一 instance/ordinal 在不同 Actor 上不会冲突。
4. 首先向 WaitRegistry 注册 `WaitSource::Rpc(correlation_id)`、CodeImage pin、Runnable 和截止时间；**仅注册成功后**，Host 才能通过 `take_effect()` 一次性领取外部调用意图。任务从 Scheduler 退出，等待期间**不占用工作线程**。
5. 外部执行者发送 `complete_rpc(correlation_id, canonical_value_bytes)`。注册表按 Request ID 一次性唤醒任务，Scheduler 将其重新执行；任务消费准确的 WaitTicket 和 CodeImage 版本，调用 `Frame::resume(Event::Reply{request_id,body})`，进入 `await` 后的续体状态。
6. 另一个 await 会重复 3–5；`Complete` 和 `Failed` 都是单消费者终端结果，`take_result()` 最多交付一次。
7. `cancel()` 与回包、超时并发时，只有一个等待票据事件能够触发唤醒；取消还会终止 Frame 并释放 WaitRegistry 的保留强引用，不让终端任务继续保持旧 CodeImage pin。
8. 超时通过 Host 外部调用 `expire_due(now,limit)` 推进；目前不创建每个 await 一条定时线程。截止时间使用 `Instant`，不受墙钟回拨影响。

## 恢复 Checkpoint：不重复发起外部效果

`snapshot_waiting()` 仅在真正等待 RPC 时生成**规范化的源级续体快照信封**，包括：格式版本、原 CodeImage 版本、原 CodeImage release ID、Actor namespace、正在等待的 request ID 和 PlanMachine 的规范 frame bytes（其内部包含执行计划指纹及活跃局部变量）。它**只是快照，不会自动从原进程转移执行所有权**。

`restore_waiting(...)` 会核对明确传入的原 CodeImage 身份、信封和 PlanMachine 的执行计划指纹，并使用 `Frame::from_waiting` 重建正确 Waiting 状态，绑定**原关联请求 ID**。恢复后的 Task 已标记为初始调度完成，既不再次 `Start`、也不向外部暴露新的 PendingEffect；它仅能等原 RPC 完成信号后继续。相同 WaitRegistry 中已注册的请求会拒绝第二个恢复者（DuplicateSource），避免同一等待票据由两个执行器消费。

**恢复操作不是跨节点 Exactly-Once 保证**。当原程序崩溃后，已经发送的外部效果可能处于“已执行但回复丢失”的不确定状态；必须由 Host 的 durable effect log/外部幂等协议确定原结果或明确终止。不能调用 `restore_waiting` 后自动重发有副作用的操作，也不能将信封当作密码学签名授权。跨 registry 的单一所有者迁移仍需全局 fencing/租约或原子 ownership 转移。

## 资源与系统边界

- 仍复用 `ucellc-continuation` 和 `ucell-async-vm` 已有的执行计划及 frame 限制，当前仅支持它们能安全验证的受限同步计算 + await，不支持递归 Option/Result Actor 状态直接跨 await。
- RPC 载荷缓存受到 WaitRegistry 的单条 1 MiB、全表默认 8 MiB、配置最高 64 MiB 限制；等待票据也有容量上限。被拒绝的回复需要由 Host 处理背压，不应自动丢弃或循环重发。
- `AsyncWakeTask` 保存外部效果意图而**不执行**外部 I/O；实际 TCP/文件/HTTP 的网络提交由 Host 的专门 Reactor/EffectExecutor 完成。真正内核 I/O 完成路径还需保证 `OperationTable` 最终 OS ACK 和 CodeImage pin 生命周期。
- 该接口接收 `ucell-schema::encode(Value)` 的规范回复字节，不是未验证的任意 TCP 原始数据；类型错误会由 PlanMachine 拒绝，不能向 Actor StateStore 提交不完整状态。
- ActorStore 的 revision CAS 和 typed state commit 仍是另一层。此阶段**未把 `.cer async fn` 自动生成一个支持状态修改的递归 Actor Handler**，也未完成原生 LLVM await 的全自动路由。
- Task 源码没有 OS 线程等待或任何定时器后台协程；Host 需要主动驱动效果发送、I/O 完成和 deadline sweep。活跃效果超时或取消时，外部副作用不能自动回滚。

## 本轮源码回归

已新增不执行的测试源码，覆盖：两个连续 await 的参数传递/恢复、不重放首次效果、128-bit 关联 ID 的 Actor namespace 区分、错误关联 ID、截止时间、取消释放等待票据和 CodeImage 引用、单次初始入队、等待快照复用及恢复后拒绝重新 Start、错误发布身份和修改过的计划指纹，以及对同一等待请求的重复恢复拒绝。

**验收状态：SRC only。** 本轮没有运行 Cargo、单元测试、demo、LLVM verifier、真实操作系统 I/O 或 CI。代码仍保持 `feature/runtime-s0` 单分支，不增加 SQL/PostgreSQL 核心依赖。


## RPC effect intent claim (source-only)

`AsyncWakeTask::take_effect` now uses
`WaitRegistry::claim_rpc_effect(ticket, correlation_id)` under the registry
mutex. The claim checks source identity, Pending phase, non-expired deadline,
and a per-registration one-time claim bit. Competing consumers cannot both
take the same dispatchable source request. This closes the former read-only
`is_pending` check versus claim race and keeps the checkpoint rule:
an effect which has been handed off must never be replayed by restore.

**Important boundary:** claiming is an irreversible transfer of an *intent*
to the Host, not proof of OS or remote submission. A cancel/timeout can
happen after the claim and before the transport writes; the Host MUST treat
the intent as potentially dispatched and use a correlation/idempotency
protocol to reconcile an unknown external outcome. It MUST NOT blindly
retry the original effect after recovery. This phase does not provide
distributed Exactly-Once semantics.

Source tests cover two concurrent consumers of the same task, cross-ID
rejection, expired waits, already signalled waits and non-replay recovery.
Cargo/LLVM/runtime execution remain deferred to the acceptance phase.


## Generation-bound RPC reply admission (source-only)

The reply path now resolves `WaitSource::Rpc(correlation_id)` and commits
the result under **one registry mutex**, rather than looking up a ticket
under one lock and committing under a later lock.

For a Host that owns the original `PendingEffect`, prefer
`try_complete_rpc_ticket_owned(effect.ticket, effect.correlation_id, bytes)`.
It rejects a stale ticket even when the same correlation identifier has
been re-registered by a replacement task. The original reply buffer is
returned on rejection; it must not be assigned to the replacement task.
The one-argument correlation-only `complete_rpc` API remains available for
compatibility but cannot distinguish two *different generations* that
intentionally reuse an identical correlation ID.

The source-level two-await demo now uses the ticket-bound admission
for both replies. Tests cover sequential reuse, stale ticket rejection,
wrong correlation ID, preserved reply bytes and successful delivery to
the current registration. This is not a durable external idempotency
protocol or proof that a network peer supplied a legitimate response.

No Cargo compilation, test execution, actual network traffic or LLVM
verification was performed for this source change.


## RPC intent handoff / transport submission gate (source-only, 2026-11-04)

The WaitRegistry now tracks source-level RPC intent as
`Unclaimed -> Claimed -> Submitting`, separately from the
`Pending -> Ready` wait completion phase.

- `AsyncWakeTask::take_effect()` makes the unique `Claimed` transition
  and transfers the owned request to the Host.
- `PendingEffect::begin_submission(&waits)` is the one-time
  `Claimed -> Submitting` admission gate, verifying the exact wait ticket,
  correlation ID, unexpired deadline and Pending state under one mutex.
  A Host must invoke this directly before attempting its first transport
  submission; if false it MUST NOT send the request.
- `PendingEffect::cancel_before_submission(&waits)` atomically changes a
  still-Claimed request into a Cancelled wake event and returns true.
  After Submitting it returns false because external execution may be
  uncertain. An ordinary task cancellation can still stop local continuation
  execution but cannot revoke a committed network side effect.
- `AsyncWakeTask` maps an explicit Cancel wake event to a terminal
  `AsyncWakeError::Cancelled`.

This tracks process-local *admission*, not delivery acknowledgement.
A successful `begin_submission` cannot guarantee the bytes reached a
peer, nor does it fence an arbitrary delay **after** the method returns
and before a Host transport call. Full transport atomicity requires a
Host-owned submission fence/queue plus an idempotent remote protocol.
Never automatically resend a possibly submitted effect on restart.

New source tests cover cancel-before-send, one-shot begin, wrong ticket/ID,
deadline rejection without an expiry sweep, and response after submission.
The source-level demo executes the same gate before each simulated reply.
All tests remain unexecuted under the current source-only milestone.


## Bounded Host effect execution bridge (source-only, 2026-11-04)

`ucell-nested-vm::async_effect_executor::try_submit_source_effect`
connects an already-claimed `PendingEffect` to
`ucell-effects-executor::EffectHandle` rather than invoking a provider
callback on a scheduler worker.

The bounded worker invokes `PendingEffect::begin_submission`
immediately before the provider callback. A source task cancelled or
expired while waiting in the worker queue cannot start that callback.
An owned `QueuedIntent` guard calls `cancel_before_submission` if
the queue rejects or abandons the still-unsent closure. Provider
panics request local wait cancellation and are rethrown for the pool's
panic containment. They are NOT evidence that remote side effects
never occurred.

After provider return, the bridge routes result bytes through
`try_complete_rpc_ticket_owned(ticket,correlation_id,bytes)`.
The caller's `on_reply` callback receives the complete owned
admission result, including rejected payload on backpressure. It
must retain/reconcile an already-produced result, not invoke the
provider a second time. The bridge does **not** persist rejected
replies, authenticate a network peer, or provide durable idempotency.

The `actor-async-wake-demo` now sends both source-level awaits
through the real bounded Host worker pool (with local fake provider
callbacks); no real network call is made. Source tests cover provider
execution, pool-closed admission failure, and queued cancellation
before worker pickup. Tests and demo remain unexecuted under this
source-first milestone.


## Retained completed effect results (source-only)

The bounded Host bridge now also exposes
`try_submit_source_effect_retained`. A provider result is packaged as an
owned `CompletedEffectReply` with the original WaitTicket, correlation
ID and canonical reply bytes. Calling `try_deliver(self)` attempts
single-reply admission without re-running the provider. When the
WaitRegistry refuses an already-executed result (e.g. aggregate reply
backpressure), the exact owned receipt is returned with the error.
`into_parts()` allows a Host reconciliation journal to take ownership
of all three fields. The legacy `try_submit_source_effect` remains
as a compatibility wrapper around this mechanism.

The two-await example now uses retained replies. A source test forces
`BufferFull` with a deliberately tiny reply budget and checks that
the original result survives, while the provider executes exactly once.

**Remaining limits:** these receipts live in process memory until a
Host callback preserves them. This does not implement durable storage,
remote acknowledgement, retry scheduling or provider idempotency;
the Host must persist/reconcile a completed result before it is dropped.
Compilation and runtime tests remain deferred.


## Bounded in-process result custody and retry (source-only, 2026-11-05)

`ucell-nested-vm::retained_reply_queue::RetainedReplyQueue` is a
thread-safe, **volatile** holding area for already-executed RPC replies.
It enforces independent maximum reply count and aggregate byte budget;
`try_store` never drops or evicts a rejected receipt, and returns the
original `CompletedEffectReply` on full/oversized admission.

`try_deliver_oldest` takes one receipt out of the queue before calling
the WaitRegistry, avoiding scheduler/provider execution while holding the
queue mutex. If reply admission still fails, the exact receipt is returned
to the caller to requeue or reconcile; it is **not silently retried**.
`take_older_than(now,age,limit)` similarly returns aged receipts to
an external journal/supervisor without silently deleting completed
effects. Hosts should call it to transfer unresolved results before
shutting down or releasing an old CodeImage.

`try_submit_source_effect_custodied` is a convenience Host adapter:
it attempts immediate ticket-bound reply delivery after provider execution,
stores only `BufferFull` replies in the bounded custody queue, and passes
stale/cancelled/unstoreable results with their exact ownership to the
`on_unstored` reconciliation callback.

This work does **not** persist to disk, survive a process crash, or
provide provider-side Exactly-Once semantics. A Host must supply its own
durable intent/result journal and idempotency protocol where required.
The custody queue cannot transparently make a full WaitRegistry accept
a reply; it only prevents unnecessary provider re-execution and gives
the Host explicit control of already-produced bytes.

Source tests cover byte/count limits, rejection with original data,
stale receipt extraction, executor backpressure handoff, and successful
reply retry after older ready bytes are consumed. Cargo compilation,
integration execution and performance measurements are still pending.
