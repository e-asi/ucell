# 远程 Actor / Ref 示例

当前 v4 补充：已接 [remote-monitor](../remote-monitor/README.md) 与 [remote-link](../remote-link/README.md)，两端使用 UCELRPC4。原同机/跨机命令保持，旧 v3 和“没有远程 monitor/link”的说明按这两批更新；完整 CER 服务/跨机验收仍待集中执行。

这是源码与静态检查示例，尚未执行网络验收。完整边界见[说明](../../docs/architecture/network/远程Actor与Ref请求.md)。

后续跨机配置已接入源码，见[两台内网主机命令](lan.md)与[client-lan.cer](client-lan.cer)。本页保留原同机命令；本批没有启动同机或跨机服务。

心跳/节点事件、发现租约恢复、远程回复 waker 后，已接默认自动重连、请求/回复独立 credit 与批量发送，协议升级为 UCELRPC3。两端需一起更新；断线保留 serve-node 根状态，但旧 RemoteRef 必须重新 remote 查询，旧请求不重放。[node-info.cer](node-info.cer)、[flow-info.cer](flow-info.cer) 和 [diagnostics.cer](diagnostics.cer) 可用带节点配置的 --check 检查，见[接口与边界](../../docs/architecture/network/节点重连流控与批量发送.md)。本批只运行少量库级临时 loopback 检查，没有运行这些 CER 服务或双机验收。

`service.cer` 声明 Counter，包含累计状态、String、Vec<String> 以及 String/Vec/Map/Binary 的 Payload 回传。`client.cer` 保留同一契约，使用 node_name/nodes、remote、remote_request 和原 receive；没有显式 await/async。客户端 main 的返回类型是 Result<Option<Vec<String>>,String>。

只编译：

```powershell
ucell run examples/remote-ref/client.cer --node alpha@127.0.0.1 --connect beta@127.0.0.1 --cookie-env UCELL_RPC_CHECK_ONLY_UNSET --check --json
ucell serve-node examples/remote-ref/service.cer --actor Counter --export counter --export-handler Add --export-handler Echo --export-handler Merge --export-handler Total --export-handler Mirror --node beta@127.0.0.1 --accept alpha@127.0.0.1 --cookie-env UCELL_RPC_CHECK_ONLY_UNSET --check
```

环境变量即使不存在也不会在 --check 中读取；这两条命令不启动运行时、发现进程或网络。

供后续集中调试的三个终端命令，本次没有执行：

```powershell
# 终端 1
ucell-noded --listen 127.0.0.1:45369
# 终端 2；等待下一个终端登记/连接，随后由心跳与滚动 credit 维护
ucell serve-node examples/remote-ref/service.cer --actor Counter --export counter --export-handler Add --export-handler Echo --export-handler Merge --export-handler Total --export-handler Mirror --node beta@127.0.0.1 --accept alpha@127.0.0.1 --local-dev --max-requests 3
# 终端 3
ucell run examples/remote-ref/client.cer --node alpha@127.0.0.1 --connect beta@127.0.0.1 --local-dev --json
```

预期调用顺序 Add、Mirror、Merge；最终业务返回 Ok(Some(["hello","actor","remote"]))，客户端 stdout 另含节点名。服务端 print/诊断只进入本地 NDJSON 报告。该结果目前只是预期，不是实测记录。receive 的 1000ms 只限制接收，迟到回复在整次请求存活期间保留，业务提交不因接收超时回滚。

`rejected/capability.cer` 在带节点配置的 run --check 下应返回 E_REMOTE_CAPABILITY；`rejected/export-capability.cer` 使用 serve-node --actor Leaky --export leaky --export-handler Leak --check 加节点配置也应拒绝。缺少 --node 的客户端应返回 E_NODE_DISABLED，身份策略混用和未知 Handler 在启动前拒绝。

Rust 编译示例 `cargo check -p ucell-eval --example remote_ref_check --locked` 展示 check-only embedding 及契约一致性检查；本轮已执行这个静态嵌入例：只编译和比较契约，不启动 VM/节点，并增加链接示例两端 Worker 契约一致性比较。精确类型目录要求双方一致，能力值暂不跨网络传输；没有 TLS、远程 monitor/link 或自动业务重放。自动重连可用 --no-node-reconnect 禁用，credit/batch 的参数和范围见[说明](../../docs/architecture/network/节点重连流控与批量发送.md)。
