# Actor 通信 TCP 入口的安全默认值

`ActorWireServer` 默认只绑定显式的回环地址。若未设置 `InboundLimits.allow_unauthenticated_remote` 就尝试绑定 `0.0.0.0`、`::`、局域网接口或公网接口，会在创建监听套接字之前产生 PermissionDenied。

ucell-wire v1 包含一个无密钥的 SHA256 校验和。它可发现意外位损坏，但**不**认证对端，也不能防御消息伪造、监听或主动中间人。在实现 TLS 或双向认证传输之前，远程明文绑定必须是一个刻意、可见的不安全选择。

`InboundLimits` 现在暴露独立的待处理帧数量、每连接确切字节与聚合排队字节上限。`ActorWireServer` 会在打开监听器门禁**之前**把这些安装进 `WireIngress`，而不是使用不可配置的隐藏默认值。

仍需要为不完整解码帧设置单独的全局预算；本补丁只约束已解码的待处理消息。尚未执行任何构建、集成或安全测试。
