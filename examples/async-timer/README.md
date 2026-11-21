# async Actor 定时器（开发源码，尚未执行）

`main.cer` 使用编译器内建的 `await std::time::sleep_ms(milliseconds)`，参数必须是 u64，返回 `void`，无需编写占位函数。当前仅供 Owned async VM profile 使用；普通 `run/eval` 和 native profile 仍不执行它。

Rust 接入示例为 `examples/vm-actor-bridge/src/bin/scheduled_actor.rs`：创建 `Vm` 与 `scheduled_actor::Service`，spawn 后直接投递消息和接收回复。服务内部使用既有 Scheduler、WaitRegistry 和独立时钟线程；Actor worker 在等待期间退出调度队列。

同一 Actor 的后续消息排队，整个 Handler 成功后才提交候选状态。调用 handle 的 `cancel()` 同时支持排队和在途取消；VM shutdown / service shutdown 取消剩余回复并撤销等待。

本批只做 Cargo 编译衔接，没有执行该示例。完整接口与当前限制见 [自动调度说明](../../docs/architecture/runtime/异步Actor自动调度与定时器.md)。
