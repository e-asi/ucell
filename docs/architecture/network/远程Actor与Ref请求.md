# 远程 Actor 与 Ref 请求

远程监视/链接当前状态（2026-11-13）：当前外层 UCELRPC4，接[保留槽监视](可靠节点监视与远程Actor监视.md)、[双向 link/unlink/退出](远程链接与退出信号.md)及 resident 导出根绑定。以下“远程 monitor/link 未开放”是早期范围，当前以本增量为准；任意远程 PID/spawn/进程组仍待开发。

2026-11-13 源码增量。动态执行器首次把节点会话、类型化远程请求、常驻 Actor 和既有 Ref 回复邮箱连接起来。编译与静态检查通过，尚未启动节点或执行网络业务；既有集中验证不覆盖本增量。

## 源码接口

| 操作 | 类型及语义 |
|---|---|
| `node_name()` | 本节点名称 String；须显式配置节点 |
| `nodes()` | 当前仍打开的显式 RPC 对端，按名称排序；返回 Vec<String>，不是集群成员共识 |
| `remote(Worker,node,name)` | 查询已连接节点的导出名称；返回 Result<RemoteRef<Worker>,String> |
| `remote_request(target,Worker::Handler(args))` | 返回新通用 Ref，业务回复进入调用者既有 Ref 邮箱 |
| `receive reference of … after timeout_ms -> … end` | 从直接远程请求推导选择器，按与本地相同的 Ref 规则接收 |

这些操作可在普通函数和 Handler 中隐式挂起，包括在 `case` 分支内调用。无法追溯来源的 Ref 需要显式写 `receive reference, Worker::Handler of … after … end`。[Ref 与选择性接收](../../language/Ref与选择性接收.md)

RemoteRef 是独立、不可手工构造的名义能力。它携带当前本地服务的导入编号，真实地址保存在控制面；不能把它当 ActorRef 传给本地 request/call，也不能通过 CLI 常量或记录字段导入。导入表至多 4096 项，编号不复用，重复查询相同地址复用现有导入。

请求在本地先预留回复槽和额度，发布 Ref 给 VM 后才进行网络提交。连接关闭、地址失效、远程拒绝和业务失败通过关联 Ref 的 Err 返回；编译时类型错误仍直接拒绝。正常回复为 Ok(Some(value))；receive 超时为 Ok(None)，不会取消已提交的远程业务，迟到回复在整次调用尚存活时仍可按同一 Ref 接收。整次调用取消/截止则撤销本地等待与预留，不保证远端撤回或回滚。

## 类型与代际边界

请求及回复复用 ActorTypeContract 的规范 UCELWIRE/UCELRESP 编解码。外层包装保留完整 192 位 Ref，内部 wire request_id 使用 Ref 序号；两个层次同时校验，不能用内部序号替代完整关联身份。当前外层为 UCELRPC3，带独立请求/回复 credit，不自动兼容旧 v1/v2，见[节点重连与流控](节点重连流控与批量发送.md)。

双方核对 Actor 类型 ID、版本、完整目录 hash、Handler、参数与返回值的递归描述符。当前要求精确契约一致，包含 Actor 状态字段与 Handler 目录；不自动执行 additive adaptation。客户端可保留同一份声明，Handler 实现体不在类型目录中。示例的 Payload 包含 String、Vec<String>、Map<String,u64> 和 Binary。

跨边界只允许普通值。ActorRef、RemoteRef、MonitorRef、ChildRef、Ref 以及包含它们的容器/struct/enum 参数和返回值均拒绝；本批尚未建立可转移的远程能力/远程进程地址协议。关联 Ref 只由协议元数据携带。

导出地址独立分配且不复用，绑定 NodeId/incarnation、export slot/generation 和本次 connection_id。数据连接可自动重建，但名称或端口复用不会重定向旧 RemoteRef；需要重新 remote 查询，不重放请求，也不把 NodeDown 推导成远端 Actor 已退出。失效导入被回收，编号不复用。没有 exactly-once 或业务持久化保证。

## 常驻远程服务

`ucell/ucellc serve-node FILE --actor NAME --export NAME --export-handler HANDLER ...` 创建专用根服务，远程调用逐条处理。必须显式列出允许远程调用的 Handler，可用名称或稳定 ID；未知、重复、含能力的 Handler 在启动前拒绝。

导出表在启动读线程前安装，避免连接刚建立时 lookup 早于导出发布。接收线程只校验协议/准入并放入有界队列，不执行业务；服务控制循环验证完整消息与相关身份后，调用 Session::request_values，不拼接或执行外部源码。

