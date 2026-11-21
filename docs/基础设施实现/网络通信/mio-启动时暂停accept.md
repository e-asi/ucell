# 启动即暂停的 TCP 监听器发布

`TcpReadReactor::bind_credit_controlled_paused` 会创建一个真实的 Mio TCP 监听器，但初始时从 Poll 中移除 READABLE 关注。在 `ReadHandle::start_accepting()` 被成功入队并执行之前，它无法接受入站套接字。

这使路由服务可以安全地两阶段启动：先构造其 ReadEvent Actor、绑定套接字、安装 WireIngress 与 RetryHandle，然后才启用接受。它消除了“外部连接在 Actor 路由仍为 None 时到达”的竞态。

StartAccepting 是幂等的。连接容量背压仍会临时注销监听器，直到有会话槽位释放。

尚未执行任何编译/测试/运行时验证。
