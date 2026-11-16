# async 匹配与函数泛型（2026-11-15）

本批将 match 挂起和 async 函数模板接入解释执行的普通 async、Actor Handler 与 Shell。仍使用具体类型检查、共享控制图和现有运行时预算，不扩展原生 async 帧 ABI。

## match

支持 `match await load()` 与任意已有简单模式分支内的 await；包括 bool、i64/u64、通配、Option/Result 和用户枚举。模式绑定仅在所选分支可见，可以跨 await。分支内 return 直接完成函数；循环内 break/continue 保持最近循环目标，未选分支不执行副作用。

输入只求值一次。控制图的 Match 边在同步 MIR 内选择分支，返回带类型标签的私有包，包内仅保存目标分段需要的外层值和模式绑定。普通 Owned 与 Shell 适配器都先验证标签数、目标范围、完整输入签名、payload 记录和规范类型，再交给执行器；不把变体 payload 当作无类型字节读取。错误票据、预算与取消规则沿用原执行器。

至多 64 个分支；选中包包含私有 enum/struct，受 256 字节 nominal 布局等现有规则约束。Shell 的其他等待边仍使用独立 carried 值，match 这一边界新增上述包布局限制。超限拒绝，不截断数据。原源码先通过穷尽性、不可达分支、类型、效果及所有权检查；需要在 match 后继续读 Owned 输入时仍应遵守原显式 clone/移动规则。

## async 函数泛型

现有 monomorphize 支持 async 模板、async 调用方和具体 Actor Handler 中的 helper 调用。根据实参/返回上下文生成确定的具体函数，保留 is_async 标记，再执行 HIR、效果、所有权和异步分段。生成后的实例调用也进入同一有界实例队列，复用同一具体实例，不引入 erased ABI。

类型范围与既有通用泛型一致：标量、String、Vec、Map、Binary、用户结构体/枚举及支持的容器组合。Scalar/Integer/Bool 约束、最多 8 个类型参数与 256 个实例限制保持；异步调用图仍受 128 函数、4096 总分段、65536 MIR 操作等原预算约束。无法推断、约束冲突、移动后使用、无授权效果仍拒绝。

本批没有开放泛型类型声明、泛型 Actor/Handler 签名、trait 动态分派、native upgrade hook 模板调用、跨 CodeImage 泛型 ABI 或原生 async 后端扩展。聚合字面量/字段/索引内部 await、复杂左值和函数值间接调用继续后续补齐。

[示例与命令](../examples/async-match-generic/README.md)覆盖 Document、Binary、Map、Vec、Result 与 Integer；普通 main 为 10、输出 kept，Actor 为 5，Shell 为 7。定向检查还覆盖枚举绑定、循环分支转移、伪造 Match 目标/签名拒绝，以及泛型约束和复用。未跑性能基准或全量测试。
