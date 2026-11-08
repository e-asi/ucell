# ucell 源级 async/await 与 Actor 等待票据调度贯通（SRC）

> **2026-11-05 架构更新：**对外统一称 **ucell VM**（虚拟机运行时）。下文历史描述的 Host 执行层即 VM 内部执行层；`Host`/ `Guest` ABI 符号保持兼容。已取消崩溃后持久化恢复、WAL、durable effect journal、结果跨进程重放等规划。仅保留进程内异步续体、背压和热更新状态迁移。下文涉及持久化恢复的内容为历史讨论，不再是开发目标。详见 `工程记录/核心路线图.md`。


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

**恢复操作不是跨节点 Exactly-Once 保证**。当原程序崩溃后，已经发送的外部效果可能处于"已执行但回复丢失"的不确定状态；必须由 Host 的 durable effect log/外部幂等协议确定原结果或明确终止。不能调用 `restore_waiting` 后自动重发有副作用的操作，也不能将信封当作密码学签名授权。跨 registry 的单一所有者迁移仍需全局 fencing/租约或原子 ownership 转移。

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


## RPC 效果意图的领取（仅源码）

`AsyncWakeTask::take_effect` 现在在注册表互斥锁下调用
`WaitRegistry::claim_rpc_effect(ticket, correlation_id)`。
这次领取会校验来源身份、Pending 阶段、未过期的截止时间，
以及每个注册项的一次性领取位。竞争的消费者无法同时拿走
同一个可派发的源请求。这封住了此前"只读 `is_pending` 检查"与真正领取之间的竞态，
并维持那条检查点规则：**已经被交接出去的效果，绝不能被 restore 重放**。

**重要边界：**领取是把一份**意图**不可逆地转移给 Host，
而不是操作系统或远端已提交的证明。取消/超时可能发生在领取之后、
传输写入之前；Host **必须**把该意图视为"可能已派发"，
并用关联 ID/幂等协议去对账一个未知的外部结果。
它**绝不可**在恢复之后盲目重试原来的效果。
本阶段不提供分布式 Exactly-Once 语义。

源码测试覆盖同一任务上的两个并发消费者、跨 ID 拒绝、已过期等待、
已发出信号的等待，以及不重放的恢复。
Cargo/LLVM/运行时执行仍推迟到验收阶段。


## 绑定代数的 RPC 回复准入（仅源码）

回复路径现在在**同一把注册表互斥锁**下解析 `WaitSource::Rpc(correlation_id)`
并提交结果，而不是在一把锁下查票据、再在之后另一把锁下提交。

对于持有原始 `PendingEffect` 的 Host，请优先使用
`try_complete_rpc_ticket_owned(effect.ticket, effect.correlation_id, bytes)`。
即便同一个关联标识符已被一个替代任务重新注册，
它也会拒绝一个陈旧的票据。被拒时原样返回原始回复缓冲区；
它**不得**被赋给替代任务。
单参数的、仅凭关联 ID 的 `complete_rpc` API 出于兼容仍然保留，
但它无法区分两个**不同的代数**故意复用同一关联 ID 的情形。

源码级双 await 演示现在两条回复都使用票据绑定的准入。
测试覆盖顺序复用、陈旧票据拒绝、错误的关联 ID、被保留的回复字节，
以及成功投递给当前注册项。这**不是**持久化的外部幂等协议，
也不能证明某个网络对端提供了合法响应。

本次源码改动**未执行** Cargo 编译、测试执行、真实网络流量或 LLVM 校验。


## RPC 意图交接 / 传输提交门（仅源码，2026-11-04）

WaitRegistry 现在把源级 RPC 意图单独跟踪为
`Unclaimed -> Claimed -> Submitting`，与等待完成阶段
`Pending -> Ready` 相互独立。

- `AsyncWakeTask::take_effect()` 完成唯一的 `Claimed` 迁移，
  并把自有请求转移给 Host。
- `PendingEffect::begin_submission(&waits)` 是一次性的
  `Claimed -> Submitting` 准入门，在同一把互斥锁下校验精确的等待票据、
  关联 ID、未过期截止时间与 Pending 状态。
  Host **必须**在尝试第一次传输提交之前直接调用它；
  若返回 false，则**绝不可**发送该请求。
- `PendingEffect::cancel_before_submission(&waits)` 原子地把一个仍处于
  Claimed 的请求改成 Cancelled 唤醒事件并返回 true。
  进入 Submitting 之后它返回 false，因为外部执行可能已经不确定。
  普通的任务取消仍可以停止本地续延执行，但无法撤销一个已提交的网络副作用。
- `AsyncWakeTask` 把显式的 Cancel 唤醒事件映射为终态
  `AsyncWakeError::Cancelled`。

这跟踪的是进程本地的**准入**，不是投递确认。
一次成功的 `begin_submission` 既不能保证字节已到达对端，
也不能 fence 方法返回**之后**、Host 传输调用之前那段任意延迟。
完整的传输原子性需要一个 Host 自有的提交 fence/队列，
外加一个幂等的远端协议。重启之后，**永不**自动重发一个可能已提交的效果。

