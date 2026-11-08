# ucell Actor 异步等待与唤醒注册表（SRC）

本轮新增 `ucell-nested-vm::wait_registry::WaitRegistry`，用于把已暂停的 Actor 续体和异步 I/O、RPC 回复或定时器事件关联起来。等待期间不占用 Scheduler worker；完成事件触发有界的一次性入队，执行者从自己的续体状态恢复。

它补齐的是 **Host 等待/唤醒协调层**，并非重新实现 `ucell-async-host`、`ucell-timer`、`ucell-io`、Mio、epoll 或 IOCP。还没有将所有 `.cer await` 表达式统一接入该注册表。

## 接口

```rust
let waits = WaitRegistry::new(scheduler.handle(), 4096)?;
let ticket = waits.register(
    WaitSource::Io(operation_token),
    pinned_code_image,
    suspended_runnable,
    Some(deadline),
)?;
// 只有 OS 最终确认缓冲区不再被使用后才触发：
waits.complete_confirmed_io(operation_token, confirmed_completion)?;
let delivery = waits.take_ready(ticket);
```

除了 I/O，还支持 `WaitSource::Rpc(u128)` 关联 128 位请求 ID 和 `WaitSource::Timer(u64)`。可使用 `complete_rpc`、`fire_timer`、`cancel`、`expire_due`、`retry_wake` 和 `close`。完成后通过 `take_ready(ticket)` 一次性领取 `WaitDelivery`，其中保留原 `CodeImage` 的 `Arc`，避免在消费完成事件时提前回收旧版本代码。

## 关键状态约束

- 等待票据按单调 `u64` 分配，耗尽拒绝，不循环复用。I/O 使用 `ucell-io::OpToken { slot, generation }` 防止 OS 操作槽复用后误命中旧等待。
- 同一个 Source 在消费完成事件前只能有一个注册。重复完成、超时、取消或 RPC 回包采用先到先得的终结竞争规则；已经产生事件的等待不会再次入队。
- 等待注册及完成事件在短锁内确定状态，**Scheduler 的 enqueue 在锁外调用**。若 Scheduler 停止或拒绝任务，事件保留在 Ready 状态，可通过 `retry_wake` 重试或手动 `take_ready` 消费。
- 带截止时间的等待由最小堆驱动 `expire_due(now,limit)`；每个 Host poll turn 最多处理 limit 条，过期但已完成的堆节点忽略。大量长期过期节点通过有界比例触发重建，不随重复注册无限累积。
- 等待表容量限制为 1–65,536；单条 RPC 完成载荷最多 1 MiB。**同时限制全部尚未领取的 RPC 结果缓存总字节数**：默认 8 MiB，可通过 `WaitRegistry::with_reply_budget` 调整，最高 64 MiB。达到上限时返回 `WaitError::BufferFull`，该票据仍处于 Pending，调用者可在内存释放后重新提交结果；不会隐式驱逐其他未完成等待。成功 `take_ready` 会准确回收全局字节计数。
- `WaitRegistry::close` 拒绝新注册，将尚未完成的等待唤醒为 Cancelled，但不覆盖已提交的结果。
- 事件唤醒只负责将可运行任务交给调度器；**任务必须在注册前处于暂停、未入队状态**，不能同时由其他路径将同一 Runnable 排入调度队列。该层尚未实现解释执行器的 `await` 操作码与自动绑定。

## 原生 I/O 安全边界

`complete_confirmed_io` 接受 `ucell-io::ConfirmedCompletion`，在原 NativeIo 回调 pin 保护的 `dispatch` 作用域内执行唤醒，同时核对等待任务的 **CodeImage version 与 release ID**。只有内核真正结束缓冲使用权后才允许这种确认；取消 I/O 意图不能直接释放内核仍可能引用的 `KernelBuffer`。

若 OS 确认结果表明 `cancel_requested`，唤醒事件为 Cancelled，即便 OS 最终给出了 Bytes 数量。不同发布版本的确认事件被拒绝，不会唤醒错误镜像的 Handler。

简化的 `complete_io` 只适用于外部代码已经完成 OS 确认和版本验证的场景；真实异步内核路径应优先使用 `complete_confirmed_io`。事件表只持有调度和状态引用，不接管 `OperationTable` 底层 buffer 所有权。

## Reactor 批量转发入口

`WaitRegistry::drain_confirmed_io(&operation_table, max)` 可由 I/O 完成管理线程周期性调用。它使用 `OperationTable::try_take_ready_async` **只领取已有 OS 最终 ACK** 的 Token 与对应 `ConfirmedCompletion`，每次最多处理 `min(max,4096)` 个事件，逐条执行 CodeImage identity 检查和 Scheduler 唤醒。返回原始 `Vec<(OpToken,Result<Wake,WaitError>)>`，保留所有不匹配/关闭/错误 release/调度失败的结果供 Host 记录和修复；它不在 Actor worker 上阻塞等待内核 I/O。

这层不会提交操作系统 I/O，不负责分配、释放仍在内核使用的缓冲区，也不隐式丢弃未确认结果。确认事件的原 NativeIo 回调 pin 保留到处理完成并交接等待表的 CodeImage 引用；未注册/错误版本的 ACK 仍作为显式错误报告。

## 源级 `.cer await` 连接层（本轮补充）

已有 `WaitRegistry` 现在通过 `ucell-nested-vm::async_wake::AsyncWakeTask` 接到 `ucellc-continuation`、`ucell-async-vm::PlanMachine` 和 `ucell-coro::Frame`。`AsyncWakeTask` 的首次入队与后续唤醒使用此注册表的同一个 Scheduler；收到 `Step::Waiting` 后注册 RPC Source，释放工作线程；Host 通过 `take_effect` 领取已注册的单次效果意图，`complete_rpc` 将规范化响应准确送回原 Frame。多个 `await` 可顺序执行，不需要重复执行前序计算。

RPC 结果发送者需要在背压时保留原 payload，因此额外新增 `try_complete_rpc_owned(id,Vec<u8>)`；在 `BufferFull`、不存在的请求 ID、错误长度和重复完成时将**原始 Vec** 与错误一起返回，避免外部效果成功后因队列容量失去响应。老接口 `complete_rpc` 保持不变供无需保留原 Vec 的调用方使用。

`AsyncWakeTask::snapshot_waiting` 只允许在效果意图已被 Host 领取后生成带 CodeImage / Actor namespace / request ID 的规范化快照信封；`restore_waiting` 以 `Frame::from_waiting` 恢复原 RPC 等待而**不自动重发外部效果**。详见 [`ACTOR-ASYNC-AWAIT-BRIDGE.md`](ACTOR-ASYNC-AWAIT-BRIDGE.md)。

## 尚未完成

1. `.cer await` → Actor 递归 Typed MIR 的 `Await/Resume` 指令和参数恢复绑定。
2. 编译器生成的独立 CodeImage 原生续体与 I/O 活跃任务的自动管理、异常处理和公平调度。
3. 跨节点 WaitTicket 关联、远端断线重试及可靠 exactly-once I/O 语义。
4. 超时源与全局 TimerService 的自动轮询联动、主动 OS cancellation 提交。
5. Windows/Linux 真机 I/O 性能、Race/内存/故障、clang 与 CI 验收。

已经加入源码回归用例，包括旧 generation、重复回包、取消和完成并发竞争、局部截止时间、关闭和容量、Scheduler 拒绝入队、CodeImage pin、已确认内核缓冲完成和不同 release ID 保护。

**状态：SRC only。** 本轮没有编译或运行测试、CI、原生系统 I/O 及 benchmark。仍维持语言核心无 SQL/PostgreSQL 依赖。
