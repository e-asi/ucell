# 显式 Actor 停机与原生安全的邮箱清理

`ucell-runtime` 的 `ActorRef::close` 关闭一个类型化 Actor 地址，阻止后续 `try_send` 准入，并原子地摘除已排队消息。所有消息的 `Drop` 都在**释放**邮箱互斥锁之后运行，包括原生 CodeImage 钉子与回调捕获。已在执行的处理器允许执行完毕；不会尝试强制取消原生代码。`StopReason::ExplicitClose` 报告终态原因。并发的 close 调用是幂等的。

`ActorTask::terminate` 现在对正常的 `HandlerStopped` 与 `Panicked` 路径采用同一套无锁析构策略。这避免了被析构的原生资源重入 Actor 状态时导致停机死锁。

`ActorWireServer` 显式持有其内部 ReadEvent Actor 的引用。服务停机时先关闭该 Actor，再 join Mio 套接字读取器，最后 join 其重试 worker。`Drop` 调用同一套幂等停机流程。停机之后到达的任何入站 ReadEvent 都不得进入服务的内部 Actor 邮箱。

回归测试仅为源码，未执行。
