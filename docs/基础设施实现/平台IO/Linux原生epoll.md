# Linux 原生 epoll + CodeImage 就绪协议（源码里程碑）

工作分支：`feature/runtime-s0`。这是一个刻意做得很底层的、仅 Linux 的就绪引擎，
与既有的可移植 Mio EchoServer 相互独立。**尚未进行任何编译或执行。**

## 操作系统层管道

`ucell_net::linux_epoll::EpollReactor` 通过仅 Linux 的 libc 绑定，直接调用
`epoll_create1(EPOLL_CLOEXEC)`、`epoll_ctl` 与 `epoll_wait`。

每个已注册套接字由有界注册表中的一个 `Arc<TcpStream>` 持有。注册会消耗一个
`TcpStream`、把它设为非阻塞，并返回一个带代数标记的
`EpollToken {slot:u32,generation:u32}`。

内核收到的是一个同时携带 slot 与 generation 的打包 `u64`。这样，注销并回收槽位之后
迟到的 epoll 事件，绝不可能在旧代数下错误地指向一条新连接。打包的
`libc::epoll_event` user data 用非对齐读取出，而不是对一个 packed u64
构造非法引用。

每次注册都使用 `EPOLLONESHOT | EPOLLRDHUP`，并附加可读和/或可写关注。
这意味着在 Host 把套接字排空到 `EAGAIN` 并显式调用 `rearm` 之前，
该连接不会被第二次派发。读写系统调用仍然是普通的非阻塞系统调用；
**epoll 的就绪通知不等价于 IOCP 的内核 I/O 完成**。

## 原生 CodeImage 所有权

注册时可以传入一个 `RetainReason::NativeIo` 的 `ImagePin`。注册表会一直持有它，
直到 `unregister` 或 `shutdown`。事件到来时，`poll` 克隆一个重分类为 Callback 的 pin
放进 `EpollReady`。即便套接字随即被注销、或旧发布被 retire，
就绪事件所对应的原始 CodeImage 依然存活。

`EpollReady::dispatch` 在全局注册表互斥锁**之外**运行 Guest 事件映射器，
在 pin 有效期内销毁 panic 负载，并返回一个持有那份精确旧发布的 `PinnedResource<T>`。
仅 Linux 的 `epoll_actor::forward_ready` 把同一个已钉住资源转移进有界 Actor 邮箱；
邮箱拒绝时返回原始已钉住消息以便重试。

未钉住的套接字可以产生基本的 Host 就绪通知，但 Guest 原生回调需要已钉住的事件；
`dispatch` 会以 `NoNativePin` 拒绝裸 Host 事件。

## 真实 Linux 原生 TCP 读写与背压

`EpollReactor::socket(token)` 不再把裸 `Arc<TcpStream>` 泄漏给调用方。它返回
`EpollSocketLease`，后者持有对原始流的强引用**以及**（若已注册）其原始
`NativeIo ImagePin` 的独立克隆。它暴露 `read_nonblocking` 与 `write_nonblocking`
作为短内核系统调用。每次系统调用前后都持有一个每套接字共享的门（gate），
并贯穿 `EPOLL_CTL_DEL` / 撤销过程，因此注销无法与旧租约上的新系统调用竞争。
已退休的租约无法发起新 I/O，其旧 CodeImage 会一直保持钉住，直到该租约自身被丢弃。

`ucell_net::linux_stream::EpollWriteQueue` 引入一个有界、Host 管理的待写队列：

- 独立的全局、每套接字、单消息与每回合字节预算；队列拒绝非法的原生 pin，
  并在每次准入拒绝时原样返回**原始**字节与 pin。
- 保留部分写入偏移，直到所有字节写完，从而保持提交顺序。
  只有**已写出**的字节才退还精确预留的内存预算。队列**从不**把 `EAGAIN`
  当成本次完成。
- `cancel(token)` 与 `shutdown()` 在持锁时摘下待写项，
  并在**释放互斥锁之后**才丢弃它们的原生 `ImagePin`。
- `enqueue_and_rearm` 在接受一次有界写之后请求 `EPOLLOUT`。若 rearm 失败，
  `AdmittedButRearm` 明确表示队列**仍然**持有这些字节；不要重复提交两次。
- `flush_and_rearm` 排空实际的非阻塞系统调用预算，并在仍有字节时以 READ_WRITE
  重新设置 `EPOLLONESHOT`，否则设为 READ。

`EpollIoDriver` 执行有界短读到自有的 `Vec` 数据中，检查 `WouldBlock`、
`Interrupted`（有界重试）、EOF、每回合字节上限以及其它套接字错误。
它的 `service()` 处理一个 `EpollReady`，可选地执行一个有界写回合，然后重新 arm 令牌。
返回的 `EpollIoTurn` 仍通过其内部 `EpollReady` 持有旧的 `ImagePin`。
Host 可以调用 `EpollIoTurn::dispatch` 或 `epoll_actor::forward_io_turn`，
把全部数据、错误状态与已完成写计数作为**一个** `PinnedResource<Message>`
送进 Actor 的有界邮箱。

