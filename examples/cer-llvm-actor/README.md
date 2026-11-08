# 原生 LLVM Actor 示例

本示例演练一个实验性的**直接由 LLVM 编译的标量 Actor handler**。
`.cer` 源码仍是 Actor 状态字段 ID、消息 ID、初始值与 handler 体的唯一事实来源。

在延后的构建/测试阶段之后运行：

```shell
cargo run -p ucellc -- actor-llvm-generate examples/cer-llvm-actor/main.cer Wallet 1 /tmp/ucell-wallet-llvm
cargo run -p ucellc -- actor-llvm-build examples/cer-llvm-actor/main.cer Wallet 1 /tmp/ucell-wallet-llvm
```

Windows 上请把 `/tmp/ucell-wallet-llvm` 换成一个 Windows 路径。
`actor-llvm-generate` 只产出源码；`actor-llvm-build` 会运行 Cargo 与 Clang，
在当前"代码优先"阶段**有意不执行**。

生成的项目文件：

- `src/lib.rs`：规范的 GuestV1 Rust ABI shim，以及状态/方法目录
- `actor.ll`：类型化标量 handler 的 LLVM 机器码
- `build.rs`：把 LLVM 原生目标文件链进同一个 cdylib
- `Cargo.toml`、`initial-state.bin`、`state-schema.txt`、
  `message-catalog.bin`：稳定的原生类型身份与 wire 元数据

原始的 `actor-generate` 与 `actor-build` 命令仍作为 Rust 引导兜底可用，
对当前这个子集应当产出完全相同的状态 schema/消息目录。

重要限制：没有 async handler 的 LLVM 下沉、没有自定义 upgrade 块、
不支持泛型/聚合状态、不支持任意调用；目前支持 bool 短路 CFG，
但不支持间接/外部调用。**未运行**任何原生构建、运行时测试、热更新测试、
性能基准或 DSO 卸载证明。
