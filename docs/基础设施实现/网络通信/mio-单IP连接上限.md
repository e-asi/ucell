# 每源 IP 的 TCP 准入上限

`TcpReadReactor` 现在提供 `bind_credit_controlled_paused_with_peer_limit(max_connections, max_connections_per_ip, ...)`。宿主维护一份源 IP 到已准入活动套接字数的映射。超出配额的套接字会被立即关闭，不产生具有误导性的 Actor Accepted 事件，也不占用会话槽位。

每条关闭路径都会递减相应源 IP 计数，并移除计数为零的条目。`ActorWireServer` 的默认设置是每个源 IP 64 条并发连接，此外还有总体 1024 会话上限。这些都在 `InboundLimits` 中可配置。

源 IP 配额是尽力而为的保护，不是已认证身份：NAT、代理与 IPv6 地址轮换都会改变公平性。监听器目前会持续接受直到 WouldBlock 或全局会话上限；恶意的连接洪泛仍需有界的接受轮次预算与操作系统前门限流。

该实现与测试均为仅源码，未编译或运行。
