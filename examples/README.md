# 示例

在仓库根目录运行下表中的命令。先按[快速开始](../README.md#快速开始)构建三个命令行工具。命令中的 `cel` 可以替换为 `.\target\debug\cel.exe`。

| 想了解 | 示例 | 运行方式 |
| --- | --- | --- |
| 函数与输出 | [hello-stdout](hello-stdout/main.cer) | `cel run examples/hello-stdout/main.cer` |
| 类型和集合 | [user-types](user-types/)、[collection-basics](collection-basics/)、[comprehensions](comprehensions/) | 选择相应的 `.cer` 文件，使用 `cel run` |
| 多文件和模块 | [module-project](module-project/README.md) | `cel run-project examples/module-project app.main` |
| 窄整数、常量和元组 | [basic-values](basic-values/main.cer) | `cel run-project examples/basic-values main` |
| 字符、128 位整数和原子键 | [extended-types](collections/extended-types.cer) | `cel run examples/collections/extended-types.cer` |
| 大整数、小数和数据结构 | [data-structures](data-structures/main.cer) | `cel run-project examples/data-structures main` |
| 链表模式与递归 | [list_patterns](data-structures/list_patterns.cer) | `cel run-project examples/data-structures list_patterns` |
| 链表精确长度和前缀模式 | [list_prefix_patterns](data-structures/list_prefix_patterns.cer) | `cel run-project examples/data-structures list_prefix_patterns` |
| 链表元素字面量匹配 | [list_literal_patterns](data-structures/list_literal_patterns.cer) | `cel run-project examples/data-structures list_literal_patterns` |
| 嵌套链表模式 | [list_nested_patterns](data-structures/list_nested_patterns.cer) | `cel run-project examples/data-structures list_nested_patterns` |
| 链表尾部模式与多层组合 | [list_tail_patterns](data-structures/list_tail_patterns.cer) | `cel run-project examples/data-structures list_tail_patterns` |
| 组合模式与重复绑定 | [composite_patterns](data-structures/composite_patterns.cer) | `cel run-project examples/data-structures composite_patterns` |
| 递归载荷模式与模式赋值 | [variant_patterns](data-structures/variant_patterns.cer) | `cel run-project examples/data-structures variant_patterns` |
| 字符串、字符和 Binary 模式 | [literal_binary_patterns](data-structures/literal_binary_patterns.cer) | `cel run-project examples/data-structures literal_binary_patterns` |
| 数组、Vec 和 Slice 方括号模式 | [sequence_patterns](data-structures/sequence_patterns.cer) | `cel run-project examples/data-structures sequence_patterns` |
| case 分支守卫与回退 | [case_guards](data-structures/case_guards.cer) | `cel run-project examples/data-structures case_guards` |
| 链表构造与类型上下文 | [list_literals](data-structures/list_literals.cer) | `cel run-project examples/data-structures list_literals` |
| Shell 定义与模块 | [shell](shell/README.md) | `cel shell` |
| Web Observer 交互验收 | [observer-lab](observer-lab/README.md) | `node examples/observer-lab/launch.mjs` |
| Cel 中英文语言官网 | [cel-website](cel-website/README.md) | `node examples/cel-website/serve.mjs` |
| OTP 综合（GenServer/Supervisor/App/Distributed） | [otp-demo](otp-demo/src/main.cer) | `cel run-project examples/otp-demo main --json` |
| Rust NIF 原生扩展（`cdylib` 直调） | [rust-nif](rust-nif/src/main.cer) | `cel compile examples/rust-nif && cel run-project examples/rust-nif main --json` |
| Actor 请求与回复 | [receive-ref](receive-ref/README.md) | `cel run examples/receive-ref/clauses.cer --json` |
| TCP 和监督连接池 | [tcp-service](tcp-service/README.md)、[supervised-pool](supervised-pool/README.md) | 按各示例中的配置运行 |
| 完整 HTTP 服务 | [http-service](http-service/README.md) | 按示例启动服务，再检查健康接口 |
| Rust 嵌入 VM | [vm-actor-bridge](vm-actor-bridge/) | `cargo run --locked -p cel-vm-actor-bridge-demo` |

部分端到端驱动与示例源码放在同一目录，以便复用服务配置和测试数据。运行入口见[测试说明](../tests/README.md)。
