# Windows IOCP 原生 TCP 全双工后端 —— 源码里程碑

工作分支：`feature/runtime-s0`。本设计描述新增的仅 Windows 的
`ucell_io::windows_iocp::IocpWriter` 与 `ucell_net::{IocpWriter, iocp_actor}` 接口面。

**验证状态：** 仅提交了源码。**未做** Windows 编译、网络集成执行、测试结果、
sanitizer、QPS 测量或生产级健壮性认证。

## 实际实现了什么

- 用 `CreateIoCompletionPort(INVALID_HANDLE_VALUE, NULL, 0, 0)`
  创建一个私有的 Windows I/O 完成端口。
- 把已连接的 `std::net::TcpStream` 套接字与这个端口关联。
  套接字身份单调递增；已注册套接字配额与在飞行配额彼此独立。
- `IocpWriter::send` 与 `IocpWriter::recv` 为每个 `WSASend` / `WSARecv` 请求
  分别创建**独立的**严格 `OperationTable` 令牌，以及一个堆上地址稳定的 `IoContext`。
  中性公开别名 `IocpTransport` 暴露同一份全双工实现。
- context 的首字段是 `UnsafeCell<OVERLAPPED>`；它还拥有一个地址稳定的 `WSABUF`、
  一个 `Arc<TcpStream>` 以及方向相关的字节。`WSASend` 持有不可变的
  `KernelBuffer`（`Arc<[u8]>`）；`WSARecv` 则拥有一个独占的、内核可写的
  `Box<[u8]>` 与一个常驻的 `UnsafeCell<u32>` 标志值。
  `OperationTable` 只记录接收容量，**不会**通过那个不可变发送缓冲 `Arc`
  去别名这块可变原生分配。
- `WSASend` 或 `WSARecv` 的**立即成功不是**最终完成，`WSA_IO_PENDING` 也不是。
  单一 IOCP 端口处理两个方向，且在它的最终 `GetQueuedCompletionStatus` 包被出队之前，
  不释放任何缓冲区或 CodeImage。
- 同步的确定性拒绝（非 Pending 的 WSASend 错误）会在提交锁下移除该 context，
  并且**只在释放该锁之后**才调用不安全的 `submission_rejected` 路径。
- `poll_kernel(timeout)` 使用 `GetQueuedCompletionStatus`。它校验那个精确的非空
  `OVERLAPPED` 指针、记录 `IoDirection` 与可选的已完成接收字节数，然后在
  与 cancel/stop 共用的驱动互斥锁下调用 `unsafe OperationTable::acknowledge_async`。
  **只有在最终确认之后**，它才释放原生 context。`IocpEvent` 是一个类型化完成，
  含 `token`、`direction`、`ConfirmedCompletion` 与 `received`。
  一次成功接收返回 `IoResult::Bytes(0)` 表示 TCP EOF。
- 当短缓冲区检查仍在进行时，`OperationTable` 会保留下确定性的最终通知。
  它的有界 ready FIFO 会把投递推迟到最后一个检查退出之后。
- `cancel(token)` 用 `CancelIoEx` 请求取消；它**不**释放任何内存，
  也**不**声称请求已被取消 —— 正常的写完成可能赢下这场竞争。
  `ERROR_NOT_FOUND` 不被当作权威完成。
- `stop()` 关闭准入、快照剩余操作，并对所有在飞行的 `OVERLAPPED` 请求请求取消。
  `drain_until(timeout)` 出队操作系统包，同时返回已钉住的完成能力与一个
  `drained` 状态。出队遇到操作系统错误时，`DrainFailure` 会携带该次排空期间
  已确认的**全部**结果，因此错误不能静默丢弃原生自有的业务响应。
- 丢弃一个未排空的 `IocpWriter` 属于异常的失败关闭路径：它有意泄漏剩余的
  堆上稳定操作系统 context（以及 `OperationTable` 持有的原生 CodeImage pin），
  而不是释放内核可能仍在触碰的内存。

## 正确的 Host 侧完成路由

一个或多个专门的 Host I/O 线程 —— **绝不是 Actor 调度器 worker** ——
调用 `poll_kernel`，然后排空 `try_take_ready`。为此提供了一个
Actor 兼容适配层：

`ucell_net::iocp_actor::try_forward_one`

它消费一个已确认的完成，在该完成 Callback 分类的镜像 pin 下执行一个原生 Guest
映射器，并**把 `PinnedResource<Message>` 本身作为邮箱值**提交。
因此镜像会在转换后的消息等待期间、在 Actor handler 内运行期间、
或执行 guest drop glue 期间持续驻留。

如果 Actor 邮箱满/已关闭/已停止，`ForwardError::Admission` 会保留整个原始
`PinnedResource<Message>` 及其镜像 pin。Host 可以用 `iocp_actor::retry_pinned`
重试原始消息；它**绝不可**重跑那个已经派发过的回调 —— 那可能造成重复副作用。

