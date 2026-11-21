# 统一的签名 Actor 发送器：同步 + 异步 + 通信

**分支：** `feature/runtime-s0`
**状态：** 已提交 Rust 源码与回归夹具；**未**编译、测试或实测。

## 宿主入口 API

普通的 `VersionedActorRef::send(Value)` 仍表示既有的遗留同步 GuestV1 邮箱操作。它的签名无法携带原生异步续延结果或启动/提交回执。静默启动一个原生异步任务、随后丢弃其会话与取消状态的唯一所有者，会是危险的。

宿主现在获得一个显式、轻量的发送门面：

```rust
let sender = releases.bind_actor(&actor);
match sender.send(canonical_message)? {
    RoutedActorMessage::Synchronous(receipt) => {
        // 宿主事件循环轮询 receipt.try_result()。
    }
    RoutedActorMessage::Asynchronous(mut pending) => {
        // 宿主事件循环轮询 pending.try_start_offloaded_timed(...)。
        // 持有返回的 AsyncSession 直到终态完成。
    }
}
```

`RoutedActorRef::send` **自动**依据经密码学校验的、预备好的 Actor CodeImage 元数据（`MessageCatalog` 与 `AsyncActorDirectory`）判断同步还是异步。应用**不**需要根据方法名或不可信标志自行决定。两条路径都进入同一个有界 Actor 邮箱。

返回的 `RoutedActorMessage` 被有意设计为显式，必须由宿主拥有。入队成功**不**等于执行成功或外部效果成功。该 API 非阻塞，不创建后台线程，不绕过邮箱准入，也不会在超时不确定之后静默重试效果。

## 通信/传输入口

`RoutedActorRef::send_wire(WireEnvelope)` 额外完成：

1. 捕获 Actor 确切的 CodeImage/类型/schema 票据。
2. 使用已注册、版本化的 `WireRegistry` 校验并把客户端参数记录适配成规范处理器消息字段；拒绝不受支持的 schema 降级。
3. 适配之后重新检查 Actor 的发布 ID。并发迁移是版本栅栏错误，绝不是在新发布下静默改投。
4. 通过完全相同的 `send` 路径派发，并在 `RoutedWireMessage` 中保留原始 128 位 `request_id`、`handler_id` 与客户端 schema 版本。

`send_packet(Vec<u8>)` 额外提供规范帧解析与校验和验证，服务于 TCP/WebSocket/HTTP 入口。通信损坏、schema 不受支持、Actor 版本竞争或邮箱准入失败时，`WirePacketReject` 返回**完全原始的**字节向量，不重新编码、不丢失请求关联 ID。`WireRouteReject` 同理返回原始 WireEnvelope。这使得传输边缘可以施加背压/重试。

通信校验和**不是**密码学消息签名，也不是用户认证。网络入口仍必须强制已认证的 actor 所有权、ACL、防重放、帧大小上限、速率限制与传输安全。

## 重要的执行保证

- **同步：** `submit_release_bound` 只在实际邮箱轮次仍持有选中其处理器的签名发布时执行。迁移会得到 `GuestError::Version`；它绝不会在另一个版本下调用陌生的处理器。
- **异步：** 邮箱有序的快照轮次在所有前置消息**之后**捕获 Actor 状态。它检查为签名路由目录选定的发布，消耗一份有界原生实例配额，然后启动版本钉住的 GuestAsyncV1。
- **await 结果：** `AsyncCommitSession` 可以把原生结果映射为候选状态，并用**原始** StateTicket 通过 Actor 邮箱 CAS 提交，拒绝陈旧 revision。
- **生命周期：** 父 Actor 退出会联动取消其续延；已完成任务释放这些链接与受跟踪的截止时间。独立的 Callback 钉子保护旧原生 worker 闭包。

## 当前限制与计划中的集成

