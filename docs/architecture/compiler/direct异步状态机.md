# 直接原生标量异步状态机——增量式编译器后端

编译器现在有两个不同的早期原生异步剖面：

1. `async-generate` / `async-build`：历史的 AOT 打包解释器访客。
2. `async-direct-generate` / `async-direct-build`：**新增**的、由 `ucellc-async-mir` 生成的直接原生 Rust 状态机访客。它既不内嵌 `.cer` 源码，也不内嵌解析器/解释器/运行时 `PlanMachine`。

    cargo run -p ucellc -- async-direct-generate examples/continuations/native-source.cer Work 1 target/cer-direct-work

直接后端生成静态类型化的 Rust `match(state)` 分支、带溢出/除零检查的专用标量算术，以及规范字节帧。await 转换会把下一状态、活跃的类型化帧槽位与关联请求 ID 编码成规范的 ucell-schema Record。收到匹配的回复时，宿主提供的 `Value` 会在编译后的执行恢复之前，按声明的恢复槽位类型校验。

动态访客导出 `ucell_guest_async_v1`，以及当前原生装载器所需的同步拒绝桩。它只依赖 `ucell-abi` + `ucell-schema`。它会拒绝无界 CFG、await 之外的任意调用、借用/指针类型、泛型帧槽位与体积过大的不支持状态机。

建议的最终门禁 Linux/Windows 源码级运行：

    bash tests/integration/cer-direct-async-linux.sh
    ./tests/integration/cer-direct-async-windows.ps1

它们通过 `ReleaseManager` 调用签名原生访客，使用同样的两个 await 效果，并期望 i64 43。在仅源码阶段，这些构建或运行**一个都没有**执行过。

这个由 Rust 生成的直接后端是一个重要的**编译器**里程碑，但还不是 LLVM 原生代码生成。MIR 的控制流语义与帧 schema 仍需稳定化，并通过跨编译器 ABI 一致性验证，才能投入生产使用。
