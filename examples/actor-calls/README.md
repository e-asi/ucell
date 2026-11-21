# Actor 的可暂停 helper 调用

Counter 使用 sum 的递归调用和 decorate 的 Owned String 参数/返回。调用链可在任意指令边界让出，不重跑调用者；使用旧的 CooperativeVmActor 嵌入方式，plan 改为 ActorPlan::compile_vm。

见[可暂停调用与异步 Actor](../../docs/architecture/runtime/可暂停调用与异步Actor.md)。本批示例未运行。
