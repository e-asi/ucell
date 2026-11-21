# 显式驱动 async Actor

Cache.Load 在 await 前更新私有候选状态，收到回复后调用普通 helper 并提交全部状态。Peek 在等待期间排队。fetch 声明只提供类型，效果由嵌入方显式回复。

见[可暂停调用与异步 Actor](../../docs/architecture/runtime/可暂停调用与异步Actor.md)及 `examples/vm-actor-bridge/src/bin/async_actor.rs`。这是源码开发示例，尚未运行。
