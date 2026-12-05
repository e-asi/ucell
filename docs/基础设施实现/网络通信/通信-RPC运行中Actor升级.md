# 源码端到端：TCP RPC 在 Actor 在线 V1→V2 迁移中存活

一个真实的本地 `WireClient` 连接到配置了 `bind_versioned_routed` 的 `ActorWireServer`，提交一个版本 1 的规范请求。目标 Actor 提交一次计数器更新，并向同一客户端 TCP 套接字返回类型化的 `CELRPLY1` 结果。

在该连接保持打开的同时，版本化 Actor 的状态 schema 以加法方式从 V1 迁移到 V2。同一个旧客户端用新的请求 ID 再提交一条 V1 通信消息。`WireRegistry` 在 Actor 状态迁移互斥锁下把其请求适配到实际的 V2 执行 schema。期望的计数器结果为 7，然后 14，且 V2 的新默认字段保留在 Actor 快照中。

回复回显的是客户端的 V1 通信 schema 版本，而不是 Actor 内部的 V2 状态版本。对示例中稳定的 i64 响应 Value 而言这是合法的；更丰富的响应类型在生产之前需要显式的响应 schema 适配器。

该验收测试**仅源码**，尚未编译或运行。
