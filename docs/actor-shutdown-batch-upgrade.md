# Actor 运行时关闭与进程内批量迁移（源码原型）

> 分支：`feature/runtime-s0`。本阶段按约定只提交源码和回归测试，尚未执行编译、测试、LLVM 验证或性能基准；不可作为生产验收结论。

## Actor Runtime 关闭

`Runtime::shutdown()` 首先关闭调度器入队边界并处理调度工作线程，然后通过弱引用注册表关闭剩余存活 Actor。不同 `ActorRef<M>` 的消息类型不会要求运行时复制或擦除消息本身，统一关闭仅操作 Actor 的控制边界。

- 关闭将待处理消息移出邮箱锁后析构；已运行处理器不能被抢占。
- 仅当运行中的 handler 和队列资源释放完毕，才发出一次 `ActorExit`。
- 显式关闭和 Runtime 统一关闭共享一条幂等路径。退出监视器和回调不在邮箱锁下运行。
- `ActorRef` 不会因运行时维护注册表而被强引用常驻；弱记录按几何容量阈值压缩。
- 运行时已经停止时，`ActorRef::try_send` 返回 `RuntimeStopped`。
- 若处理器阻塞，`shutdown` 仍可能被阻塞；没有内核级抢占或强行线程终止。

## 热更新：进程内 Actor 批量加法式迁移

`ucell_upgrade::migrate_additive_batch(cells, target, schema)` 当前支持最多 1024 个 **同一逻辑 Schema 类型** 的 `VersionedCell`：

1. 为每个 Actor 捕获旧 CodeImage、schema、Value 和修订号，并计算/验证新的候选状态。这一步不会长时间持有任何 Actor 状态锁。
2. 依据 Actor 对象的进程内地址对锁排序，获取整批锁。
3. 在写入前一次性验证所有修订号、版本、发布身份和 Schema 未改变；任一个失败，则整批不提交。
4. 所有条件通过后替换全部状态，递增修订号；释放所有锁后销毁旧镜像引用。

重复的 Actor、迁移类型不兼容、修订号耗尽、任何一个 Actor 在准备阶段被并发消息修改，都必须拒绝批量提交。

批量迁移不涵盖异步 continuation 的执行帧，不回滚网络或外部副作用，不提供跨节点事务一致性，也不自动协调 `UpgradeCoordinator` 的默认 CodeImage 激活。调用方仍必须对新消息接纳、版本目录和健康检查安排完整的发布屏障。

## 迁移过程中的内存约束与检查点批量恢复

- `migrate_additive_batch` 默认上限为 64 MiB 候选状态的规范序列化字节量；`migrate_additive_batch_bounded` 允许调用方传入更严格的上限。所有候选状态都在获得全体 Actor 状态锁前完成构造与检查；超限返回 `MigrationRejected`，不触发任何单元更新。
- 自定义转换函数 `VersionedCell::migrate` 现于状态锁外执行。转换过程中可以读取该 Actor；如果转换期间有新的消息修改了状态，重新获得锁后修订号 CAS 检查失败、返回 `StateConflict`，不会覆盖新消息结果。
- `restore_batch_after_upgrade` 使用原始检查点同时恢复一批已完成单步升级的 Actor。全体状态锁按稳定地址顺序获取，并在任意写入前检查所有来源、版本、目标发布身份及修订号；任意一个 Actor 在新版本处理过消息，都会阻止整批回滚。
- 状态回滚仍然不具备外部副作用撤销能力，也不自动恢复已发送网络消息或异步 continuation；必须由发布协调器在停止新消息接纳的边界调用。
- `BufferPool` 不再允许零容量缓冲区进入缓存，避免仅限制字节而不限对象元数据造成的无界增长。

## 热更新版本清理

健康检查失败，`UpgradeCoordinator` 先使用 `CodeRegistry::activate_if_active` 条件恢复旧默认镜像，再尝试 `retire_if_unpinned` 只回收被拒绝的新版本。

若新版本仍被 Actor、异步帧或原生回调引用，镜像不能卸载，必须等持有者释放后再回收。所有 DLL/SO 资源析构都应在注册表锁外执行。

## 验收（尚未执行）

```powershell
cargo test -p ucell-runtime
cargo test -p ucell-upgrade
cargo test -p ucell-code-lifetime
cargo test -p ucell-memory
cargo test -p ucellc-hir -p ucellc-mir -p ucellc-llvm
```

