# async 调用链与输出（功能源码）

`main.cer` 包含 main→relay→suffix 调用链、`void` 子函数、同步 helper 打印，以及 Trace.Run Actor Handler。`io.cer` 把文件读取封装进普通 async 函数。默认执行源码 async 函数体；宿主效果需要嵌入方用 compile_external 显式保留为外部意图。

```text
ucell run examples/async-calls/main.cer --check --json
ucellc owned-async-check examples/async-calls/main.cer main
ucell run examples/async-calls/io.cer --allow-io --check --json
ucell run-project examples/dynamic-async/project app.main --check --json
```

本批上述入口只做静态检查；未执行程序。去掉 --check 才进入实际运行，JSON stdout 收集整个 async 调用链的 print，--output-bytes 限制整次输出。计数、输出和状态的运行验收留到集中调试。

Rust 嵌入源码为 `examples/vm-actor-bridge/src/bin/async_calls.rs`：使用各自 Call::report 读取输出和统计，不依赖 Actor 最后一次回合的数据。详情见[异步调用链与输出捕获](../../docs/architecture/runtime/异步调用链与输出捕获.md)。
