# 两台内网主机的 TCP 配置

UCELRPC4 当前说明：两端一起更新。连接重建/双 credit/批量之后，已接可靠监视与双向链接，详见[监视](../../docs/architecture/network/可靠节点监视与远程Actor监视.md)和[链接](../../docs/architecture/network/远程链接与退出信号.md)。以下旧协议/待办以本条为准，双机命令尚未运行验收。

本页是后续集中调试用命令，本次没有执行服务或网络业务。主机 A 示例 IP 为 10.0.0.11，主机 B 为 10.0.0.12；两机提前设置相同的 UCELL_NODE_COOKIE，长度 16..512 字节。业务为 Cookie 认证的明文 TCP。

两机各自启动一个本机发现服务：

```powershell
ucell-noded --listen 0.0.0.0:45369 --allow-remote-queries
```

在 B 的另一个终端启动服务；A 在默认 30 秒建立等待内启动：

```powershell
ucell serve-node examples/remote-ref/service.cer --actor Counter --export counter --export-handler Add --export-handler Mirror --export-handler Merge --node beta@host-b --accept alpha@host-a --node-listen 0.0.0.0:0 --node-advertise 10.0.0.12:0 --discovery 127.0.0.1:45369 --peer-discovery 10.0.0.11:45369 --cookie-env UCELL_NODE_COOKIE --max-requests 3
```

在 A 的另一个终端调用：

```powershell
ucell run examples/remote-ref/client-lan.cer --node alpha@host-a --connect beta@host-b --node-listen 0.0.0.0:0 --node-advertise 10.0.0.11:0 --discovery 127.0.0.1:45369 --peer-discovery 10.0.0.12:45369 --cookie-env UCELL_NODE_COOKIE --json
```

端口 0 由系统选择真实节点端口，并填入各自主机的登记表。可改为固定端口，通告须指向部署方实际可达的节点端口。host-a/host-b 是节点名称，不会触发 DNS 解析，实际连接使用发现地址。

client-lan.cer 使用同一 Counter 契约，按 Add、Mirror、Merge 顺序发请求，Payload 包含 String/Vec/Map/Binary；预期最终返回 Ok(Some(["hello","actor","remote"]))，目前只是预期，不是实测结果。服务端日志标记 transport=tcp、encrypted=false，并显示实际监听/通告地址。

只编译和校验地址，不启动任何节点或发现服务：

```powershell
ucell-noded --listen 0.0.0.0:45369 --allow-remote-queries --check
ucell run examples/remote-ref/client-lan.cer --node alpha@host-a --connect beta@host-b --node-listen 0.0.0.0:0 --node-advertise 192.0.2.10:0 --peer-discovery 198.51.100.20:45369 --cookie-env UCELL_LAN_CHECK_ONLY_MISSING --check --json
ucell serve-node examples/remote-ref/service.cer --actor Counter --export counter --export-handler Add --node beta@host-b --accept alpha@host-a --node-listen 0.0.0.0:0 --node-advertise 198.51.100.20:0 --peer-discovery 192.0.2.10:45369 --cookie-env UCELL_LAN_CHECK_ONLY_MISSING --check
```

这组地址只作静态示例，不会被连接，Cookie 环境值也不会读取。IPv6 字面量使用 [地址]:端口；监听和通告不能混用 IPv4/IPv6。远程 names/lookup 可用 `ucell node names 10.0.0.12:45369` 和 `ucell node lookup 10.0.0.12:45369 beta@host-b`，本次没有执行这些查询。

后续已接 Ping/Pong、节点状态/事件、本机租约恢复、默认数据重连、请求/回复双 credit 与批量发送，使用 UCELRPC3；两端须一起更新。服务端在断线后保留状态等待重连，客户端必须重新 remote 查询，旧业务不重放。可用 --no-node-reconnect 禁用；还可设置 --node-credit-frames/--node-credit-bytes 和 --node-batch-messages/--node-batch-bytes。本页不表示长时间服务或双机验收已完成，见[当前实现与限制](../../docs/architecture/network/节点重连流控与批量发送.md)。
