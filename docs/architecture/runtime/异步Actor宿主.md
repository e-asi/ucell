# Actor 调度的无栈异步宿主（实验）

`ucell-async-host` 把受限的 `ucell-async-vm` 续延解释器接入真实的 M:N `ucell-runtime` 调度器与有界邮箱。

每个异步调用都拥有自己的 Actor 邮箱与 `ucell-coro::Frame`：

- `Begin` 执行到预算受限的让出、await、失败或完成。
- `Yield` 把 `Continue` 作为另一个轮次重新入队，而不是阻塞 worker。
- `Waiting` 排空其 await 效果发件箱，并以 `ReplyPort` 调用一个**非阻塞**提供方。内联回复只负责把事件入队。
- 请求 ID 不匹配的回复会被帧事件守卫忽略。
- `Timeout` 与 `Cancel` 终止执行。
- 终态结果通过外部接收者投递。
- 访客帧析构在其 CodeImage 守卫仍然存活时执行。
- 通过 `Weak` 自引用避免处理器/ActorRef 的所有权环。

提供方**不得**阻塞 Actor worker：必须把阻塞 I/O 或外部 RPC 交给独立的执行池。丢弃会话不会自动取消已经发布的外部副作用。

这是源码级的异步虚拟机集成，不是原生 GuestV1 续延 ABI，也不是编译器生成的 LLVM 状态机。未运行任何中间构建/测试。
