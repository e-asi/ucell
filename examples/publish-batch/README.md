# 通过 ucell 命令批次热发布

以下命令在仓库根目录执行。示例使用公开固定测试签名密钥，只用于本机功能演示；真实服务使用自己的签名与信任配置。

先构建命令并生成一次性示例包：

```powershell
cargo build -p ucell -p ucell-noded --locked --offline
cargo run -p ucell-eval --example publish_command_fixture --locked --offline -- examples/publish-batch/generated
Copy-Item -LiteralPath examples/publish-batch/generated/v2.arb -Destination examples/publish-batch/generated/candidate.arb
```

生成器使用 create_new，已有示例文件不会被覆盖。服务配置中的相对路径以配置文件目录为基准。

先离线检查；这些命令不会读取 Cookie、启动 VM 或连接网络：

```powershell
.\target\debug\ucell.exe publish serve examples/publish-batch/beta.conf --check
.\target\debug\ucell.exe publish serve examples/publish-batch/gamma.conf --check
.\target\debug\ucell.exe publish apply examples/publish-batch/batch.conf --check
```

启动发现进程：

```powershell
.\target\debug\ucell-noded.exe --listen 127.0.0.1:45369
```

另外两个终端分别启动服务。每个终端先设置相同 Cookie 环境变量，再执行其中一个 serve 命令：

```powershell
$env:UCELL_PUBLISH_COOKIE='publish-example-cookie-for-local-demo'
.\target\debug\ucell.exe publish serve examples/publish-batch/beta.conf
```

```powershell
$env:UCELL_PUBLISH_COOKIE='publish-example-cookie-for-local-demo'
.\target\debug\ucell.exe publish serve examples/publish-batch/gamma.conf
```

`listening` 表示节点已登记并等待管理连接，第一次连接后输出 `ready`。两个入口 counter、ledger 分别有两个和一个实例，导出名为 counter.1、counter.2、ledger。入口各有独立 VM，池内实例保留独立状态。

管理终端可先写入旧状态，然后用一条命令更新两个节点的全部配置入口：

```powershell
$env:UCELL_PUBLISH_COOKIE='publish-example-cookie-for-local-demo'
.\target\debug\ucell.exe publish request examples/publish-batch/batch.conf beta@localhost counter.1 counter 'Add(5)' --bundle examples/publish-batch/generated/v1.arb --schema-version 1
.\target\debug\ucell.exe publish apply examples/publish-batch/batch.conf
.\target\debug\ucell.exe publish request examples/publish-batch/batch.conf beta@localhost counter.1 counter 'Add(1)' --bundle examples/publish-batch/generated/v2.arb --schema-version 2
```

最后结果为 **106**：保留旧值 5，新实现执行 `+1+100`。apply 输出固定事务及 release、参与节点身份、Draining/Preparing/Committing/Releasing/Released 阶段，只有完成全部放行后才输出 `published` 并返回 0。request 的包只在客户端用于已签名契约和常量参数编码，业务消息不携带源码，也不会自动重放。

服务保持运行后可继续发布：替换固定 candidate 路径的内容，并让批次配置 bundle 指向同一份更新签名包；下一批使用当前 live Plan 验证更高 counter。不要把失败或 InDoubt 的发布当作普通新批次重试。

可选的有限功能检查自动创建临时发现进程和两个服务进程，完成两轮发布后清理其启动的所有进程：

```powershell
cargo build -p ucell-eval --example publish_command_fixture --locked --offline
node examples/publish-batch/smoke.cjs
```

这是少量多进程功能场景，不是性能基准或全量测试。[配置字段、失败语义与当前边界](../../docs/architecture/release/命令行批次热发布.md)。
