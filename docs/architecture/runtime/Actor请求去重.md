# ucell Actor 请求幂等和有界重放缓存（SRC）

本阶段新增 `ucell-nested-vm::actor_dedup::DeduplicatedInbox`，作为既有 `ActorInbox` / `TaggedMailbox` 的**进程内、每 Actor 一份**的接收包装层，避免网络重试或多个连接重复投递相同请求 ID 导致同一个 Handler 运行多次。

## 核心语义

- 新请求：校验绑定的 Actor 类型目录、Handler ID、参数数量及每个递归 `ValueShape`，并在去重锁内与邮箱入队一起执行。成功登记 `Pending`。
- 同一个 Request ID 且 Handler、完整递归参数、CodeImage 版本和 release ID **全部一致**：如果原消息仍在队列或运行中，返回 `Duplicate::Pending`，**不再入队**；原消息完成后返回 `Duplicate::Replayed(Receipt)`。
- 同一个 Request ID 但内容不一致：返回 `AdmissionError::Conflict`，原始请求归还调用者，原请求继续保留。
- 请求指纹由 SHA-256 编码，覆盖 Actor type ID、schema 版本、类型目录摘要、Handler ID、CodeImage 版本/release ID 以及按已声明字段 ID 顺序编码的完整**规范化参数字节**。摘要用于比较请求等价性，**不是身份认证**。
- 成功执行结果必须经过原有 `ActorStore` 状态 revision CAS 后由 `ActorInbox::pump` 输出，去重层才将结果缓存为 `Completed`。失败、取消或超时也作为完成结果暂存，短时间内重复提交同一请求不会再次执行失败 Handler。
- `wire_response` 可以把缓存的 `Receipt` 序列化为 `UCELRESP`，保留原始 128 位请求关联 ID，成功时再次校验业务返回类型；失败时只返回公开的标准错误状态和 `Null`，不泄漏内部错误消息或状态。
- `submit_batch` 一次性预检所有条目、重复 ID、缓存容量和邮箱容量，失败时将**全部原始消息**原样归还；重复 ID 不会在批量中被悄悄折叠。无须复制完整的递归参数载荷。
- `close_and_take_pending` 负责关闭原邮箱、返还未执行请求并释放相应 Pending 预留。已经完成的缓存结果不会因此清除。

## 有界资源

构造器 `DeduplicatedInbox::new(inbox,contract,capacity,retention)` 要求非零容量与 TTL，容量上限为 100 万条。容量同时覆盖执行中的 Pending 和已完成的 Replayed 条目。已完成条目只有保留期过后才可清除；**执行中条目不受 TTL 驱逐**，以免尚未执行完毕就再次入队。达到容量上限时明确拒绝新请求（背压），不能挤掉 Pending。

调用者通过 `submit`、`submit_batch`、`pump`、`lookup`、`sweep` 使用此层。应用应对结果进行限流、定期执行 `sweep`，并对活跃请求设置有效截止期限。

## 限制与下一步

这是一种**进程内保留期间的请求幂等**，不是持久化 Exactly-Once：进程重启、保留期结束或故意清空缓存后，同一个请求 ID 可能被再次处理。真正的持久化去重还要将 request ID、规范请求指纹、处理结果和 Actor 状态版本绑定到一次日志提交与重放恢复，不能靠数据库事务或盲目重试来掩盖语言运行时并发问题。

当前封装的是一个固定 release 的 ActorInbox；热更新跨 release 时，去重指纹不会将不同 CodeImage 的请求视为相同消息。跨版本幂等映射、复制/迁移去重状态、基于认证连接的请求 ID 命名空间和节点间去重都还需要进一步实现。上层应使用现有强制身份认证与连接授权机制，而不是只依赖 SHA-256。

已添加单条/批量、重放、非法类型、重复请求冲突、容量/过期、并发 16 发仅一次入队及 UCELRESP 关联 ID 的回归**源码用例**。本阶段未运行编译、单元测试、网络或压力验收，状态仍为 **SRC**。
