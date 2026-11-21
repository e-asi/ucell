# 节点共享 Reactor 与缓冲区移交

后续[多节点吞吐优化](多节点吞吐优化.md)已把多 peer 改为 1..4 个稳定 Reactor 分片、聚集读取和控制写合并，Incoming 槽按广告帧数配套；收/发预算仍为每 Endpoint 各 32MiB。下文记录最初单 owner 增量，当前实现和实测以该说明及性能记录为准。

2026-11-13 增量。RPC 数据面默认交给共享 Mio Reactor；协议仍为 UCELRPC5，Cookie/HMAC 明文 TCP、信用额度流控、完整 Ref 和连接代际规则不变。

## 实现范围

每个 Endpoint 只有一个 socket owner，负责最多 16 个已完成握手的 peer 的非阻塞收发。原来每 peer 的阻塞读线程删除；每 peer 的逻辑发送线程暂时保留，负责 FIFO、独立请求/回复额度、心跳/监视控制、批量选择和回执，交出缓冲区后等待 Reactor 写结果。

因此 peer 数为 N 时，数据面的线程从 2N 变为 N+1；单 peer 仍为两个线程。发现、接入/握手/重连管理和 VM 线程不计在此公式内，也未被本批合并。没有直接接管已有自定义 IOCP/epoll 原型，当前使用 Mio 的平台后端；Linux 尚未做本批验收。

Reactor 不运行 CER Handler，只做帧协议处理和宿主完成唤醒。嵌入方 completion waker 应当快速、非阻塞；阻塞宿主回调会拖延这个端点。

## 独占交接与连接替换

- 握手仍在管理线程完成；交出前数据方向没有成功帧，检查方向占用和独占 RPC 额度模式。既有独立 blocking transport API 保留。
- 交接后设置 socket 为非阻塞；原阻塞 receive 拒绝操作，发送 API 通过 Reactor relay，不能另开读线程消费同一连接。
- 新 lease 的 Add 命令先入队，再发布到 peer 状态。发送命令携带原 peer/connection_id，不能跨 session 使用新的 socket。
- 每次注册分配新的 Mio token，永不循环复用；新连接替换旧注册，旧排队写及部分帧清理按原连接收尾。旧 token/关闭事件不影响新连接。
- 关闭直接 Wake Poll，停止准入，解除所有排队/在途写的等待并释放缓冲区；不依赖空闲 socket 的读超时来退出。

## 非阻塞推进与边界

每个就绪 peer 每轮读、写各最多 64KiB / 32 次 syscall。达到轮次预算的工作留在 dirty 队列，下一轮继续；避免 edge-triggered 就绪只通知一次时遗漏剩余数据。WouldBlock 不忙等；无待写数据时取消 WRITABLE interest，避免空闲可写唤醒。

写入使用 prefix/header 与原 payload 的 IoSlice 聚集列表，短写跨 slice、跨帧推进。一个批次共用原始写入绝对截止，进度不会延长期限。完成前缀逐帧产生回执；失败时分开报告完整写入、下一帧部分写入、尚未写入的后缀，不重放业务，也不把本地写完当成对端执行确认。

读取先收固定长度前缀，再检查协商长度和预算，最后收 envelope/Message。第一段实际数据开始后使用整个帧的固定期限，部分进度不重置；空闲连接的存活由原 RPC 心跳负责。身份、session envelope、帧 HMAC/校验和及路由仍验证，成功帧才计入统计。即使同轮随后读到 EOF，也保留已经验证的完整帧事件。

命令队列 64 槽，收、发缓冲区分别最多 32MiB；原 RPC 8MiB 字节预算、有界消息队列、双 credit 与接收 custody 继续生效。达到容量时返回背压或关闭不满足接收边界的连接，不进行无界缓存。没有新增业务自动重试。

## 减少复制

RPC 逻辑发送线程把 Message payload 的所有权移交给 Reactor；只构造小的 envelope/Message header，HMAC 直接读取原 payload，取消原来完整编码 Message 时的一次 payload 拷贝。批次中各业务缓冲区仍独立，不拼成大连续块。

接收端在原 frame allocation 上验签，再原地移去 envelope/header，把该 allocation 交给 Message.payload；减少一次独立 payload 分配。移去头部仍有原地移动，RPC 内层解码、类型编解码及集合仍有复制，不能称为全链路零拷贝。

普通阻塞 transport 的 encode/decode 保持 wire 兼容。decode 改为验证后再分配 payload，损坏帧不先复制业务体。

## 诊断与验证

Rust `rpc::Handle.reactor_stats()` 提供 active、polls、read_calls、write_calls、send_bytes、receive_bytes；计数为观察快照，字节表示 Reactor 正持有的缓冲区预算，不是全部进程内存。

serve-node checked/ready 元数据新增：

```json
{"io":{"backend":"mio","socketOwners":1,"producerMode":"per-peer","stats":null}}
```

`--check` 的 stats 为 null，不启动 Reactor、VM 或网络；运行时 ready 包含统计快照。协议不变，无须因本批传输内部改动升级 wire 版本。

相关编译和两个 CLI 构建通过；4 项新定向检查覆盖部分帧不阻塞其他 peer/绝对截止、完整前缀失败分类、关闭解锁与缓冲区归还、MAC/校验和兼容及接收 allocation 复用。10 项既有 RPC 流控/重连/监视/链接和 3 项签名创建/CER 调用也定向通过，共 17 项；13 项 CLI 静态检查通过。

未跑全量、Clippy、CER 多进程常驻服务、跨机/Linux、压力和性能基准，没有测量或宣称吞吐/延迟提升。后续继续合并逻辑生产/维护控制面、内层编解码与集合复制、新类型状态及在途异步帧热更新。
