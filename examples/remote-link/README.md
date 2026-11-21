# 远程双向链接

实现与边界见[说明](../../docs/architecture/network/远程链接与退出信号.md)。本页 CER 业务命令供集中调试，本批没有运行。

controller.cer 的 Controller 开启 trap_exit，Connect 保存 RemoteRef 并建链，Poll 等信号，Unlink 取消，Probe 串联链接、Ping 和退出等待；Crash(0) 供后续异常传播调试。

静态检查，不启动网络或读取 Cookie：

```powershell
ucell serve examples/remote-link/controller.cer --actor Controller --node alpha@host-a --connect beta@host-b --cookie-env UCELL_LINK_CHECK_ONLY_UNSET --check --request 'Connect("beta@host-b")' --request 'Poll(0)' --request 'Unlink()' --request 'Probe("beta@host-b")' --request 'Crash(1)'
```

三个终端的后续调试命令：

```powershell
# 终端 1
ucell-noded --listen 127.0.0.1:45369
# 终端 2
ucell serve-node examples/remote-link/target.cer --actor Worker --export worker --export-handler Ping --node beta@host-b --accept alpha@host-a --local-dev --max-requests 1
# 终端 3；启动后输入下一行
ucell serve examples/remote-link/controller.cer --actor Controller --node alpha@host-a --connect beta@host-b --local-dev
Probe("beta@host-b")
```

预期 Ping 回复为 8，随后 trap 到 shutdown 或 node_down；在截止前未到达则为 None。这些 CER 结果本批尚未实测。重连不自动迁移链接，须重新查找并连接。

rejected/local-ref.cer 与 monitor-ref.cer 静态拒绝错误能力。wrong-owner.cer 是运行时归属检查：静态类型可通过，Controller 不能以 Worker 身份领取远程退出信号。

当前协议 UCELRPC5，两端需同时更新；Cookie 模式继续明文 TCP。
