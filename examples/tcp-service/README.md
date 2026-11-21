# 用 .cer 编写 TCP Actor 服务

服务监听、并发 accept、持续读写、共享业务状态和关闭都在 [main.cer](main.cer) 中完成，通过已有 `ucell run` 启动。

```powershell
cargo build -p ucell --locked --offline
.\target\debug\ucell.exe run examples/tcp-service/main.cer --allow-io --timeout-ms 86400000 --json
```

默认监听 127.0.0.1:4050，两个固定 Worker Actor 共享监听器，每个 Worker 持续接受并处理连接。Counter Actor 独立保存累计值。每个请求为一个无符号字节，返回累计值的 8 字节小端编码；一条连接可以反复发送请求。不引入自定义发布配置，也不需要 Rust 服务包装。

另一个终端可运行纯 .cer 客户端，发送数值 1，等待完整 8 字节回复并关闭连接：

```powershell
.\target\debug\ucell.exe run examples/tcp-service/client.cer --actor Client --handler Run --arg '"127.0.0.1:4050"' --allow-io --timeout-ms 5000 --json
```

客户端来自 [client.cer](client.cer)。JSON 中 Binary 使用 hex 编码；首次返回 `0100000000000000`。再次运行同一客户端会得到累计值 2。

可用 Server.Run 指定地址和每个 Worker 的连接数上限：

```powershell
.\target\debug\ucell.exe run examples/tcp-service/main.cer --actor Server --handler Run --arg '"127.0.0.1:4050"' --arg 1 --allow-io --timeout-ms 30000 --json
```

上例两个 Worker 各处理一条连接，客户端 EOF 后关闭该连接；两条连接都结束后停止 Worker、关闭监听器并返回 Counter 总和。参数 0 表示持续接受；整个执行仍受命令的 fuel、内存和绝对时间预算约束。Ctrl-C 结束命令后 OS 回收进程资源；应用级优雅停机接口仍待补齐。

有限功能检查使用随机回环端口，验证两个并发连接、同一连接多次请求、独立 Counter 累计和纯 .cer 客户端：

```powershell
node examples/tcp-service/smoke.cjs
```

脚本只运行少量功能调用并清理自建子进程，没有性能采样或全量测试。

当前示例保留最小二进制协议。后续已补文本转换、行/长度帧、JSON 与 DNS，可直接运行[JSON 服务示例](../json-service/README.md)。模块化 Actor 服务和更完整的监督/停机流程继续推进。[接口与资源语义](../../docs/architecture/services/持久TCP与cer服务.md)、[核心缺口与本批记录](../../docs/工程记录/cer服务核心能力与持久TCP-2026-11-15.md)。
