# ucell Actor 检查点、热更新与状态持久快照（SRC）

2026-11-14 新增：[Owned async Actor 回合边界热更新](OwnedActor回合边界热更新.md)。可信宿主可在旧回合等待时受理一个兼容候选，待旧回合结束后保留 String、Vec、Map、Binary 和用户结构体状态、填充新增默认值，再切换后续消息。后续已接[签名发布与远程目录切换](签名热发布与远程目录切换.md)，并于 2026-11-15 支持[多 Actor/实例池静止点更新](多Actor与实例池热发布.md)；跨 VM/节点共同提交及完整回退仍待开发。

本阶段将 **Actor 运行时版本管理**、**中途暂停的执行续体**和**已提交状态快照**拆成三种不同的能力。它们都要求精确类型及 CodeImage 身份，不能把一个版本的程序计数器当成另一个版本的程序计数器执行。

## 三种生命周期数据

| 数据 | API | 保存什么 | 恢复条件 |
|---|---|---|---|
| MIR 执行检查点 | `Machine::checkpoint/restore` | SSA 寄存器、操作游标、基本块、Phi 前驱 | 完全相同的代码版本、发布 ID 和函数 MIR 指纹 |
| 原生 Stackless 检查点 | `NativeFrame::checkpoint/restore` | 帧字节、PC、前驱、寄存器槽与类型指纹 | 相同 CodeImage、Schema 与编译器帧布局；原始原生函数指针须由可信装载器解析 |
| 已提交 Actor 状态快照 | `ActorStore::export_snapshot/restore_snapshot` | Actor Type ID、Schema 版本、目录摘要、revision、CodeImage 身份与规范状态 | 精确 Actor 类型目录及原始 CodeImage；不能包含正在执行的 Handler 状态 |

所有序列化均有大小和长度上限、域隔离的 SHA-256 完整性校验及严格规范值检查。**SHA-256 不是身份认证**；文件如来自不可信存储，仍需签名/MAC、权限及单调持久化防回滚计数器。当前没有跨进程的 exactly-once 恢复承诺。

## 从执行到停靠

`Task` 和 `NativeTask` 提供 `request_park()` 和 `is_parked()`。如果已经通过 M:N Scheduler 入队，后续运行片会在执行边界停止重新排队；未入队任务可在下一本地 `run_slice()` 停靠。

`take_parked_checkpoint()` 只能在已停靠且尚未完成时调用。成功导出后把**原任务标记为终止**，不允许旧任务继续执行。这保证在同一个运行时内不会因为“保存后原任务还在跑”而重复执行 Handler；外部不能复制检查点文件后在多个节点任意恢复。

Actor 层 `ActorInvocation::take_checkpoint` 与 `NativeActorInvocation::take_checkpoint` 将 Handler ID、Actor Type ID、类型目录、启动 revision、启动时的规范 Actor 状态及底层续体帧封成统一的版本化 Ticket。恢复入口：

- `ActorPlan::restore_checkpoint`：恢复 MIR 续体；
- `ActorPlan::restore_native_checkpoint`：恢复原生帧，**unsafe**，要求同一可信 CodeImage 中的匹配入口；
- `ActorStore::restore_checkpoint` 和 `restore_native_checkpoint`：在此基础上核对当前 Actor 版本、状态快照及已安装发布 ID；任何不匹配均拒绝。

恢复后仍遵循原有 `ActorStore::commit` / `commit_native` 的 **单 Actor 锁内 revision CAS**，失败、取消或过时执行结果不提交状态。

## 兼容型热更新

`ActorStore::upgrade_additive(old_plan,new_plan,new_image)` 把以下动作放进同一把 Actor 状态锁：

1. 核对当前 Actor Type ID、旧 Schema 版本及原类型目录；
2. 要求新版本严格递增，已有 state 字段 ID/名称/递归形状及 Handler 签名不变（允许新增状态字段，需提供默认值）；
3. 由 `ActorTypeContract::migrate_state` 验证并转换旧状态、填充新增字段；
4. 检查 revision 加一不会溢出，然后一次性提交新规范状态、Schema、类型目录、revision 和新 CodeImage pin。

升级前的续体仍保持旧 CodeImage pin 直到释放，但旧 Handler 结果不能提交给升级后的 Actor。升级失败时不修改存储版本或任何状态值。

`ActorStore::new_pinned` 将初始状态显式绑定一份 CodeImage 发布 ID。后续进入 Inbox 或执行器的调用必须与当前绑定的发布版本匹配。释放签名真实性仍由上层 Host/ARB 装载器校验，不能仅凭内存 `CodeImage::new` 的值进行安全认证。

## 已提交状态的快照

`ActorStore::export_snapshot` 在同一锁内采集 **revision + 完整状态 + 当前 pinned CodeImage**，重新进行精确类型和规范化编码后生成 UCELSS01 格式。上限 128 KiB 状态字节，外层检查点包最大 512 KiB。

`ActorStore::restore_snapshot` 核对原来的 Actor 类型目录、CodeImage release ID、Schema、状态编码和修订版本，然后建立已固定发布版本的新 ActorStore。此能力只恢复**已提交的 Actor 状态**；执行到一半的 Handler 必须用独立的 continuation ticket 记录、重新关联原 CodeImage。

## 仍需实现

- 长期持久化存储策略、日志刷盘与同步提交、故障后单调 revision/nonce 防回滚；
- 可信签名 ARB / CodeImage / 帧指纹强绑定及原生符号安全解析；
- 异步等待与 I/O 事件检查点、跨 CodeImage 的显式代码/状态迁移；
- 分布式协调、节点故障转移、幂等请求去重、跨节点 exactly-once；
- 本阶段所有 BUILD/TEST/NATIVE/性能/故障注入验收。

**状态：仅 SRC。** 源码和回归用例已提交，本轮按开发方向没有执行编译、测试或 CI。
