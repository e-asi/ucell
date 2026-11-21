# 直接 TCP 线路转发到可热升级 Actor

`VersionedActorRef::try_send_wire` 现在会在 `SendError::Full` / `Closed` / `RuntimeStopped`
中保留**原始的** `WireEnvelope`。早先的 `send_wire` 方法仍提供既有的 `CallError` API，
供那些被拒时不需要原始负载的调用方使用。

`WireIngress::new_versioned(handle, VersionedActorRef, WireRegistry, ...)`
把一条已完整解码的规范消息直接转发给可热升级 Actor。它使用新的非阻塞、
保留负载的准入方法；当邮箱已满时，这条**自有**消息原样回到有界 FIFO 中排队，
直到 `retry()` 才重试。中间不需要任何中转 Actor。

消息 schema 转换仍然只在目标 Actor 的回合开始时发生，且与状态迁移持有同一把状态锁。
这样就避免了在网络接收时刻、针对一个"猜出来的版本"去适配消息。

连接级 credit 会保留下游邮箱满期间网络套接字处于暂停状态。已补充"错误负载保留"
相关的源码级测试，**但尚未执行过**。
