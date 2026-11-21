# 节点和远程导出 Actor 监视

源码/静态检查示例。运行边界与通知字段见[说明](../../docs/architecture/network/可靠节点监视与远程Actor监视.md)。本批没有运行这些 CER 服务或双机验收；只做编译、静态与少量库级临时 loopback 检查。

- node.cer：监视 beta 当前连接，等待 1s；超时不取消订阅，示例随后显式取消。
- cancel.cer：零超时探测后取消，返回 bool。
- service.cer/client.cer：同一 Worker 契约。客户端先安装精确导出监视，再发送 Ping、领取业务回复并等待 DOWN。
- rejected：节点句柄不能用于远程 Actor DOWN、监视能力不能作为远程返回、保留类型不能伪造。

无网络副作用的检查：

```powershell
ucell run examples/remote-monitor/node.cer --node alpha@host-a --connect beta@host-b --cookie-env UCELL_MONITOR_CHECK_ONLY_UNSET --check --json
ucell run examples/remote-monitor/client.cer --node alpha@host-a --connect beta@host-b --cookie-env UCELL_MONITOR_CHECK_ONLY_UNSET --check --json
ucell serve-node examples/remote-monitor/service.cer --actor Worker --export worker --export-handler Ping --node beta@host-b --accept alpha@host-a --cookie-env UCELL_MONITOR_CHECK_ONLY_UNSET --check
```

--check 不读取 Cookie、创建 VM 或连接网络。ucellc 共用这些入口。

供后续集中调试的三个终端命令，本次没有执行：

```powershell
# 终端 1
ucell-noded --listen 127.0.0.1:45369
# 终端 2；仅处理一个 Ping，尝试发出 shutdown DOWN 后退出
ucell serve-node examples/remote-monitor/service.cer --actor Worker --export worker --export-handler Ping --node beta@host-b --accept alpha@host-a --local-dev --max-requests 1
# 终端 3
ucell run examples/remote-monitor/client.cer --node alpha@host-a --connect beta@host-b --local-dev --json
```

预期业务回复为 8，随后可能收到 actor_down/shutdown；若写回前连接丢失则收到 node_down，或在等待截止前未到达而返回 None。这些是预期，不是本批实测结果。重连不会迁移旧句柄；需要重新 remote 查询并建立监视。当前协议 UCELRPC4，两端必须一起更新，Cookie 模式仍为明文 TCP。
