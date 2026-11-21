# 用于异步完成与热升级的 Actor 状态票据

`ucell-app` 现在提供 `StateTicket` 与 `VersionedActorRef::snapshot_ticket`。每张票据是一份自有的规范编码状态快照，外加：

- 确切的签名 CodeImage 发布 ID；
- Actor schema 类型与版本；
- 每个 Actor 单调递增的状态 revision。

外部异步工作完成时，`VersionedActorRef::commit_ticket` 通过 Actor 邮箱发送一条 `Commit` 消息。在与正常处理器执行、迁移**完全相同**的互斥锁下，`ProgramCell` 会比较发布 ID、schema 身份/版本、revision **以及原始序列化状态字节**。只有全部匹配，才校验/物化候选状态并提交递增的 revision。

每次成功提交的消息处理器与每次成功的热迁移都会递增 revision；重复重放不会。旧的异步完成无法覆盖已被其他消息、迁移或先前的完成改变过的状态。冲突以显式的 `GuestError::StateConflict` 报告；revision 溢出一律失败关闭。

票据不含借用的 Actor 内存、访客指针或 FFI 句柄。这是乐观的状态栅栏，**不是**完整的编译器所有权/region 证明。发生冲突的异步外部操作**不会**自动重试，因为它的外部副作用可能已经发生。

提交 API 会阻塞外部调用方等待 Actor 邮箱结果；**绝不**能在 Actor 调度 worker 中调用它。在此仅源码阶段未执行编译/测试。
