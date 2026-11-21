# 持久化 Actor 异步副作用栅栏（原型）

`ucell-async-host` 现在提供 `spawn_durable_pinned`（源码）与
`spawn_durable_native_pinned`（签名原生 ABI），并显式接收稳定的、
带 fencing 的 `ActorKey` 与 `Arc<DurableInbox>`。

执行流程：
1. Actor 运行其续延，直到 `Step::Waiting`。
2. `Frame::checkpoint_waiting` 取得 await 之后精确的规范帧。
3. Inbox 以 fsync 写入 `Prepared(frame, release_id, request fingerprint)`。
4. Inbox 在**调用**外部副作用回调**之前**，先 fsync 写入 `IntentLogged`。
5. 副作用提供方通过自己的非阻塞执行器提交 I/O；`ReplyPort` 入队一条关联回复。
6. 在处理 `Reply` 调用 guest 续延之前，Actor 先 fsync 已提交的响应，
   然后才恢复到下一状态。
7. 重复出现的、已 `Committed` 的请求会重放已保存的响应。
8. 先前标记为 `IntentLogged` 的请求处于 `Uncertain`，**不会**被自动重跑：
   那个外部副作用可能发生了，也可能没有。

Host **不**从进程本地 `ActorId` 推断持久化身份。应用必须提供稳定的
owner/fencing 键。已完成响应是可重复的，但外部数据库提交与本地 Inbox 日志
**不是**原子的；要做到生产级精确一次，需要幂等的外部 API 或共享的数据库事务/对账。

日志大小、同步策略、CodeImage 常驻与操作系统细节仍需最终的崩溃/模糊/长稳验证。
**未做构建或测试。**