当前队列在有界非阻塞 flush 周围使用**一把 Host 级互斥锁**。作为早期源码所有权原型它
是正确的，但在大量繁忙套接字下可能出现争用。后续 P1 性能工作应当拆分每套接字队列状态、
使用每 poller 的亲和性，并在推广之前与既有的可移植 Mio 路径对比 CPU、p99 延迟和 QPS。

## 原生 accept4 与服务端准入循环

`ucell_net::linux_accept::EpollAcceptor` 管理一个专门的
`EPOLLIN | EPOLLONESHOT` 监听注册。每个被接受的 TCP 套接字都来自
`accept4(SOCK_NONBLOCK | SOCK_CLOEXEC)`，避免了多个 Host worker 同时 accept
时"先 accept 再 fcntl"的竞态。

它的用户态就绪队列容量固定，一次唤醒中 Host 循环最多接受 `max_per_turn` 个客户端。
如果队列满了，监听器就保持解除武装状态。认领一个套接字会在有空位时显式重新 arm 监听器，
从而施加硬背压，而不是无限积攒未被认领的连接。

`AcceptedSocket::attach` 把套接字所有权转移进 `EpollReactor::register_owned`，
并在准入出错时返回**同一条**已连接套接字。等反应器槽位空出后可以重试；
**不会**合成第二次 TCP accept。失败尝试所用的 Guest 原生 pin 必须在重试前重新获取。

`ucell_net::linux_server::LinuxServerPump` 把这个监听器、原生 epoll 反应器、
`EpollWriteQueue` 与 `EpollIoDriver` 集成为一个有界的 Host 侧 TCP 服务：

- `accept_one(timeout,pin)` 返回 Idle、Attached 或 Backpressured。
  后者保留原始已接受 TCP 流以便重试，之后才准入下一条连接。
- `poll_io(timeout)` 返回 `Vec<EpollIoTurn>`，内含自有接收字节与受保护的旧 CodeImage
  引用，适合用 `epoll_actor::forward_io_turn` 做 Actor 转发。
- `send(token,bytes,pin)` 准入有界写内存并重新 arm `EPOLLOUT`；
  `close(token)` 注销套接字并退还排队字节，原生 pin 的析构工作在锁外完成。
- `stop()` 把任何"已接受但未注册"的套接字退还给调用方。调用方必须负责统计或关闭
  这些套接字。这条路径**不会**静默丢弃已接受的流。

自主的多线程派发器、Actor 邮箱背压所需的生产级公平预算、TLS/HTTP2
以及动态后端选择仍不完整。这仍然只是一个仅源码的 Host 服务端原型，
**不是**应用默认的网络栈。

## 取消与关闭

对 epoll 而言，取消意味着注销 fd，并在没有 `Arc` 使用者时丢弃自有套接字。
与 Windows overlapped IOCP 不同，它**不需要**一个独立的、确定性的 GQCS 完成。
`EPOLL_CTL_DEL` 在 pin 与套接字析构之前执行，它们的 `Drop` 期间不持有注册表互斥锁。

`shutdown` 封闭注册、注销所有活跃套接字，并在释放锁之后才丢弃原生资源。
已发布的 `EpollReady`/Actor 消息会独立地继续保护镜像。

## 限制与剩余的生产工作

- 既有 Mio EchoServer/wire 栈**尚未**被替换；独立的 Linux accept4/epoll
  ServerPump 与写队列目前以显式可选加入的 Host 源码模块形式存在。
- Linux epoll 就绪使用 Host 侧非阻塞读写，而不是 io_uring 那种内核持有的提交缓冲区。
- 现在有了有界原生 epoll Host 流队列/读回合原型，但还不是完整的自主多线程 TCP 服务：
  没有原生 epoll accept 分发、没有持久化 Host 命令队列、没有每 poller 分片 flush、
  没有 TLS、没有系统调用批量埋点、没有经过验证的公平性、没有 HPACK 或 HTTP/2 后端。
- 本实现是**仅源码**。**未进行** Linux 目标编译器运行、epoll 集成执行、
  原生卸载压力测试、内存 sanitizer 或性能/延迟基准。
- 只有在确实需要其显式就绪语义时才应选用原生 epoll。
  Windows IOCP 与 Linux 就绪完成**绝不能**被压平成一份错误的"一刀切"取消契约。

源码级回归测试覆盖 loopback 可写/可读事件、`EPOLLONESHOT` 重新 arm、旧代数过滤、
注销之后的已钉住回调，以及套接字关闭后的 Actor 投递。
在当前源码优先阶段，这些测试**未运行**。
