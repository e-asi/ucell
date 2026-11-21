# Windows AcceptEx 监听器与全双工 IOCP 交接

状态：**仅源码实现**，开发分支 `feature/runtime-s0`。按用户指示，编译、Windows API
实际执行、模糊测试、压力测试与基准测试均推迟。

## 原生监听器

`ucell_io::windows_acceptex::IocpAcceptor` 独占一个完成端口和一个监听用 `TcpListener`。
它通过 `WSAIoctl(SIO_GET_EXTENSION_FUNCTION_POINTER, WSAID_ACCEPTEX)` 取得提供方的
AcceptEx 函数指针，而不是假定 AcceptEx 是一个静态导出的普通 WinSock 调用。

`post()` 用 `WSASocketW` 创建一个新的未绑定 overlapped 套接字、一个堆上地址稳定的
`AcceptContext`（首字段为 `UnsafeCell<OVERLAPPED>`），以及一块独占的地址缓冲区 ——
内含两段 `sockaddr_storage`，另有 16 字节余量。它以 `dwReceiveDataLength = 0`
调用 AcceptEx，因此连接不必等待对端首包数据就可以交给传输层。

监听器在**内核未完成请求**与**已就绪但未被认领的连接**这两者上施加同一个配额。
完成发布与准入配额检查共用一把互斥锁。专门的 Host 监听线程在认领套接字后可以调用
`replenish(target_posted)`，把待处理的 AcceptEx 积压补回目标值，但**永不**突破
"posted + ready" 的全局容量。AcceptEx 立即成功或返回 `WSA_IO_PENDING`
**都仍不算**最终完成；只有收到一个 `GetQueuedCompletionStatus` 包，才授权释放
原生 `OVERLAPPED` 地址缓冲区。

在最终包成功后，Host 用监听套接字句柄调用 `SO_UPDATE_ACCEPT_CONTEXT`。
结果是 `AcceptOutcome { token, result: io::Result<AcceptedConnection> }`。
一次失败的完成仍然是一个显式事件，而不是"少了一个条目"。

## 交接与 Actor 路由

`AcceptedConnection::attach_to(&IocpWriter)` 把连接**恰好一次**地交给全双工收发
IOCP 引擎的独立端口。`IocpWriter::register_owned` 在遇到 stopped/容量/
`CreateIoCompletionPort` 错误时返回**原始** `TcpStream`，以便 Host 能重试，
而不用重新 accept、也不会丢掉这条 TCP 连接。

`ucell_net::iocp_accept::try_forward_accepted` 可选地完成这次交接，
并用一个 `RetainReason::Callback` 的 `ImagePin` 把通知转成 Actor 消息。
映射器以及任何 panic 负载都会在原始 CodeImage 仍然存活时被销毁。
映射成功时产出 `PinnedResource<Message>`，它就是实际进入有界 Actor 邮箱的条目；
邮箱拒绝时把同一个已钉住消息退回给 Host。guest 映射器失败则关闭已附接的套接字。

第一个注册的原生套接字归 Host 所有；只有当显式镜像 pin 被附上时，Guest 所有权才开始。
这样可避免 AcceptEx 回调引入未被追踪的原生函数指针。

## 有界原生服务端准入泵

`ucell_net::iocp_server::IocpServerPump` 现在把 `IocpAcceptor` 与 `IocpWriter`
组合在一个 Host 侧 API 之下，同时保持各自独立的原生 IOCP 端口：

- `bind(address,max_pending_accepts,max_connections,max_operations,
  max_send_bytes,max_receive_bytes)` 创建两个引擎，并初始预投
  `min(max_pending_accepts,max_connections)` 个 AcceptEx 请求。
- `poll_once(timeout)` 由专门的 Host 监听线程执行。它会补充有界的 AcceptEx 积压、
  接收一个最终 accept 包，并调用无损的 `AcceptedConnection::attach_to` 完成传输层交接。
- `PumpEvent::Attached` 同时带 `AcceptToken` 与 `SocketId`，便于做类型化 Actor 通知；
  当 Host 需要显式的"版本钉住 Actor 邮箱交接"时，可以改用
  `iocp_accept::try_forward_accepted`。
- 传输层已满或已停止时，`PumpEvent::Backpressured` 会把**原始的**已连接 TCP 套接字
  留在一个专门的有界阻塞位上。`poll_once` 会先重试该套接字，再去接受更多客户端。
  `take_blocked` 允许监督者接管该套接字并施加自己的过载策略。
- `stop()` 在两个引擎里请求取消；在各自的最终操作系统完成包被 `drain_until`
  收集到之前，两者都**不**声明为已排空。

这个有界泵是第一个原生 TCP 服务端准入循环，但它仍然只是源码，
**尚未**接成默认的 `EchoServer`。Host 必须在连接容量持续受压时安排公平的重试/退避，
并且必须在另一个 Host worker 上驱动全双工 IOCP 的 `poll_kernel` 循环；
从 Actor 调度器里对 `Backpressured` 事件忙等是**明令禁止**的。

## 取消与关闭

`IocpAcceptor::cancel(AcceptToken)` 与 `stop()` 只通过 `CancelIoEx` 请求取消。
未完成的原生请求、已接受的套接字句柄与监听器都会存活，直到最终 IOCP 确认。
Host 可以调用 `drain_until(timeout)`，它会拿到所有已接受结果以及一个显式的
`drained` 标志。发生操作系统错误时，`AcceptDrainFailure` 会保留所有已收到的结果。

丢弃一个未排空的 acceptor 时，**有意**只泄漏在内核中飞行的上下文
（包括一个 listener `Arc`），而不去释放内核可能仍在使用的原生内存。
这个兜底路径**不是**正常清理流程；服务在释放持有者之前**必须**排空完成事件。

## 明确的限制

- acceptor 的 IOCP 端口与 `IocpWriter` 分开。这保住了套接字交接的所有权，
  但还不是统一单端口、多方向的服务器引擎。
- 投递由 Host 驱动且有界。自主积压补充循环与集成的多 Actor 准入调度器
  仍是后续里程碑。
- AcceptEx 使用零长度初始接收，以避免把连接扣住等首包；所有普通 TCP 负载
  都在注册之后走 `WSARecv`。
- 尚无 TLS、HTTP、HTTP/2、自动 accept 分发、Linux 对等实现、提供方故障注入、
  无泄漏中止证明或生产级吞吐数据。
- 源码中的测试**有意不予执行**。

### 已核对的 ABI 契约来源

- Microsoft Learn：AcceptEx（运行时 WSAIoctl 查找、缓冲区余量、
  pending 与 completed 的区别、SO_UPDATE_ACCEPT_CONTEXT）。
- windows-sys 0.61.x 中 WSAIoctl、WSASocketW 与 setsockopt 的参数类型绑定。
