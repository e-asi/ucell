# 异步 Actor 状态与热升级：仅源码的验收场景

新增的 `examples/async-ticket-demo` 组合了：

- M:N Actor 调度与版本化 ProgramCell 状态；
- 用于慢速外部工作的定长有界卸载池；
- 自有的规范 `StateTicket`；
- 序列化的加法式 Actor schema 迁移；
- 按 revision/CodeImage 做类型检查的邮箱 CAS 提交。

第一个效果在 v1 下开始并故意等待。随后 Actor 在外部效果仍挂起时迁移到 v2。它那个陈旧的 v1 票据必须以 `StateConflict` 失败，且不得破坏更新的 v2 状态。来自 v2 的第二张自有票据成功提交一次更新；下一条 Actor 消息产生结果 43。

该场景演练了一条关键的未来编译器不变量：处于 await 的 Actor 可以携带自有值跨越挂起，但**不得**保留可变状态引用，且当底层状态已被修改或迁移时**不得**提交。带外的外部效果不会被回滚。

在最终验证阶段运行：

    cargo run -p async-ticket-demo

在仅源码实现期间，未编译或执行任何代码。
