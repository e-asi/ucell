# 暂行的原生异步访客扩展 v1.0

同步 GuestV1 表及其版本保持不变。一个可选的、**独立导出**的符号 `ucell_guest_async_v1` 提供 GuestAsyncV1。

GuestAsyncV1 携带 magic `UCELASYN`、ABI 主/次版本 1.0、schema 版本、Actor 类型身份（两个 u64）、context 与一个 resume 回调。

resume 回调接收：

- `ActorHandle`（进程内槽位与 generation）；
- 上一次序列化的规范帧字节（**绝不**是访客指针）；
- 带关联 ID 与可选载荷的、带标签的 `NativeAsyncEvent`；
- 用于**下一**帧、效果请求与结果的可变输出字节缓冲；
- 一个 `NativeAsyncOutcome`，包含 Yield/Waiting/Complete/Failed 与关联信息。

原生状态值使用 `GuestStatus::Ok`、`Invalid`、`BufferTooSmall` 与 `Failed`。输出尺寸受上界限制。访客可以返回 `BufferTooSmall` 并给出所需长度；该返回必须具有确定性且不含不可逆外部副作用，因为宿主可能用**原始不可变**帧重新调用。

效果只是描述。宿主必须先提交下一帧快照，然后才能派发效果请求。这样在重设缓冲尺寸时不会重放外部 I/O。原生代码**绝不**能保留宿主缓冲指针；取消是帧级终态事件，不是立即的 OS 取消。

装载器在**不**改变同步库的前提下校验这个独立可选表。混合版本的挂起原生帧需要 CodeImage 钉子，并会一直留在其原始映像上直到终态完成；活动原生续延的迁移仍是未来的 RFC。

该 ABI 是实验性的，不是冻结的跨编译器 C 标准。未运行任何中间构建/测试。
