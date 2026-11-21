# 多套接字非阻塞 TCP 写反应器

`ucell-net::write_reactor` 用**一个** Mio 操作系统就绪通知轮询线程服务**多个**已注册的
TCP 套接字。它接受有界的跨线程命令，用一份共享的 `ucell-io::OperationTable`
做带代数标记的 `OpToken` 追踪，并在每个已排队或活跃的原生自有缓冲区上持有
`RetainReason::NativeIo` pin，直到收到确认的发送完成。

非阻塞 worker 负责处理短写（short write）、`WouldBlock`/`Interrupted`、已取消令牌、
对端错误、连接关闭与反应器关闭。`WriteReceipt` 返回最终 `IoResult` 与取消标志。
**已成功发送的部分字节依然可见**：取消绝不会假装这些字节已从网络上回滚。

调用方注册的是一个**已连接**的标准 `TcpStream`。Actor worker **必须**使用非阻塞的
submit/poll 路径，而不是同步套接字 connect 或 `WriteReceipt::wait`。这是一个基于
就绪通知、使用 Mio 的实现：Linux 上 Mio 通常走 epoll，Windows 上的就绪后端则取决于
具体实现。它**不是**自研的 IOCP overlapped API，也不是完整的 TCP/TLS/HTTP/2 Actor 网络栈。

这是原生 I/O 的开发里程碑，**不是**经过测试/基准验证的性能结论。
跨平台崩溃/取消/模糊/长稳测试仍待完成。**未做编译或运行时测试。**
