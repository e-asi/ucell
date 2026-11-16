# 动态源码执行（开发源码）

后续已加入 async main、eval --async 和单次 Actor 调用，见[动态 async 示例](../dynamic-async/README.md)；本文保留同步入口的行为说明。

本目录配合新 `ucell-eval` / Typed MIR 执行后端，示例未实际运行。

```text
ucell eval "1 + 2" --json
ucell eval "let values=[1,2,3]; [x*2 || x <- values, x>1]" --json
ucell eval --stdin --json
ucell run examples/dynamic-execution/main.cer --json
ucell run-project examples/owned-project app.main --json
```

`eval` 接收同步语句片段，最后一个顶层表达式作为结果（Parser 当前不区分尾表达式是否带分号）；`--program` 改为完整源码、调用无参数 main。复杂的多分支 return 请使用显式返回类型的完整函数。`run -` 从标准输入读取完整程序。

`ucell` 和 `ucellc` 提供同一动态入口，不启动 clang，不生成/执行临时 exe。`ucellc run-native` 保留旧的自动 AOT 构建执行方式，依赖 clang；build/build-project 不变。普通数值返回值作为结果数据展示，成功的命令退出码为 0，诊断/执行失败退出码为 1。

JSON 模式的 stdout 只输出一个结果对象：`ok`、`exitCode`、带 `type/value` 的 `result`、捕获的 `stdout`、`diagnostics` 和 `stats`。i64/u64 结果编码为十进制字符串，Binary 为 hex，Map 为键值项数组；不因 JSON number 而丢失整数精度。parse/lex 诊断包含原始输入的字节范围、1 起算行列；现有语义诊断没有准确 span 时保留 null。结构化结果总长上限 8 MiB。

可通过 `--fuel`、`--timeout-ms`、`--max-depth`、`--memory-bytes`、`--output-bytes` 调整有限预算。超时/取消在解释器检查点协作处理；内存是运行值/帧与临时运算的保守逻辑预算，不是进程 RSS 或 OS 沙箱。源码读取/解析与类型检查不是可抢占运行任务。单源码入口限制 64 KiB、4096 token、64 层括号和单语句 256 token；项目加载仍使用现有模块路径/数量/大小限制。

当前仅同步闭世界函数；已有循环、集合和三类推导式复用其 MIR。Actor/async、文件/网络/FFI 与保留绑定的 Shell 继续开发，遇到不支持的能力会明确拒绝。
