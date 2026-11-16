# 带启动参数、连接移交和优雅停机的 .cer 服务

后续已补齐[操作级超时、Ref 多路等待与监督连接池](../supervised-pool/README.md)；本目录保留入站服务的停机排空场景。

在仓库根目录运行：

```powershell
cargo build -p ucell --locked --offline
target/debug/ucell.exe run-project examples/service-lifecycle app --allow-io --timeout-ms 600000 --grace-ms 5000 --json -- 127.0.0.1:4051 length
```

`--` 后都是应用字符串：监听地址、`length`/`line`、可选自动停机毫秒数（0 表示等待外部通知）。示例默认两名 Worker；参数只在启动时解析，不改写源文件或增加服务包装命令。端点仍要求数字 IP:port，DNS 客户端沿用[JSON 服务示例](../json-service/README.md)。

```powershell
# 使用行协议，3 秒后请求停机
target/debug/ucell.exe run-project examples/service-lifecycle app --allow-io --timeout-ms 30000 --grace-ms 5000 --json -- 127.0.0.1:4051 line 3000
```

请求/响应与原 JSON 累加服务相同。可选 `delay_ms`（最大 2000）用于观察在途业务排空，例如 `{"add":3,"delay_ms":1100,"echo":["你好",true]}`。

启动链路：Server 创建 listener，将控制权交给 Acceptor；Acceptor 接受 stream，再将控制权交给选定 Worker，确认后发送处理消息。控制者退出回收其资源，旧控制者退出不再关闭已移交资源；只允许当前控制者转移，并要求 socket 没有在途操作或待发布结果。

停机链路：Windows 的 Ctrl+C/Ctrl+Break 或 `std::process::request_shutdown()` 设置通知，main 的 `wait_shutdown()` 被唤醒；停止 accept、关闭 listener，让 Worker 中已经开始的完整请求完成及写回，再通过 `Done` 消息屏障排空队列并停止各 Actor。空闲或半包读取使用 `*_or_shutdown`，在停机时关闭 stream 并返回 None；普通写操作不因这条通知被截断。

`--grace-ms` 默认 5000，超时返回 `E_SHUTDOWN_TIMEOUT`，取消剩余调用并清理资源。已有总执行期限 `--timeout-ms` 仍有效；长期服务需显式设定适当期限。普通 `Service::shutdown` 和外部强制终止仍是直接关闭，示例通过 .cer 控制流完成排空，不承诺强制终止时有机会执行清理。当前系统信号桥仅接 Windows 控制台，Linux 信号/验收另行推进。

固定 Worker 的每个长连接占据一个 Actor 回合，连接会受现有 Actor/邮箱容量限制；这不是无限并发服务。数据库恢复、原生 Actor/async 后端和通用多路选择不包含在本批。

有限功能检查：

```powershell
node examples/service-lifecycle/smoke.cjs target/service-lifecycle-check
```

验证真实启动参数（空格、Unicode、选项形字符串、空字符串）、两种协议、半包关闭、跨停机完成响应、端口回收，以及宽限期超时退出。使用应用定时停机触发相同通知；没有发送真实控制台按键、性能采样或全量测试。
