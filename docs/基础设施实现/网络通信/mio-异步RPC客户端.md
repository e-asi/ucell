# Mio 非阻塞 Actor Wire TCP 客户端（源码原型）

`WireClient::connect` 在 Host 的控制线程上建立一条出站 Mio TCP 连接，
带有有界的连接截止时间，并默认采用**仅 loopback** 的明文策略。整个客户端生命周期里
都由**一个** worker 独占该套接字；不会为每个请求创建线程。

`ClientHandle::call(WireEnvelope, timeout)` 向 `WireCallBook` 注册一个请求、
分配永不复用的关联 ID、编码规范请求、在入队**之前**预留有界出站字节，
然后立即返回 `CallReceipt`。Actor 调用方**不得**在回执上阻塞；Host 侧任务
可以 await 或轮询它。

worker 驱动 FIFO 非阻塞写，`ReplyDecoder` 在同一条连接上接收响应。它会把请求 ID、
Actor 类型与 Schema 版本与挂起的 `CallBook` 交叉核对。已过期的回复被忽略，
身份不匹配则以失败关闭，格式非法的响应直接终止连接。在 TCP 终止性失败或关闭时，
所有未完成的回执都以 `Closed` 完成。挂起写的内存在完成、拒绝或 worker 退出时退还。

一个仅源码的 loopback 测试通过 `ActorWireServer` 在同一 TCP 会话上流水化两个调用，
并校验请求关联关系。这仍然是明文 + Mio 就绪通知；带认证的 TLS 与原生
Windows IOCP **尚未**实现。**未执行测试。**
