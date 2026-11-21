# Actor 异步邮箱路由与乐观状态提交

状态：在 `feature/runtime-s0` 中仅**提交了源码**。本里程碑未运行任何代码编译、测试、CI、原生执行、原生卸载、运行时模糊测试或性能基准。

## 邮箱边界为何重要

一个 Actor 由单个 Actor 邮箱串行化。若宿主侧在已经入队的同步请求之前取快照，就可能观察到更旧的状态。同样，如果在邮箱之外观察到某个发布并据此选择异步消息处理器，再在迁移之后执行该消息，就可能调用到另一个版本的同步函数。

现在有两条 Actor 邮箱命令封住这些缺口：

- `submit_snapshot()` 入队一个纯快照操作。在该命令的邮箱轮次中，`ProgramCell` 在同一把锁下读取状态字节、状态 revision、Actor 类型 ID、schema 版本与**确切的**发布 ID。它不执行访客代码，也不修改状态。
- `submit_release_bound(expected_release, message)` 入队一个同步调用。在该轮次执行时，它在持有同一把迁移/派发锁的情况下，把期望发布与实际安装的 CodeImage 比对。不匹配则返回 `GuestError::Version`，且不执行处理器。

两个操作都受既有 Actor 邮箱容量约束。`SnapshotReceipt` 与 `BoundCallReceipt` 提供非阻塞的 `try_result()`；阻塞式 `wait` 仅供外部宿主线程使用，绝不是 Actor worker。

## 签名宿主路由

`ReleaseManager::route_actor_message(actor, message)` 是一条显式的宿主入口路由，只从已校验的 `Prepared` 发布读取方法元数据。它区分已注册的异步 MethodId 与其他/同步消息。

- 同步 ⇒ `RoutedActorMessage::Synchronous(BoundCallReceipt)`，并在 Actor 邮箱锁下做发布绑定执行。
- 异步 ⇒ `RoutedActorMessage::Asynchronous(PendingAsyncRoute)`，以及一条邮箱有序的状态快照命令。
- 邮箱满/已停止/已关闭 ⇒ `RouteReject` 保留**原始的**规范 Value，供宿主重试或显式过载拒绝。
- 竞争迁移 ⇒ 同步轮次在处理器执行之前被拒绝；异步快照/启动若其发布与所选签名 CodeImage 不同，也会被拒绝。

`PendingAsyncRoute::try_start()` 由宿主的 I/O/控制 worker 轮询，不忙等。当其快照回执到达时，它解析原始预备发布与签名异步目录，然后启动一个带钉子的 GuestAsyncV1 续延。

`PendingAsyncRoute::try_start_for_commit()` 使用完全相同的票据，并返回 `AsyncCommitSession`。原生启动失败对该路由视为终态：调用方绝不能盲目重放可能已被准入的效果。

这是**选择性启用的宿主路由**。普通的 `VersionedActorRef::send()` 仍保持同步；把路由器自动注册为每个 Actor 的默认发送器、并统一所有网络入口路径，是独立的里程碑。

## await 完成 → Actor 状态 CAS

本剖面中的原生异步处理器跨 await 只观察不可变状态快照。要写状态，宿主**必须**使用既有的 Actor 邮箱提交命令，而不是在续延内部给字段赋值，或改动 Actor 指针。

`ReleaseManager::spawn_actor_async_message_for_commit()` 为启动与最终提交捕获同一张票据。另一种方式是 `PendingAsyncRoute::try_start_for_commit()`，它在邮箱有序的异步快照轮次中捕获票据。

`AsyncCommitSession::poll_with(mapper)` 是一个非阻塞状态机：

```text
运行中的原生 AsyncSession
       |
       | 终态成功：规范结果 Value 解码一次
       v
Map(原始 StateTicket, 结果) -> 候选 Actor Value
       |
       | 邮箱满：保留同一候选；稍后重试准入
       v
Actor 邮箱 Commit(原始 StateTicket, 候选)
       |
       | 邮箱执行时检查 发布/类型/schema/revision 以及
       | 确切的原始快照；通过 schema 物化候选
       v
Committed(new_revision) 或 StateConflict / Version / 非法 schema
```

