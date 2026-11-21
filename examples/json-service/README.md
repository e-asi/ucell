# 纯 .cer JSON 长连接服务

示例把 UTF-8、JSON、可靠帧、域名解析、Actor 消息与状态串成完整请求链路，继续使用原 `ucell run`。

后续已拆出[五模块 Actor 服务](../json-service-project/README.md)，使用现有 `ucell run-project` 启动并复用同一组协议场景；本目录保留单文件和 DNS 客户端示例。

```powershell
cargo build -p ucell --locked --offline
.\target\debug\ucell.exe run examples/json-service/main.cer --allow-io --timeout-ms 86400000 --json
```

默认监听 127.0.0.1:4051。请求为 JSON 对象，例如 `{"add":2,"echo":["你好",true]}`；响应为 `{"echo":["你好",true],"total":2}`。Counter Actor 保留累计值及最后一份 Json 请求；两个 Worker 共享监听器，持续处理长连接。

默认帧为 **4 字节大端无符号长度 + UTF-8 JSON 字节**，长度不包含帧头。每次请求最多 4096 字节。解析/业务字段错误返回 JSON error 对象，后续请求仍可继续；帧超限或中途 EOF 会关闭对应连接。

另一个终端通过纯 .cer 客户端解析 localhost、尝试返回的 IPv4/IPv6 地址并发请求：

```powershell
.\target\debug\ucell.exe run examples/json-service/client.cer --actor Client --handler Run --arg '"localhost"' --arg 4051 --arg false --allow-io --timeout-ms 5000 --json
```

首次响应为 `{"echo":["你好",true],"total":1}`，直接作为 Json 值出现在 CLI JSON 结果中。

也可使用换行分隔 JSON；以下服务第三个参数 true 选择行帧，第二个参数 0 表示持续接受连接：

```powershell
.\target\debug\ucell.exe run examples/json-service/main.cer --actor Server --handler Run --arg '"127.0.0.1:4051"' --arg 0 --arg true --allow-io --timeout-ms 86400000 --json
```

客户端把最后一个参数改成 true。行帧只去掉 LF，CR 保留为负载，JSON 解析允许结尾 CR 空白；发送端拒绝负载中包含 LF，序列化后的 JSON 字符串换行会被正确转义。

有限自动场景：

```powershell
node examples/json-service/smoke.cjs
```

脚本使用临时回环端口和有限连接，两种协议分别验证拆包、粘包、空消息、错误 UTF-8/JSON 后恢复、大数精确回传、纯 .cer DNS 客户端以及 Actor 状态保留。最后清理自建进程，不采样性能或跑全量测试。

程序：[服务](main.cer)、[客户端](client.cer)。[接口与边界](../../docs/architecture/services/文本帧JSON与DNS.md)、[开发记录](../../docs/工程记录/文本帧JSON与DNS-2026-11-15.md)。
