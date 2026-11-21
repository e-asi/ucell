# Ref 与选择性接收

请求准入后得到 `Ref`，随后可以按该 Ref 选择性接收回复。`Ref` 用于关联一次请求，`ActorRef` 用于指定 Actor，`MonitorRef` 用于标识监视。编译器推断请求和接收的挂起效果。[语言参考](语言参考.md)

## 身份与类型

`Ref` 是不透明、可复制的 24 字节身份：随机的 128 位进程实例标识，加进程内共享的 64 位单调序号。`make_ref()` 和 `request` 使用同一个分配器；序号耗尽或熵源错误显式失败，不回绕。一个进程实例内不重复；不同进程/重启靠随机实例标识隔离。它不是认证凭据，尚未接入分布式节点身份及远程引用协议。

Ref 可以作为函数参数、结果和用户聚合字段传递，`ref_eq` 比较完整身份。JSON 输出使用 `{"kind":"Ref","id":"..."}`。Ref 由运行时生成，源码和 CLI 都无法用数字或普通记录构造。

## 请求和接收

```cer
reference = request(worker, Worker::Double(21));
reply: Result<i64, String> = receive reference of
    value -> Ok(value);
    Err(reason) -> Err(reason)
after 1000 ->
    Err("worker timed out")
end;
```

`request` 等到准入后返回新 Ref。业务完成时，关联回复进入调用者的 Ref 邮箱。直接调用 `receive(reference, Worker::Double, 1000)` 可以取得底层结果 `Result<Option<T>, String>`。三种结果分别是 `Ok(Some(value))`、`Ok(None)` 和 `Err(reason)`，对应回复、超时和失败。选择器指定载荷类型。选择器类型不匹配时保留原消息。

`receive` 的毫秒超时允许 0，最多 24 小时；从控制面准入开始计时。零超时只获取此时已经入箱的匹配消息。消息记录入箱时间，控制线程较晚检查时不能让截止后才入箱的消息赢过超时。整次调用的 deadline/取消仍可先结束调用。超时不取消请求，迟到回复保留，之后可用同一个 Ref 接收。

`receive ref, Actor::Handler of … after timeout -> … end` 可以作为表达式。接收成功后，`of` 分支按照源码顺序匹配同一个回复载荷，用 `when` 检查模式绑定。无守卫的分支需要覆盖载荷类型。一次成功接收消费一条回复，分支选择发生在消费之后。超时后可以再次使用同一个 Ref，或在 `after` 分支显式调用 `cancel_request(ref)`。[回复模式与守卫](语言参考.md#回复模式与守卫) · [超时示例](../../examples/receive-ref/clauses.cer)

当 Ref 来自直接请求或可追溯到原请求的未重新赋值局部变量时，可以写 `receive ref of … after … end`。编译器从请求的 Handler 推导回复选择器，并沿用显式选择器的类型检查。Ref 来源无法确定时需要保留 `Actor::Handler`。

Shell 可以直接定义 Actor，并保留已保存 Ref 的直接请求来源。可以分别提交 `spawn`、`request` 和 `receive`，超时后也可以在后续提交继续等同一条回复。兼容重定义或状态迁移后，已有 `ActorRef`、请求 `Ref` 和邮箱中的回复继续有效。[Shell 示例](../guide/Shell.md#接收本地-actor-回复) · [迁移 Actor 状态](../guide/Shell.md#迁移-actor-状态)

`post(receiver,reference,Actor::Handler(value))` 投递带 Ref 的值，不执行选择器指定的 Handler；其返回类型确定载荷 schema。它允许用户构建手动请求/回复协议，同一 Ref 可以投递多条消息。目标 ActorRef、运行时归属和 schema 都会校验。`send` 仍适合不需要返回值的单向 Handler 消息。

动态 main、Actor Handler 和普通 helper 调用链会自动传播挂起属性，内部复用续延和等待注册表。用户 Handler 的等待不会让 Actor 重入处理普通业务 Handler。

## 顺序与索引的硬约束

- 邮箱为每次入箱分配单调序号；全局双向链保留总入箱顺序，每个 Ref 另有一条 FIFO 链。
- 精确 Ref 获取只查 HashMap 中的 Ref 队首，再 O(1) 摘链，期望 O(1)，不扫描无关消息。消息主体不复制。
- 此复杂度指邮箱定位和摘链；把载荷编码给续延、解码或复制快照仍有与载荷大小相关的成本。
- 选择某 Ref 时，其他 Ref 的消息原地保留；同一 Ref 的消息按其入箱顺序接收。
- 多 Ref 选择比较各 Ref 的队首序号，取全局最早匹配者，复杂度 O(Ref 数)。源码可用 `select(refs, timeout_ms)` 或 `wait_any(refs, timeout_ms)` 获取输入列表中的就绪索引，再执行 receive。
- 领取消息后，原队列节点、序号和容量槽仍保留。回复被等待注册表接受后才提交摘除；取消、编码错误或交付背压释放领取时恢复原节点，不重新入队、不改变顺序。同 Ref 的后续消息不会越过已领取的头部。
- 领取期间原子邮箱迁移返回 Busy；关闭和销毁不在队列锁内执行用户载荷析构。已取消的交付领取先释放，再检查下一次接收。

`TaggedMailbox<M,K=Tag>` 保持既有 u64 种类 tag 的默认接口；`RefMailbox<M>` 选择 Reference 作为键，没有把种类 tag 和关联 Ref 合并。索引操作和链更新仍由同一把锁原子维护。

## 容量、生命周期与验收

2026-11-13 后续源码已将远程请求接入同一邮箱，见[远程 Actor 与 Ref](../architecture/network/远程Actor与Ref请求.md)。remote_request 返回通用 Ref，普通 receive 选择其回复；当前只允许普通 wire 值，Ref 不作为业务参数/返回跨网络转移。本增量尚未运行远程验收。

Ref 回复邮箱独立于 Handler 的执行队列，复用服务配置的邮箱容量。请求在准入前预留一个回复槽和最多 1 MiB 的结果额度，防止后续消息挤占；本组回复额度为 8 MiB，所以最保守情况下同时保留至多 8 个请求回复。post 按实际逻辑值计量，同样受单条 1 MiB 和总量限制。它们不是进程 RSS 的硬限制，编码、运行帧和既有在途 wire 有各自额度。

Ref 发布失败时取消关联工作并回收预留槽，已经执行的业务效果不回滚；已经发布的 Ref 超时后仍保留迟到回复，占用邮箱额度直到接收或 Actor 退出。Owner 退出清理关联邮箱/等待与未完成请求。控制面有界队列和等待注册表背压不重新执行业务请求。

`receive_ref_check` 和三份 CER 示例只做静态编译。FIFO、多 Ref 最早匹配、领取取消恢复、领取期间迁移/关闭、20,000 条无关积压、跨线程 Ref 唯一性、实际请求回复与迟到回复等回归源码已经补充，但按现有安排只编译，未执行测试或 CER。记录见[工程记录](../工程记录/Ref与接收-2026-11-13.md)。
