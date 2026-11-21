# TCP Wire → VersionedActorRef 在线迁移场景

一个新的、仅源码的 `ucell-net` 回归测试构造了如下组合：
- 一个受 credit 门控的非阻塞 TCP accept/read 反应器；
- 针对 `WireEnvelope` 帧的有界流式解码器；
- `WireIngress::new_versioned` 转发进真实的 Actor 邮箱；
- 一个带规范计数器状态的 v1 Actor handler；
- 一个 v2 增量式 Actor 状态 schema（新增一个 enabled 标志），
  以及一份对 v1 消息保持向后兼容的 v2 消息目录。

同一条已连接的 TCP 客户端发送 v1 请求 #1，把 Actor 计数器推到 7，随后
Actor 被迁移到 v2，而连接保持打开。客户端再发 v1 请求 #2；Actor 的执行回合
在**同一把**迁移锁下把它适配成 v2，计数器到达 14，且新字段被保留。

两条消息的请求身份（request identity）不同，因此重放防护不会压制第二次更新。

这是作为源码存在的可执行验收场景，**不是**已验证的运行结果。它不能证明
带认证的传输、精确一次投递、分布式共识、DLL ABI 一致性或生产级吞吐。
