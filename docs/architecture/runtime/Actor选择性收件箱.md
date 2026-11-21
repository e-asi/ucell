# ucell Actor 有界、可选择、串行执行的消息协调器（SRC）

新增 `ucell-nested-vm::actor_inbox::ActorInbox`，连接 **已有的优化邮箱** `ucell-mailbox::TaggedMailbox`、递归 Actor 类型契约、`ActorStore` 及现有 M:N `ucell-scheduler`。

## 目的与关键实现

已有 `TaggedMailbox` 已实现全局 FIFO、按 Tag 的常数级索引、选择性接收、批处理、容量限制和无消息载荷复制的队列转移。本模块直接复用它，不另建链表或增加 SQL/存储依赖。

每条 `QueuedCall` 包含 128 位 request ID、稳定 Handler ID、类型化参数、**入队时的 CodeImage Arc** 和可选的本地单调 `Instant` 截止时间。发送时，`try_send` 先检查当前 Actor 版本、发布 ID、Handler 参数数量与递归 `ValueShape`，再写入有容量上限的 mailbox；失败通过 `IngressError` 把**原有请求所有权**交还调用者。

## 非阻塞调度

`ActorInbox::pump(preferred_tags)` 每次最多完成一个工作项或发起一个新 Handler，永远不阻塞等待 Scheduler 的计算结果。通过互斥控制的一个 `Active` 槽实现**同一 Actor 最多一个执行中的 Handler**：上一个请求完成后，在 `ActorStore` 的单锁 revision CAS 下提交状态和回复，然后才挑选下一个消息。结果返回 `Receipt { request_id, handler_id, result }`。

消息选择遵循：

- 默认：按全局 FIFO；
- `preferred_tags` 非空时：优先使用原邮箱的多 Tag 选择性索引，优先消息中仍按全局入队顺序；
- 连续最多 7 次选中优先标签，第 8 次强制从整个邮箱取最早的消息，避免永远跳过早到的其他 Handler；
- 找不到偏好标签时，立即退回全局 FIFO，不会留下本可处理的消息。

此策略保证有限的优先插队，但没有严格优先级抢占。选择成本主要与选中 Tag 数量成正比；**无性能实测，不承诺 QPS 数字**。

## 背压、失败及热更新

`available_capacity` 是即时观测，不是容量预留。邮箱满、关闭或序列耗尽时，原请求不丢失、调用者决定排队重试或返回错误。`close` 停止新入队但允许继续完成旧消息；`close_and_take_pending` 返回所有未开始执行的原消息及其 CodeImage pins。正在运行的 Handler 不随队列关闭自动中断；`cancel_active` 单独请求取消。

`pump` 在真正调用 Actor Handler 前再次检查 `ActorStore` 状态与 CodeImage。热更新后仍积压的旧发布版消息会明确得到失败结果，**不会未经确认就用新 Handler 执行**；未来的“兼容升级期间消息适配与安全队列迁移”需要单独实现，不等同于静默重新绑定。

## 目前能力与边界

- 入站和完成端都是 Host 轮询/驱动接口，暂未实现消息到达/Handler 完成时自动激活 Actor 驱动任务；避免永久自旋占用 Scheduler。
- 适用于当前 `ActorPlan` 的递归 MIR 续跑路径；原生 Stackless Handler 的同类自动派发还需绑定可信原生入口符号与签名发布元数据。
- `request_id` 原样返回，已支持入队前、出队前及 Handler 完成前的截止时间检查；超时的运行中 Handler 会被请求取消，其结果**不允许提交状态**。但没有后台时间轮/自动唤醒，逾期发现依赖 Host 持续调用 `pump`；请求去重、客户端重发控制、跨节点超时恢复和分布式投递确认仍未实现。
- 入站类型校验基于编译器形状，尚未连接完整 UCELWIRE 网络 ingress 的授权、解码、限速与框架级重试策略。
- 未运行编译、单测、并发竞态模拟、压力测试或故障注入。本阶段是 **SRC**，不能宣称已经完成大规模生产验收。

新增回归源码覆盖：超时入队拒绝、积压消息过期、运行中超时不提交状态、按 Handler ID 优先选择与全局公平上限、队列满返回原消息、递归参数类型错误、旧版本排队消息在升级后拒绝、新版本消息正常入队、单 Actor 串行处理与状态 revision 增长。
