# 测试

从仓库根目录运行以下命令。

| 测试层 | 入口 | 覆盖场景 |
| --- | --- | --- |
| Rust 单元与包内集成 | `cargo test --workspace --all-features --locked -- --test-threads=1` | 词法、语法、类型、VM、Actor、系统 I/O 和协议 |
| 语言和 CLI 动态执行 | `pwsh -File tests/integration/dynamic-checks-windows.ps1` | 值、异步、Ref、Shell 和常驻 Actor |
| 原生和端到端 | `pwsh -File tests/gate-windows.ps1` | Rust、Clippy、原生编译、输出校验与热升级 |
| 服务集成 | [HTTP 场景](../examples/http-service/README.md) · [TCP 场景](../examples/tcp-service/README.md) | 使用真实 I/O 验证请求、升级、异常恢复和停机 |
| 性能和语言对照 | [tests/performance](performance/README.md) | Actor 延迟与吞吐、节点通信、Rust 和 Erlang 对照 |

Windows 原生验证需要 clang，可给 gate 传入 `-Clang <路径>`。仅跑 Rust、Clippy 和动态执行时使用 `-SkipNative`。原生验证脚本和 Linux 对应脚本在 [tests/integration](integration/)。发布记录引用具体构建和运行环境。[1.0 验收证据](../docs/deployment/发布打包指南.md)

新的包内测试随 Rust 源码维护。跨命令、跨模块和系统场景放入 `tests/integration/`，性能与对照放入 `tests/performance/`。运行记录、测量数据和已发布 ZIP 应在清理 `target/` 之前另行保存。