以上命令是后续验收入口，不是已通过的报告。下一步还需要 Windows/Linux 真正执行、sanitizer/并发压力、百万级 Actor 内存与抢占验证，以及完整热更新发布回退的集成测试。


## 本轮增量：转换重入、内存上限和镜像保留

- `VersionedCell::migrate` 将用户自定义转换函数从状态锁内移至锁外，先使用锁内短暂快照，再在转换结束后按旧状态修订号和 CodeImage 发布身份进行条件提交。并发消息已修改状态时返回 `StateConflict`，不覆盖现有状态。
- `migrate_additive_batch_bounded` 根据 `ucell_schema::encoded_size` 估计全部候选状态的规范编码字节量。该函数不产生额外的编码字节数组；`migrate_additive_batch` 使用 64 MiB 默认预算。预算仅限制候选状态的规范长度，不等于迁移所有快照的实际总内存峰值。
- `restore_batch_after_upgrade` 提供单进程多 Actor 的条件批量检查点回退：验证来源、全体修订号和新发布身份后统一提交，不允许在已有新消息时只回滚部分 Actor。
- `CodeRegistry::try_stage_pinned` 原子地暂存并 pin CodeImage；`UpgradeCoordinator` 将该引用保留到最终提交或拒绝。新镜像不能被预检期间的并发回收提前卸载。
- 失败暂存的 CodeImage 析构、成功提交后旧 CodeImage 引用释放，均在协调器内部状态锁释放后进行，避免原生 DLL/SO 析构回调重入造成自锁。
- 以上均为未编译/未运行的源码实现与测试用例。真实 ABI、生命周期、分布式故障恢复与性能仍需验收。


## 预检默认入口保护与取消 API

调用 `prepare_verified(image)` 后，升级协调器保留新镜像 pin；`preflight(version)` 捕获并保留当前默认 CodeImage 作为预期旧版本。之后 `activate()` 使用原子条件切换，若其它发布者已改变默认版本则返回 `ConcurrentActivation`，不会静默覆盖该发布者。

`cancel_prepared()` 允许取消尚未真正激活的 `Prepared/Preflight` 发布，释放新旧镜像 pin，并仅在镜像未活动、没有额外引用时回收暂存的新版本。已激活的发布不能调用该接口；需要另行执行迁移和健康检查编排。

当前 Registry 条件切换按版本 ID 比较，没有携带切换世代计数，所以不应声称已防御一次切换后又回到相同版本 ID 的 ABA 情形；该功能属于后续一致性增强。所有改动仍然未运行测试。


## 新增默认发布世代号：抵御 A→B→A ABA

`CodeRegistry` 现在以单调递增的 `active_epoch` 记录默认入口每一次成功切换。预检记录 `(expected_version, expected_epoch)`；激活后的版本同时记录 `published_epoch`。失败回滚、健康通过提交均必须检查预期世代，不能仅凭“版本号看起来相同”就覆盖其他发布者。

提供 `snapshot_active`、`active_ticket` 和 `activate_if_snapshot` 原子接口。世代号到达 `u64::MAX` 时拒绝继续发布，不回绕复用。老的 `activate_if_active` 保留为版本级比较接口；升级协调器使用更严格的世代 CAS。

此变更消除了已经识别的同进程版本入口 ABA 窗口，但不等价于分布式共识、跨节点提交、消息副作用回滚或原生模块 ABI 验证。相关单元测试仅已提交源码，尚未运行。


## 后继发布与回调重入安全

当健康检查失败但已发生竞争发布时，`commit(false)` 返回 `ConcurrentActivation`，保持协调器处于 `Migrating`，避免错误地回退其他发布者。调用方确认自己已被更新发布覆盖后，可调用 `abandon_superseded()` 放弃本次升级的代码镜像保留引用。该接口只在 `Active/Migrating` 且当前 `(version, epoch)` 与本协调器发布 ticket 不同时有效；被放弃镜像若仍由 Actor/continuation 引用，则必须继续保留。

`VersionedCell::dispatch` 的 panic payload 释放与无效返回值析构不能在 Actor 状态锁中发生，避免异常清理回调查询同一 Actor 导致死锁。本轮补充相关源码测试，尚未运行。

上述流程不等同于跨 Actor 或分布式事务的全面回滚。