## 全双工接收、顺序与连接关闭

原生 recv **必须**调用 `begin_async_receive_pinned(capacity,pin)`，
而不是 `begin_async_pinned(vec![0;capacity],pin)`。这样避免复制整个接收缓冲区，
并确保没有任何 Rust 不可变 `Arc` 去别名内核的可写内存。
IOCP context 持有那个 `Box<[u8]>` 直到最终 GQCS 包，
然后按其观测到的字节数把自有缓冲区转成 `Vec<u8>`。

传输层对每个套接字强制**一个**在飞行发送和**一个**在飞行接收，
以避免多线程下相互竞争的 `WSASend`/`WSARecv` 打乱 TCP 字节流顺序。
**不同套接字**可以由同一个完成端口并发服务。

`unregister(id)` 关闭对该套接字的准入，但让已被接受的操作跑完。
`close_socket(id)` 额外对该套接字上所有在飞行的收发操作请求 `CancelIoEx`；
它从不把"取消请求成功"当作最终操作系统完成。
底层的套接字 `Arc` 持有者会存活到最终完成被出队为止。

`IocpEvent::dispatch` 把操作令牌、方向、完成状态与可选的已接收字节
传给 guest 映射器，同时维持旧 CodeImage 的 pin。产出的
`PinnedResource<Message>` 作为单个值进入 Actor 邮箱。
完成扇出与类型化接收负载**不得**被拆成未钉住的字段。

## 核心生命周期/加锁顺序

```text
Host 注册套接字
    |
    v
begin_async_pinned -> arm_async -> retain_kernel_buffer
    |                                     |
    |                           SendContext { OVERLAPPED, WSABUF,
    |                                        KernelBuffer, Arc<Socket> }
    v                                     |
WSASend（在飞行映射被锁住时执行） ----------+
    |  立即成功或 WSA_IO_PENDING
    |  绝不在此处完成
    v
GetQueuedCompletionStatus（在映射锁之外）
    |
    v
在互斥锁下移除已注册的 context
    |
    v
OperationTable::acknowledge_async（最终操作系统证明）
    |
    v
丢弃内核 context；必要时等待 BufferLease
    |
    v
OperationTable 的 ready FIFO -> ConfirmedCompletion{Callback ImagePin}
    |
    v
PinnedResource<ActorMessage> -> Actor 邮箱 -> Handler -> Drop
    |
    v
最后一个外部 pin 释放后，旧 CodeImage 变为可回收
```

关键约束：
- IOCP 映射锁把"发送 vs 内核早完成"、"取消 vs 移除"、"准入 vs 关闭"串行化。
  **不得**在持有 IOCP 映射互斥锁时运行 Guest handler/drop glue。
- `OVERLAPPED` 存放在 `UnsafeCell` 内部，
  **不**会在内核可能修改它时通过 Rust 共享引用暴露出去。
- Windows 套接字与底层 WSABUF 字节都在堆 context 中存活，直到最终出队。
- 完成回调被转换成**已钉住的邮箱消息**，而不是裸的原生自有对象。
- 在飞行计数由 `max_inflight` 约束；已注册套接字由 `max_sockets` 约束；
  请求字节由 `max_send_bytes` 约束（便利构造函数默认 1 MiB）。

## 仍然未完成

- 默认的 Mio EchoServer、wire RPC 客户端与读反应器**尚未**切到 IOCP。
  这是第一个具体的 Windows **全双工 TCP 收发**传输源码实现。
- Windows AcceptEx 监听器源码原型现在单独存在于 `windows_acceptex.rs`，
  自带完成端口、动态查找的 AcceptEx 入口、有界的预投/补充，
  并通过 `register_owned` 显式转移已接受套接字。
  参见 `基础设施实现/平台IO/Windows-AcceptEx监听器.md`。
  统一的单 IOCP accept/read/write 服务器（含自主 Host 调度、
  套接字复用/转移策略、TLS、整网络驱动集成与性能测量）仍不完整。
- 生产级回调/worker 取消、内核错误注入、HANDLE 耗尽、长时间长稳、
  混合完成顺序、性能调优与发布卸载都必须验证。
- 排空超时的 Host **必须**保住 IOCP writer 并在之后继续；失败关闭式泄漏仅供紧急使用。
- 精确的 Windows ABI、依赖开关与流行为，**只有**在真正的 Windows 目标构建并执行后
  才能验证。
- Linux 仍走 Mio 就绪通知；显式的 Linux io_uring 路径仍是待实现的里程碑。

## 源码回归夹具

仅 Windows 的测试源码覆盖：localhost 上的 WSASend、WSARecv、GQCS 投递、
最终完成后的 CodeImage pin 释放、含取消竞争的 stop/drain 成功路径、
有界套接字准入与发送负载大小、IOCP 完成到 Actor 邮箱的驻留，
以及邮箱溢出后重试原始已钉住原生消息。

这些测试已写出但**未执行**，符合当前源码优先开发阶段的要求。
