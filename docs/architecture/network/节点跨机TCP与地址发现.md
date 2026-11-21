# 节点跨机 TCP 与地址发现

后续进度（2026-11-13）：[节点重连、credit 与批量发送](节点重连流控与批量发送.md) 已实现 UCELRPC3、请求/回复独立窗口、默认自动重连、原地 session 替换和多消息 gather batch；原累计会话额度仅保留在独立 transport。下文保留跨机配置初版的实现与验证记录，旧“待开发”以新增量为准；仍未完成双机与性能验收。

2026-11-13 源码增量，沿用可信内网的 Cookie 认证 + 明文 TCP。节点跨机配置、按主机发现、聚集写与服务端入站唤醒已接入源码；只做编译和静态检查，尚未执行双机连接、网络业务或性能验收。

## 地址与职责

| 参数 | 用途 |
|---|---|
| `--discovery IP:PORT` | 本机登记控制地址，默认 127.0.0.1:45369，保持 loopback |
| `--peer-discovery IP:PORT` | 查询对端主机的发现服务；省略时仍查询 --discovery |
| `--node-listen IP:PORT` | 节点业务监听，默认 127.0.0.1:0；Cookie 模式可绑定内网 IP 或通配地址 |
| `--node-advertise IP:PORT` | 向发现服务登记的具体可达地址；端口 0 自动替换为实际监听端口 |
| `--cookie-env VARIABLE` | 实际启动时读取共享 Cookie，不加密业务流量 |

监听 0.0.0.0 或 :: 时必须给出具体的通告 IP；不会把通配地址发给对端作为连接目标。具体 IP 监听且省略通告时，使用真实 bound endpoint。显式填写不同通告端口由部署方维护映射，本批不自动配置 NAT。

IPv4/IPv6 地址字面量均可配置，监听和通告使用相同地址族；不支持 scoped、link-local 和 IPv4-mapped IPv6，不做自动 DNS、接口枚举或多网卡选择。NodeName 的 host 只是精确名称的一部分，不会自动成为 socket 目的地址；远程源码的节点名须与启动配置一致。

## 每台主机一个发现服务

`ucell-noded --listen 0.0.0.0:45369 --allow-remote-queries` 显式允许可信内网 LOOKUP/LIST，注册连接仍只允许 loopback。网络模式可登记非回环的业务地址；默认模式维持原有回环限制。网络查询本身不使用 Cookie，返回元数据不构成节点认证，实际业务连接仍要完成双向 Cookie 握手。

本机节点通过 127.0.0.1 向自己的发现服务登记，持有 TCP 租约；对端通过 --peer-discovery 查询它。业务消息始终节点直接传输，发现进程不转发。

DiscoveryClient::with_timeout 保持本机控制客户端，新增 for_queries 接受远程地址并禁止注册。NodeManager::bind 保留原用法，新增 bind_with_peer_discovery 分离本机登记与对端查询。ucell node names/lookup 使用只读客户端，可查询显式指定的对端地址。

握手前再次查验对端身份、地址与注册 generation；节点重启或注册替换会使旧结果失效，不自动连接同名新实例。LocalDev 在拨号前拒绝发现表中的非回环地址。原 connection_id、NodeId/incarnation、导出代际和 Ref fencing 保持不变。

## 静态模式

`ucell-noded ... --check` 验证配置后直接返回，不绑定端口。run/serve-node 的 --check 校验新的地址配置、源码与导出白名单，不读取 Cookie、生成身份、登记发现、创建 VM 或连接网络。无通告的通配监听、通配通告、不同地址族、远程登记控制地址和 LocalDev 的非回环配置均提前拒绝。

serve-node 的 checked/ready 元数据增加 transport=tcp、encrypted=false、本机监听/通告、登记与对端发现地址。checked 中端口 0 是尚未绑定的配置；ready 中输出实际 bound/published 地址，不把静态检查当作可达性证明。

示例见[跨机命令](../../../examples/remote-ref/lan.md)与[client-lan.cer](../../../examples/remote-ref/client-lan.cer)。文档 IP 是示例，必须按部署环境修改。

## 本批发送路径优化

原每帧 transport header 与规范 Message 分两次 write，现使用 write_vectored 的两个缓冲区聚集写，不额外拼接整帧。短写时按实际字节数跨缓冲推进，Interrupted 继续，所有片段共用原绝对 deadline；任一 I/O 失败仍关闭双向会话，不重放业务。逐帧配额、HMAC、计数和 wire 字节格式保持原协议。

这是单帧聚集写，尚未合并多条消息。TCP_NODELAY 保持启用，不承诺一次调用只生成一个网络包，也不据此声称吞吐已提高。

RPC Endpoint 新增 receive_timeout，serve-node 控制线程等待有界入站队列，请求到达直接唤醒，空闲每 100ms 检查连接状态。移除服务端固定 5ms 入站扫描；VM 的远程回复与其他生命周期维护仍有周期扫描，尚未完成全链路事件驱动和 Reactor 数据面。

## 开发列表与边界

| 规划项 | 当前进度 |
|---|---|
| Cookie 明文 TCP、RemoteRef/Ref 回复、白名单服务 | 已有源码，待网络验收 |
| 跨机监听/通告、本机登记/对端查询 | 本批接入源码，IPv4/IPv6 静态通过 |
| 聚集写、服务端消息到达唤醒 | 本批接入源码，短写/故障与速度待集中验证 |
| 心跳、节点事件、重连退避 | 下一阶段，不能自动重放业务 |
| 有界多消息批量、Reactor/credit、完整回复唤醒 | 待开发 |
| 远程 monitor/link、签名 spawn/进程组 | 待开发 |
| 新类型状态/异步帧热更新、集中平台/性能验收 | 待开发与集中收口 |

当前仍固定一个显式对端，CLI 不自动接受任意集群节点。后续已接[心跳、关闭事件、本机租约恢复与回复唤醒](节点心跳事件与租约维护.md)，RPC bootstrap 的读截止随心跳配置调整；累计会话额度没有续期，数据连接重建仍待开发。setup timeout 尚不是所有启动 syscall 的统一绝对截止，TLS 为后续可选能力；不要据此宣称长期在线/完整分布式已验收。