mapper 是受信任的宿主 Rust 代码，不得阻塞，也不得使用未钉住的原生函数指针。它至多被调用一次，即使 Actor 邮箱已满。mapper 的 panic 会被捕获并报告为 `MapperPanicked`，不允许穿过 Actor 代码展开。

一旦 Commit 命令已入队，取消就无法承诺回滚。超时不是"效果未发生"的证明。成功的 `Committed(revision)` 会被缓存为会话终态；后续轮询绝不会发送重复提交。

这保护了陈旧写入，但它**不是**与外部效果一起的事务。精确一次的外部 I/O 仍需既有的持久收件箱/效果协议，以及提供方的幂等操作。不执行任何自动冲突重试/合并。

## 崩溃安全的异步实例分配与准入配额

`ReleaseManager::route_actor_message` 现在会在入队 Actor 邮箱快照**之前**，预留一个非零的原生异步实例 ID 与一份有界配额。预留会同时计入等待中的 `PendingAsyncRoute` 对象与正在运行的原生续延。

默认上限是全局 1024、每 Actor 32；通过 `set_actor_async_limits` 配置。池满时返回包含原始规范消息的 `RouteReject`，不启动新的 await，也不猜测 ID。可在路由待处理期间调用 `PendingAsyncRoute::instance()`，或直接使用分配版启动方法从而完全不传 ID。

原生 ID 通过独立的私有 `CounterJournal` 以 65536 个一块做持久预留。重启后未使用的 ID 会被跳过而不是复用。该命名空间是单进程的，尚不能安全应对磁盘回滚或多进程集群复用。

待处理路由支持 `cancel_pending()`。原生启动之后，配额由 AsyncHost 回调的生命周期持有；签名路由会话启用尽力而为的丢弃时取消。取消请求不意味着效果回滚、终态清理或提前释放配额。

持久化 ID、配额、取消与剩余多节点栅栏契约见 [异步实例配额](异步实例配额.md)。

## 待办事项

- 在普通 Actor `send()` 与所有网络/通信处理器上自动路由，且不改变其版本语义。
- 每 Actor 与全局的在途异步/效果配额、公平性、截止时间强制与准入计数。
- 为一等 `.cer` 语法提供事务性的 await 后状态更新与编译器生成的候选构建器。
- 集群安全的实例命名空间/纪元栅栏、活动效果截止时间，以及 Actor 终止或迁移后的协调取消（单进程持久 ID 块现已具备）。
- 端到端构建与测试：LLVM IR 有效性、ABI 兼容性、原生帧路由、真实回滚与竞态压力、ASAN/TSAN、DSO 热卸载，以及与 Erlang/OTP 的性能对比。

## 专用效果 worker 与原生回调保护

签名 Actor 路由现在为原生效果回调提供卸载式/带超时的变体。全局/每 Actor 效果配额、有界 worker 池调度、准入时截止时间、旧 CodeImage 的 Callback 钉子、父 Actor 关闭检查，以及尽力取消的限度，见 [异步效果执行](异步效果执行.md)。

## 父退出联动取消与陈旧定时器清理

路由 AsyncSession 现在针对**原始**父 Actor 的静默退出屏障注册可分离的 Actor 退出回调。父停机时它们向子续延发出非阻塞 Cancel，并为饱和邮箱提供私有子 Actor 关闭的回退路径。每个续延在终态清理时（包括强制子关闭）放弃其订阅。被准入到该续延的回复也会取消其对应受跟踪的 `TimerId`；已在运行的定时器事件可能竞争，但会被 Frame 的请求 ID 栅栏拒绝。完整语义见 [异步效果执行](异步效果执行.md)。

## 统一的网络与宿主发送门面

`ReleaseManager::bind_actor(actor)` 现在返回 `RoutedActorRef`。其 `send(Value)` 方法自动选择签名同步或异步 Actor 消息路由；`send_wire(WireEnvelope)` 在确切的 CodeImage 发布栅栏下执行版本化 Schema 转换，并保留原始的 128 位请求 ID。`send_packet` 解码规范通信字节，并在解码、版本、签名路由或邮箱准入失败时返回**确切的输入包**，以便网络入口应用自己的过载与重试策略。详见 [统一Actor发送](../network/统一Actor发送.md)。旧的底层 `VersionedActorRef::send` 保持其同步语义。