每次网络调用分配新的共享 fuel、输出和服务截止，远程 TTL 从接收准入时起计，包含服务队列等待；过期项不进入 VM。服务实际执行截止取 TTL 与本地单请求配置的较小值。TTL 不是同步时钟的跨机绝对截止，不能保证调用者超时后远端一定停止。请求失败按原 ledger 清理，前一请求全部静止后才处理下一项，已提交状态/I/O 不回滚。

该入口不同时读取 CER-lines 业务请求，避免两个外部请求共享报告或预算。服务输出 ready/remote_request/closed 的 NDJSON 日志，业务 print 保留在服务端报告中，不拼入客户端 stdout。网络错误回复只携带固定状态，不泄漏运行时诊断；本地详细诊断留在服务器日志。回复背压只重试已编码结果，不重新执行 Handler；等待本地 socket 写回执后才因 --max-requests 退出。写入回执不证明对端已收到或消费。

当前 serve-node 固定服务一个显式对端，客户端可以是 run/eval --program 或本地 serve 的出站节点。后续已通过 attached_node/Session.attach_node 把服务端 Endpoint 接回 VM，Handler 可查询节点状态并使用已有远程请求；同时处理多个客户端、动态导出/撤销、远程 spawn/monitor/link/post 仍未开放。

## 节点启动与容量

共享 CLI 参数：`--node name@host`、`--connect peer@host` 或 `--accept peer@host`、`--discovery IP:PORT`、`--node-timeout-ms`。后续增量已加入 --node-listen/--node-advertise/--peer-discovery，Cookie 模式允许配置跨机 TCP，注册控制仍用默认 127.0.0.1:45369 或其他本机 loopback。见[跨机 TCP 与地址发现](节点跨机TCP与地址发现.md)，尚未执行网络验收。

身份策略必须显式二选一：`--local-dev`，或 `--cookie-env VARIABLE`。后一种仅在实际启动时读取 16..512 字节密钥，临时缓冲清零且错误不回显内容；Cookie 提供准入/完整性，不加密。可信内网采用 Cookie 明文 TCP，跨机监听/通告/对端发现已有源码，TLS/mTLS 为可选能力，不阻塞直连。LocalDev 继续限制 loopback，发现进程仍由操作者单独启动，本批没有自动启动任何 daemon。

启动线程复用 NodeManager 的注册租约和精确身份双向握手，仅对尚未登记的 PeerNotFound 进行有限发现重试，不重放握手/写入失败。setup_timeout 限制各次发现 I/O 与建立等待，尚不是覆盖所有启动 syscall 的统一绝对期限。NodeManager::handoff 将数据方向独占交给 PeerLease，后续 manager send/recv 拒绝该会话，manager 仍持有发现/关闭控制权；丢弃 lease 会关闭连接。

RPC Endpoint 每 peer 各一条专用读/写线程，跨 session 复用，VM worker 不阻塞 socket。已接 Ping/Pong、逐会话一次 Up/Down、NodeInfo、管理线程的租约恢复/数据重连与回复 waker。RPC 使用请求/回复独立滚动 credit、有界批量，原累计额度保留给单独 transport 使用。正式 Reactor 和长期/跨机验收待续，见[增量](节点重连流控与批量发送.md)。

RPC 单 body 上限 512 KiB；最多 128 个本地待完成项、64 个远程入站队列项，每 peer 本地写提交最多 128 槽，另保留 64 个回复队列槽；请求结果预留/写队列/入站 body 各有独立 8 MiB 额度。基础 Endpoint 接受 1..16 个已握手 lease；当前 CLI bootstrap 固定一个。每节点至多 128 个导出，每导出至多 128 个 Handler。VM Ref 回复邮箱继续遵守单条 1 MiB、组内 8 MiB 的更保守预留约束。这些是组件逻辑额度，不是进程 RSS 硬限制。

`--check` 只做源码与配置校验，不生成节点身份、不读取 cookie 环境值、不创建 VM/线程、不注册发现、不连接 socket。缺失节点授权返回 E_NODE_DISABLED，能力穿越返回 E_REMOTE_CAPABILITY。

## 检查与后续

示例与命令见[remote-ref](../../../examples/remote-ref/README.md)。本增量完成工作区 Cargo check、相关三个 crate 的全部目标编译、CLI 构建及正反向 --check；未运行测试、CER 业务、节点 daemon、RPC、服务或 Linux 验收。

心跳、连接重建、credit 和批量已有后续源码与少量定向库级验证，CER 服务/跨机验收仍待集中执行。接下来继续可靠节点监视、远程 monitor/link、可签名远程 spawn 和进程组，以及新类型状态/在途帧热更新。