新增源码测试覆盖发送前取消、一次性 begin、错误的票据/ID、
无过期清扫时的截止时间拒绝，以及提交之后的响应。
源码级 demo 在每次模拟回复之前执行同一个门。
在当前仅源码里程碑下，所有测试仍未执行。


## 有界 Host 效果执行桥（仅源码，2026-11-04）

`ucell-nested-vm::async_effect_executor::try_submit_source_effect`
把一个已领取的 `PendingEffect` 接到
`ucell-effects-executor::EffectHandle`，而不是在调度器 worker 上
直接调用提供方回调。

有界 worker 在提供方回调**之前**立即调用 `PendingEffect::begin_submission`。
一个在 worker 队列里等待时被取消或过期的源任务无法再启动那个回调。
一个自有的 `QueuedIntent` 守卫会在队列拒绝或放弃那个仍未发送的闭包时
调用 `cancel_before_submission`。提供方 panic 会请求本地等待取消，
并被重新抛出交给池的 panic 遏制。它们**不**是"远端副作用从未发生"的证据。

提供方返回之后，桥把结果字节经
`try_complete_rpc_ticket_owned(ticket,correlation_id,bytes)` 路由。
调用方的 `on_reply` 回调会收到完整的自有准入结果，
包括因背压而被拒的负载。它必须保留/对账一个已经产出的结果，
**不能**再次调用提供方。该桥**不**持久化被拒的回复、不认证网络对端，
也不提供持久化幂等。

`actor-async-wake-demo` 现在把两次源码级 await 都经真实的有界 Host worker 池发送
（配本地假提供方回调）；不发起真实网络调用。
源码测试覆盖提供方执行、池已关闭时的准入失败，以及 worker 取走之前的排队取消。
在这个源码优先里程碑下，测试与 demo 仍未执行。


## 保留已完成的效果结果（仅源码）

有界 Host 桥现在另外暴露 `try_submit_source_effect_retained`。
提供方结果被封装成一个自有的 `CompletedEffectReply`，
携带原始 WaitTicket、关联 ID 与规范回复字节。
调用 `try_deliver(self)` 会尝试单次回复准入，而**不**重跑提供方。
当 WaitRegistry 拒绝一个已执行的结果时（例如聚合回复背压），
那个精确的自有回执会随错误一起返回。
`into_parts()` 允许 Host 的对账日志接管这三个字段的所有权。
遗留的 `try_submit_source_effect` 保留为该机制之上的兼容包装器。

双 await 示例现在使用保留式回复。一个源码测试用故意设得极小的回复预算强制
`BufferFull`，并检查原始结果存活、而提供方只执行恰好一次。

**仍存在的限制：**这些回执在 Host 回调保存它们之前一直活在进程内存里。
这**不**实现持久化存储、远端确认、重试调度或提供方幂等；
Host 必须在丢弃之前把已完成结果持久化/对账。
编译与运行时测试仍然推迟。


## 有界的进程内结果托管与重试（仅源码，2026-11-05）

`ucell-nested-vm::retained_reply_queue::RetainedReplyQueue` 是一个线程安全的、
**易失的**存放区，用于已执行的 RPC 回复。
它强制独立的回复条数上限与聚合字节预算；
`try_store` **永不**丢弃或驱逐被拒回执，并在满/超大准入时返回原始的
`CompletedEffectReply`。

`try_deliver_oldest` 在调用 WaitRegistry 之前先把一条回执取出队列，
避免在持有队列互斥锁时执行调度器/提供方。如果回复准入仍然失败，
那个精确的回执会退回调用方以重新入队或对账；它**不会被静默重试**。
`take_older_than(now,age,limit)` 同样把老化回执退还给外部日志/监督者，
而不是静默删除已完成的效果。Host 应在关停或释放旧 CodeImage 之前调用它，
以转移未解决的结果。

`try_submit_source_effect_custodied` 是一个便利的 Host 适配器：
它在提供方执行之后先尝试票据绑定的即时回复投递，
只把 `BufferFull` 的回复存入有界托管队列，
并把陈旧/已取消/无法存储的结果连同其精确所有权交给
`on_unstored` 对账回调。

这项工作**不**写盘、**不**能跨进程崩溃存活，
也不提供提供方侧的 Exactly-Once 语义。在需要的地方，
Host 必须自备持久化意图/结果日志与幂等协议。
托管队列无法凭空让一个已满的 WaitRegistry 接受某条回复；
它只防止不必要的提供方重跑，并把已产出字节的处置权明确交给 Host。

源码测试覆盖字节/条数上限、拒绝时保留原始数据、陈旧回执提取、
执行器背压交接，以及旧的就绪字节被消费之后成功的回复重试。
Cargo 编译、集成执行与性能测量仍待进行。
