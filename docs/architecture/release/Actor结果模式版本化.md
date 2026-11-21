# 带 schema 标签的原子化 Actor 派发结果

`ProgramCell` 现在提供一个内部方法 `dispatch_with_version`，它在**选择并执行**访客程序的同一把状态迁移锁内，返回 `(execution_schema_version, result)`。旧的 `dispatch` 仍只返回 `Value`，可观测行为不变。

`VersionedActorRef` 新增 `try_send_wire_with_versioned_callback`。它的一次性完成回调收到 `Result<(actual_schema_version, Value), GuestError>`，从而让响应迁移的决策指向**实际提交状态变更的那个程序版本**，而不是并发热升级前后读到的版本。

回调仍在程序状态锁之外执行，做了 panic 隔离，且不阻塞等待其他 Actor。邮箱满时返回**原始** `WireEnvelope`，供入口重试。

未执行构建或测试。
