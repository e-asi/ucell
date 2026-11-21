# 动态 async 与 Actor 入口（开发源码）

后续已支持 async 函数之间的 await 和调用输出捕获，见[async 调用链示例](../async-calls/README.md)。project 现包含跨模块 async callee。

`main.cer` 为带定时器和同步 helper 的 async main；`io.cer` 为显式启用 I/O 后的文件读取；`project/` 为多模块 async main。

```text
ucell run examples/dynamic-async/main.cer --json
ucell eval "await std::time::sleep_ms(1); 7" --async --json
ucell run-project examples/dynamic-async/project app.main --json
ucell run examples/dynamic-async/io.cer --allow-io --io-root DATA_DIR --json
```

完整程序/stdin 自动识别 async main。Actor 使用 `--actor NAME --handler NAME_OR_ID` 与重复 `--arg CONSTANT`，示例可选已有 `examples/async-timer/main.cer` 的 Clock.After 或 `examples/async-io/main.cer` 的 IoService.LoadText。每次调用从默认状态开始，命令间不保留 Actor。

本批只用 `--check --json` 检查这些入口，并编译 Rust 实现，未执行程序、定时器或 I/O。只编译时 result/stats 为 null，resultType 为推导/声明类型。详细限制和参数见[动态异步与 Actor 调用](../../docs/architecture/runtime/动态异步与Actor调用.md)。
