# 语言参考

| 查询主题 | 入口 |
| --- | --- |
| 模块、注释、字面量、运算符、循环、模式、集合、函数和 Actor 的语法 | [.cer 语言参考](语言参考.md) |
| 语法形式、优先级、绑定规则、数据布局、类型检查和挂起 | [语义契约](语义契约.md) |
| Actor 创建、状态与 Handler | [Actor 语法](语言参考.md#actor消息与回复) · [本地 Actor 与服务开发](../services/actor.md) |
| Actor 消息、复制、资源与回收 | [Actor 数据所有权](Actor数据所有权与回收.md) |
| 请求、选择性接收、取消与迟到回复 | [Ref 规则](Ref与选择性接收.md) |
| `?`、异步表达式、复杂赋值与提交 | [错误传播与隐式挂起](错误传播与复杂挂起表达式.md) |
| 泛型、trait 与投影类型 | [.cer 函数与 trait](语言参考.md#函数泛型和-trait) · [关联类型和约束](trait关联类型与多约束.md) · [关联类型等式](where与关联类型等式约束.md) · [supertrait](trait级where与supertrait.md) |
| Term 的稳定数据编码 | [UCT v1](Term二进制格式.md) |
| Shell 行协议及模块重载 | [Shell 手册](../guide/Shell.md) |

以 [源级回归](../../tests/stdlib/) 和 [动态执行门禁](../../tests/integration/dynamic-checks-windows.ps1)核对语言示例。后端专属能力、平台和构建限制见[执行器契约](../architecture/执行器共同约束与后端契约.md)。旧版本语法探针、阶段性实现计划和布局测量见[工程档案](../archive/README.md)。
