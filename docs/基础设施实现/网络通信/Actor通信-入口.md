# 配额门控的 Actor 通信入口

`ucell-net::wire_ingress` 连接三个既有组件：

1. `TcpReadReactor::bind_credit_controlled` 发射原始 TCP ReadEvent。
2. `WireDecoder` 重建并校验带长度前缀的 ucell-wire 包。
3. `WireIngress` 把规范 `WireEnvelope` 对象转发进目标 `ActorRef` 的有界邮箱，不做阻塞式接收，也不为每客户端开线程。

该适配器为每条 TCP 连接最多持有一个活动 `FrameDecoder`，外加一个可配置的有界 FIFO（存放完全解码的 WireEnvelope）。下游邮箱满时，它会把未发送的信封保留在队列**前端**，停止授予读配额，并返回 Backpressured。

当容量恢复时，消费者调用 `retry(id)`。只有 FIFO 为空之后，入口才授予下一个读配额。遇到非法数据或目标已关闭时，它关闭受影响的 TCP 会话。非法或部分解码的信封中的任何字节都不会到达 Actor。

这是已认证消息的**传输集成钩子**，不是认证本身。ucell-wire 的 SHA256 校验和用于发现意外损坏，但**不**认证网络对端。在承载不受信任流量之前，必须加上 TLS/QUIC、Actor 所有者纪元与防重放。

已编写一个真实的 TCP/Actor 演示测试，但**未执行**。