- `RoutedActorRef` 是宿主级门面，不是对 `VersionedActorRef::send` 的原位改动；旧客户端必须主动采用。
- 调用方仍需运行事件循环或宿主调度器来推进 PendingAsyncRoute 并持有 AsyncSession。未实现自动的端点→回复传输转发。
- 异步效果回调策略、截止时间与配额通过卸载式/带超时的启动方法显式选择；原始启动方法仍保留给受信任的集成使用。
- `WireRegistry` 要求为目标发布注册规范的签名 `MessageCatalog`；未签名的 `send_packet` 字节永远不构成运行代码的授权。
- 线程/OS I/O 取消、动态发布退役、持久响应去重、编译器生成的 await 后状态变更、ABI 正确性以及原生端到端测试仍属未完成项。

在此源码优先的迭代中，未执行任何 Rust 编译器、测试运行器、CI、sanitizer、原生 DSO 热切换或 QPS 基准。

## 有界、显式的事件循环泵

新增的 `ActorRoutePump` 拥有一个有界的在途签名通信请求集合，并以非阻塞的 `poll(max_steps)` 轮转方式推进每个状态。它是普通的宿主自有对象，**不是**隐式后台线程，也不会创建无界队列。

```rust
let sender = releases.bind_actor(&actor);
let mut pump = ActorRoutePump::new(
    sender, &runtime, executor.handle(), timers.clone(),
    |await_request, reply_port| {
        // 受信任宿主对此外部效果的实现。
        // 该回调运行在有界效果执行器中。
    },
    128, std::time::Duration::from_secs(5), 16, 8,
)?;

pump.send_packet(network_frame)?;
for completed in pump.poll(64) {
    // completed.request_id 与 client_schema_version 对应
    // 入口处原始的版本化 WireEnvelope。
    // 为正确客户端编码响应，或映射错误。
}
```

`send_wire(WireEnvelope)` 与 `send_packet(Vec<u8>)` 在加入在途槽位之前执行签名版本栅栏路由。泵已满时**在**邮箱准入**之前**拒绝新工作，并返回完整的原始信封或字节。`poll` 至多访问请求数量的条目；等待一个外部请求不会阻塞其他条目。同步结果以规范 Value 形式到达。异步结果从规范的 GuestAsyncV1 字节解码。错误会被标记为同步邮箱错误、原生启动失败、原生完成错误或规范解码失败。

泵拥有已启动会话直到终态完成；其 `Drop` 调用签名会话的尽力取消行为。宿主必须把 `poll` 作为其常规事件循环的一部分驱动，并提供带真实外部 I/O 截止时间的效果执行器。这是**仅源码**适配器，不是经验证的生产路由。

### 剩余的响应集成

`RouteCompletion` 保留请求 ID、方法 ID 与原始客户端 schema 版本，但尚不能自动编码 HTTP/WebSocket/TCP 回复、认证网络对端，或持久重放/对账外部副作用。传输适配器必须在向客户端确认之前单独管理这些。

## 规范响应包与可选的持久重放

`ucell-wire/src/response.rs` 现在为响应帧定义了独立的 `UCELRESP` 格式（不会被误解释为 `UCELWIRE` 请求）。版本化帧包含 Actor 类型 ID、处理器 ID、客户端 schema 版本、原始 128 位请求 ID、稳定的公开响应状态与规范结果 Value。SHA-256 用于发现意外损坏；它**不**认证客户端。

`ActorRoutePump::poll_frames(max_steps)` 把同步与异步完成转换为有界、经校验和验证的响应帧。私有宿主错误消息不会出现在通信线上。超过 1 MiB 帧边界的会被替换为一个保留原始请求身份的小型 `Internal` 响应。

每泵一个在途 `request_id` 集合会在邮箱准入之前拒绝意外的客户端重试，并在终态完成后释放该键。这个内存集合**不是**崩溃安全的防重放保护。

作为持久化选项，`DurableWireGate` 封装既有的 fsync 支撑的 `DurableInbox`；`DurableActorRoutePump` 把同一日志与有界宿主 Actor 路由集成起来。只有权威的成功完成及其 fsync 支撑的响应记录会被重放。未知的外部效果结果在独立提供方对账之前保持 `Uncertain`。详见 [持久化通信入口](../../基础设施实现/持久化归档/持久化通信入口.md)。

传输适配器仍必须认证客户端、识别其稳定 Actor、施加 ACL/速率限制、处理套接字部分写，并选择显式的投递与重试策略。本文不作任何端到端精确一次的网络上或数据库执行声明。
