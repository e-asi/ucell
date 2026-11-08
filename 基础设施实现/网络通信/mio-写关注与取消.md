# 只写 Mio 套接字的就绪生命周期

共享 TCP 写反应器现在让空闲的只写套接字从 OS pollset 中注销。只在其队列变为非空时注册 `Interest::WRITABLE`，并在所有写完成或被取消后注销。这样避免了在水平触发的可写套接字上空转，或在无需发送时对未读入站数据空转。

新命令总会通过 Waker 通知 poll 线程。反应器处理 `Interrupted` 的 poll 调用时不会当作致命错误。零长度写路径会完成并释放其 `NativeIo` 钉子，而不发送字节。

`OpToken` 的 generation/取消完成仍由 `ucell-io` 拥有；被取消的部分写操作会报告实际发送的字节数。最终的 Windows/Linux 原生测试与高负载剖析仍待完成。
