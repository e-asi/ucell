# 可靠节点监视与远程 Actor 监视

2026-11-13 增量。在上一批重连、双 credit 和批量发送之后，接入保留通知槽、源码监视句柄、精确会话/导出地址监视及取消安全领取。本批完成必要编译、10 项静态与 9 项定向库级检查；未运行全量、CER 常驻服务、跨机/Linux 或性能验收。

## 源码接口

| 接口 | 结果及语义 |
|---|---|
| monitor_node(node:String) | NodeMonitorRef；监视已配置 peer 的当前这一次连接 |
| node_down(ref,timeout_ms:u64) | Option<NodeDown>；领取一次连接关闭通知，超时返回 None |
| demonitor_node(ref) | bool；取消本地订阅并丢弃未领取通知 |
| monitor_remote(target:RemoteRef<T>,T) | RemoteMonitorRef<T>；监视 target 对应的精确导出 Actor 地址 |
| remote_down(ref,T,timeout_ms:u64) | Option<RemoteActorDown>；领取地址退出、撤销或失联结果 |
| demonitor_remote(ref,T) | bool；取消本地监视并安排同会话 Unwatch 清理 |

操作隐式挂起，普通 fn/on 不必写 await。monitor_remote 等到对端 ACK 或明确的建立终态后，才向源码发布句柄；随后同一调用中的业务不会抢在监视安装之前执行。ACK 只表示该地址的监视已安装，不证明业务健康。建立超时或拒绝保留为 monitor_failed 通知，NodeDown 保持独立类别。

monitor_node 只接受当前已配置 peer，未知名称报错。已经关闭的 peer 立即锁存最近 session 的 DOWN；重新连接后，旧监视仍指向旧 connection_id，必须显式建立新监视。这是一轮连接的一次性订阅，不是持久跟随同名节点的成员流，也不复制 Erlang monitor_node(Node,Flag) 的布尔开关形式。

NodeMonitorRef 与 RemoteMonitorRef<T> 为独立名义能力，绑定运行时 domain、创建它的 Actor、目标类型和单调本地编号。不能与普通 Ref/MonitorRef/ActorRef/RemoteRef 混用，不能通过 CLI 常量或自建同名类型导入，也不能作为远程 Handler 参数/返回值，包括嵌套容器和记录。

每个句柄只允许一个 DOWN waiter。timeout_ms 范围 0..86400000，仍受调用共享预算与截止限制。None 仅表示这次等待超时，订阅继续有效；晚到事件可再次领取。使用通知的本地 arrived 时间作截止比较，轮询延迟不能让超时后到达的通知赢得旧等待。取消等待、编码失败、VM 交付背压均不消费通知，只有成功交付后的回执才提交领取。Actor 退出、未成功交付创建结果或显式 demonitor 会释放/清理订阅；活动 waiter 期间 demonitor 拒绝，先结束该等待。

## 通知内容与故障含义

NodeDown 字段：node:String、connection_id:u64、incarnation:u64、reason:String。reason 沿用 transport_lost、heartbeat_timeout、protocol_error、shutdown 等固定码。

RemoteActorDown 增加 actor_slot:u64、actor_generation:u64、address_kind:String、kind:String；保留 node、connection_id、incarnation 和 reason。监视导出地址标记 export，对端链接发起 Actor 标记 actor，不能混淆数字槽。

| kind | 含义 |
|---|---|
| actor_down | 对端明确报告该导出地址 normal/stopped/failed/shutdown，或该精确地址 noproc |
| export_down | 名字对应的导出被撤销，reason=unpublished，不据此推断其业务 Actor 死亡 |
| node_down | 当前连接已不可用；远端 Actor 可能仍在运行 |
| monitor_failed | 对端 rejected，或建立过程 monitor_timeout；不是 Actor 死亡证明 |

已有导出名被移除并重新发布时，新地址的 slot 不复用；旧监视不会转到新地址。连接替换同样不重放 Watch 或重新绑定。业务请求和回复也不会因 DOWN 自动重试。

当前 remote 只能导入显式导出的服务地址，因此本批远程监视覆盖这些导出 Actor；尚未建立任意远程进程 PID 或 remote spawn；后续已接[双向链接](远程链接与退出信号.md)。撤销导出与 Actor 生命周期分别报告。serve-node 在根 Actor 明确停止/失败或服务退出时，登记相应终态并最多等待 250ms 尝试写出已排队 DOWN，再关闭节点；这是本地写尝试，不保证故障网络下对端会先收到 Actor DOWN，仍可能只观察到 NodeDown。

## 独立可靠槽与协议

Endpoint 为每个成功本地订阅预留一个一次性 latch，与固定 128 条、允许溢出的诊断事件日志分开。日志被领取或溢出都不影响订阅。每个 Endpoint 最多 128 个本地订阅及 128 个对端登记，已锁存但未消费的通知继续占槽；满时拒绝新准入，不通过丢弃旧 DOWN 腾位。远程控制登记容量耗尽则关闭该精确会话，使本地保留槽得到 NodeDown，避免静默漏掉监视。

VM 每个 observer 最多 64 个句柄，本地表硬上限 1024，实际还受 Endpoint 128 槽约束。远程取消在需要时保留有界 Unwatch 清理项，直到本地写完或原连接关闭，不能为了立即复用容量而泄漏对端订阅。通知回执的 Drop 恢复领取；完整提交或取消才归还订阅槽。

RPC 包装升级 **UCELRPC4**，元数据 ucell-rpc-v4，新增 Watch/Watched/Unwatch/Down 控制种类。两端必须同时更新，不与 v1/v2/v3 自动互通。控制帧携带完整 192 位监视 Ref，校验连接代际、节点身份、Actor 地址和精确 schema。保留 Cookie hello v2 与 UCELWIRE/UCELRESP 业务格式。

监视控制不占请求/回复 data credit，也不执行 Actor；每个写线程每轮最多处理四条监视控制，再给心跳响应和业务队列机会。控制状态只保存在有界登记表，未写完的通知不会因为普通写队列满而消失。远程 ACK/DOWN、连接关闭与建立超时唤醒现有 VM 控制面，不创建额外监视线程。

## 关闭与验证范围

检查发现，对端完全静默时 Windows 复制 socket 的长 recv 可能未被 shutdown 立即打断。数据读取现以最多 100ms 的内核等待检查 open 标志；短超时只继续同一个帧读取，已经收到的前缀/正文位置和整个帧的绝对 deadline 均保留。hello 仍沿用原截止。本批未将阻塞收发替换为正式 Reactor。

新增四项监视库级检查，覆盖 128 个保留槽、日志溢出后通知仍可领取、领取取消/提交、精确导出撤销/noproc/Unwatch、无 data credit 时控制前进、旧 session 通知隔离及静默对端建立失败/及时关闭。另新增分段读取跨 100ms 超时保留字节的检查；相关四项重连/双窗口用例一并通过，共 9 项定向检查。静默对端关闭由原来约 30s 降至定向检查中的 1s 以内，不代表生产延迟或性能基准。

源码与拒绝示例见 [remote-monitor](../../../examples/remote-monitor/README.md)。后续 link/unlink 与退出传播已接入，继续签名 spawn/进程组；正式 Reactor、新类型热更新与集中验收仍在 1.0 清单中。
