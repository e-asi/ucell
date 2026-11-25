# 系统源码

每个目录是一个 Cargo package，包名和 crate 依赖关系由各自的 `Cargo.toml` 定义。

| 职责 | 入口 |
| --- | --- |
| 命令行与源码执行 | [ucell-cli](ucell-cli/)（统一主入口）、[ucell-eval](ucell-eval/)、[ucellc-cli](ucellc-cli/)（底层调试兼容） |
| 编译器 | [lexer](ucellc-lexer/)、[parser](ucellc-parser/)、[HIR](ucellc-hir/)、[MIR](ucellc-mir/)、[多文件项目与打包](ucellc-project/)、[LLVM](ucellc-llvm/) |
| VM、JIT、Actor 和调度 | [ucell-nested-vm](ucell-nested-vm/)（Tier 0 + Tier 1 Cranelift JIT）、[ucell-runtime](ucell-runtime/)、[ucell-scheduler](ucell-scheduler/)、[ucell-mailbox](ucell-mailbox/)、[ucell-supervisor](ucell-supervisor/) |
| 系统能力与节点通信 | [ucell-io](ucell-io/)、[ucell-net](ucell-net/)、[ucell-tls](ucell-tls/)、[ucell-distributed](ucell-distributed/)、[ucell-noded](ucell-noded/) |
| 原生 ABI、NIF、加载和热更新 | [ucell-abi](ucell-abi/)、[ucell-nif](ucell-nif/)、[ucell-value-runtime](ucell-value-runtime/)、[ucell-loader](ucell-loader/)、[ucell-upgrade](ucell-upgrade/)、[ucell-release](ucell-release/) |

系统层提供文件、网络、计时、消息、资源管理和需要原生实现的原语。接口入口见 [Rust 运行时与 C ABI](../docs/runtime-api/README.md) 和 [.cer 系统原语 API](../docs/runtime-api/system-primitives.md)。使用这些能力组合出来的新公共 API 默认用 [`.cer` 标准库](../stdlib/README.md)实现。组件关系见[架构文档](../docs/architecture/README.md)，同包的 Rust 单元测试和跨层验证见[测试入口](../tests/README.md)。
