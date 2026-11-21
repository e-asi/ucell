# LLVM 原生异步 GuestAsyncV1 适配器（源码原型）

直接类型化 LLVM 执行核心发射器现在接入一个生成的 Rust C-ABI 桥接层。Rust 垫片只实现规范 ucell-schema 序列化、帧/版本校验、关联关系，以及类型化效果/结果编组。真正的逐状态算术与返回/await 决策，由类型化 `.cer` MIR 编译成原生 LLVM IR。

命令：

```sh
cargo run -p ucellc -- async-llvm-generate examples/continuations/native-source.cer Work 1 target/cer-llvm-work
cargo run -p ucellc -- async-llvm-build examples/continuations/native-source.cer Work 1 target/cer-llvm-work
```

生成的项目包含 `machine.ll`、`build.rs`、`Cargo.toml`、`src/lib.rs` 与 `async-schema.txt`。其构建脚本使用 clang 把 PIC LLVM IR 编译为目标文件，并把该目标文件加入 Rust cdylib。动态库导出同步拒绝桩 `ucell_guest_v1` 以及真正的 `ucell_guest_async_v1` 续延入口点。

对于该示例，签名 ARB 打包、CodeImage 钉住、Actor 邮箱调度、两个由宿主独立派发的效果以及期望结果 43，沿用既有的 `native-async-demo` 测试台：

```sh
bash tests/integration/cer-llvm-async-linux.sh
# 或 PowerShell：
./tests/integration/cer-llvm-async-windows.ps1
```

**这些命令是验收场景，不是已运行的结果。** 尚未执行任何 cargo、clang、原生装载器或端到端测试。这只是一个受限的标量后端：`String`、CFG 短路表达式、嵌套 await/控制流、完整所有权 region、原生异步帧迁移与完整标准库仍未实现。

该桥接在生产使用前仍须完成完整的 Windows/MSVC 与 Linux ABI/布局验证、签名装载器测试以及 sanitizer 检查。
