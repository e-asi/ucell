# Owned async Actor 的回合边界热更新（2026-11-14）

后续已接入[签名热发布与远程目录切换](签名热发布与远程目录切换.md)，并扩展到[多 Actor/实例池的静止点更新](多Actor与实例池热发布.md)。本地 :upgrade、远程文件监视及 --upgrade-spawn 已实现；下面的 request_upgrade 仍是单 Actor 在途回合排队 API，整组在途排队与完整回退尚待推进。

本批补齐运行时嵌入 API：可以在 Actor 等待外部结果期间受理一个兼容升级，让当前回合按旧实现结束，再迁移已提交状态、切换后续消息。不会将旧程序计数器放入新程序，也不会重放业务请求。

## 接口与顺序

`ucell_nested_vm::async_actor::Actor` 与 `scheduled_actor::ScheduledActor` 提供：

- `request_upgrade(next_plan,next_image)`：返回可克隆的 Upgrade 回执。
- `Upgrade::status()`：Pending、Applied { revision } 或 Failed(Fault)；另可查询目标代码/Schema 版本。
- `cancel_upgrade(&receipt)`：只取消身份完全相同且尚未应用的候选。
- `upgrade_when_idle(...)`：保留原来的立即切换入口；当前有回合或候选时拒绝。

每个 Actor 最多保留一个候选，重复提交拒绝；丢弃回执不会隐式取消。空闲 Actor 立即尝试应用。执行中的回合继续固定旧 Plan、CodeImage 和等待票据，按旧代码完成；成功提交或取消回合后，升级在下一条消息之前应用。取消回合保留上一次已提交状态。

ScheduledActor 在完成回合后立即处理候选，不依赖再来一条消息唤醒；仅有的等待调用被取消也能触发切换。原始 Actor 由宿主手动 poll 驱动，完成回合后下一次 poll 处理候选；显式 cancel_current 也处理候选。关闭或封闭准入时取消待处理升级，回执变为 Failed(Cancelled)。调度器 fail-stop 策略先关闭 Actor，避免在终止前发布候选。

## 状态与代码生命周期

受理前检查目标 CodeImage 代码版本严格递增、release ID 不同、Schema 与新 Plan 一致；已有 Actor 类型、字段 ID/名称/递归类型、Handler 签名必须兼容。实际应用复用 ActorStore 的原子状态迁移：校验旧目录/绑定、构造完整新状态、填充新增字段默认值，再一起发布状态、版本、revision 和代码引用。失败保留旧版本与完整旧状态，并将回执标记 Failed。

现有 String、Vec、Map、Binary 及用户结构体状态通过规范类型值迁移，已有值不会被新默认值覆盖。消息不重新入队，保持既有顺序，升级后的消息按新 Handler 执行。新增状态字段必须有默认值；本批不支持删除或改变既有字段类型。

AwaitTicket 增加只读 `code_version()` / `release_id()` 查询，生成与校验规则保持。旧票据不能恢复新帧；旧帧、外部 effect、实际 I/O 各自持有的代码引用按既有完成/取消流程退休。旧业务回合结束不意味着所有物理 I/O 都已释放，宿主不得提前卸载仍被引用的代码。

## 本批边界

这里的 request_upgrade 是可信宿主 API。调用者必须先认证发布内容，并保证 Plan 与 CodeImage 来自同一可信发布；构造 CodeImage 本身不验证签名。上层签名发布、resident/远程目录切换及单 Service/单入口池更新按本文开头的链接支持；跨 VM/分布式协调、跨版本挂起控制位置迁移、整组在途排队和完整异步回退链路仍待实现。

可执行示例见 [async-upgrade](../../../examples/async-upgrade/README.md)，覆盖等待中的旧回合、排队消息、五类 Owned 状态保留和新增默认值。相关检查还覆盖候选上限、取消/关闭、不兼容拒绝、过期票据、无后续消息的调度应用和已有立即升级接口。没有跑性能基准、全量测试或跨机验收。
