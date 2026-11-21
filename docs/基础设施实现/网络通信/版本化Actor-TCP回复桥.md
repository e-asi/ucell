# 非阻塞的可热升级 Actor TCP RPC 响应

`ActorWireServer::bind_versioned_routed` 把
`VersionedActorRef::try_send_wire_with_callback` 与既有的同套接字 `WireReplyPort`
集成起来。每条入站规范 `WireEnvelope` 都被直接准入版本化 Actor 的有界邮箱。
邮箱满时把原始信封退还给 `WireIngress` 做 FIFO 重试，同时 TCP 读 credit 继续扣住不放。

在派发时刻，`ucell-app` 会在**与热迁移相同的** actor 状态互斥锁下执行既有的
`WireRegistry` 适配，然后提交 handler 结果。派发后的回调要么通过原本绑定到该连接的
回复端口发出 `UCELRPLY Ok(result)`，要么发出 `GuestFailure(Null)`。
Actor 线程**从不**调用阻塞式 TCP 套接字写，也不等待完成通道。

响应头回显的是原始 wire Schema 版本，**不是**新的内部 Actor 状态版本。
后续需要用一个类型化响应适配器来转换各版本特有的响应 `Value`。
原生 CodeImage 生命周期、分布式 fencing 与 TLS 身份仍是各自独立的工作；
该回调有意在公开响应负载中隐去内部 Guest 错误细节。

仅源码特性，**未执行编译或测试**。
