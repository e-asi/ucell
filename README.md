# ucell

ucell 是一门静态类型的 Actor 语言，源文件扩展名为 `.cer`。`ucell` 运行源码和交互式 Shell，`ucellc` 检查及编译代码，`ucell-noded` 提供节点发现。当前工作区版本为 **1.0.0-rc.1**。[发布范围与验收](docs/release/1.0范围冻结.md)

## 快速开始

Windows 下使用 Rust 和 MSVC 构建。直接运行 `.cer` 和使用 Shell 由 VM 执行。生成原生程序时还需要 clang 和平台链接器。

```powershell
cargo build --locked -p ucell -p ucellc -p ucell-noded
.\target\debug\ucell.exe run examples/hello-stdout/main.cer
.\target\debug\ucell.exe shell
```

同步 CPU 程序可以预先编译成原生可执行文件，再把产物部署到同平台的机器。编译机需要 clang 和平台链接器。

```powershell
.\target\debug\ucell.exe build examples/hello-stdout/main.cer target/hello.exe
.\target\hello.exe
.\target\debug\ucell.exe build-project examples/module-project app.main target/app.exe
```

```text
1> n = 21;
2> if n > 0 -> n * 2; _ -> 0 end
42
3> quit()
```

VM 用**执行能量（ATP）**估算并限制单次运行的工作量。运行源码时可用 `--fuel` 设定额度，默认 10,000,000。函数调用共用额度，额度不足时返回 `E_FUEL`。字节码按段执行和计费，`fuelUsed`、`steps` 和逻辑内存峰值用于观察运行情况，数值和限额附近的停止位置可以随执行器或版本变化。耗时和内存分别由 `--timeout-ms` 和 `--memory-bytes` 限制。

Actor 调度使用可续跑的时间片。时间片用完后，就绪 Actor 排回队尾，下一次继续执行。同优先级按这一规则公平轮转，Actor 优先级仍待实现。取消和 deadline 在安全点响应，长时间的运行时操作需要自己的安全点才能缩短响应延迟。

## 仓库结构

| 目录 | 用途 |
| --- | --- |
| [src/](src/README.md) | Rust 系统实现，包括 CLI、编译器、VM、Actor 调度、I/O、网络与本机接口 |
| [stdlib/](stdlib/README.md) | `.cer` 标准库的源码目录与实现约定 |
| [tests/](tests/README.md) | 功能、语法、端到端回归和性能对照 |
| [examples/](examples/README.md) | 可运行的 `.cer` 程序和 Rust 嵌入示例 |
| [docs/](docs/README.md) | 使用指南、语言参考、系统设计及工程记录 |
| [include/](include/) | 对外的 C ABI 头文件 |
| [scripts/](scripts/) | 发布打包工具 |

继续阅读[语言参考](docs/language/语言参考.md)、[Shell 指南](docs/guide/Shell.md)、[测试入口](tests/README.md)或[Windows 候选包使用说明](docs/release/Windows候选包.md)。
