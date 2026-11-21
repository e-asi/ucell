# 原生 Option / Result 与 ?（受限 AOT 剖面）

这是一个实验性的、**仅源码**的 `.cer` 编译器里程碑。
它不是稳定的 Actor/FFI/热升级 ABI，也**尚未**构建、链接或执行。

```sh
ucellc check examples/tagged-native/main.cer
ucellc emit-llvm examples/tagged-native/main.cer tagged.ll
ucellc build examples/tagged-native/main.cer tagged
```

编译器会把带 tagged 返回类型的编译单元路由到 `ucellc-mir::tagged` 与
`ucellc-llvm::tagged_llvm`，而不是标量 MIR。

私有原生 ABI 使用显式的 1 字节判别位加独立对齐的标量负载
（宽标量用 LLVM `{i8,i64}`，纯 bool 负载用 `{i8,i1}`）。
`?` 会生成一个 tagged 测试、一个返回精确失败族（failure family）的失败分支，
以及一个提取负载的成功分支。非法 tag 会触发 trap；
带检查的整数算术在溢出时同样 trap。

对本例，`Result<i64,bool>` 先 `Ok(7)`，然后调用 `read()?` 与 `process()?`；
内部原生结果是 `Ok(12)`。可执行入口在 **Some/Ok 时退出码为 0**，
在 **None/Err 时为 1**。`option.cer` 演示 `Some/None`、
双分支 if 与可选传播。

限制：一个编译单元必须只使用 tagged 返回函数；支持同步标量或浅层 tagged 参数、
浅层 `Option<标量>` 或 `Result<标量,标量>`、显式类型化的标量或浅层 tagged 局部变量、
变体返回、直接 tagged 调用、带检查的 `+/-/*`、相等比较与穷尽返回的 if。
该批次的原生夹具范围为同步带标签结果。受管模式分支使用 `case`，见[语言参考](../../docs/language/语言参考.md)。历史原生边界包括嵌套 sum、泛型 tagged 函数、循环、模式解构、async Actor 帧、
sum 到 C ABI、稳定的跨镜像 ABI、drop 语义或标量/求和混用调用。
不支持的代码必须失败关闭。旧的标量 MIR 保持它的独立路径。

验收仍待进行：真正的 Rust 编译、经 clang 产出 LLVM IR、运行时检查、
跨平台 ABI、模糊测试与原生测试。**至今未执行任何东西。**
