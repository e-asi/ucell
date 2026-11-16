# Actor 启动回调、就绪状态与重启退避（2026-11-13）

在[组监督](Actor组监督与子实例管理.md)上加入自动初始化 Handler、业务准入门、就绪等待和延迟重启。新增源码只通过编译/静态检查，没有运行初始化、重启、文件/网络程序或测试；此前集中验证不覆盖本增量。

## 启动接口

```cer
let spec=supervise_start(Worker::Init(5,"counter"),"transient",8,10000,1000);
let ready=child_ready(spec,Worker,2000);
```

supervise_start 的参数依次为启动 Handler 及实参、原有 policy/重启次数/窗口毫秒、每次启动超时毫秒；返回 ChildRef，表示规格和启动工作已接受。启动 Handler 必须声明 Result<bool,String>，参数继续经过类型、所有权和消息值校验：

- Ok(true)：该代初始化完成，开放业务准入。
- Ok(false)、Err(String) 或执行错误：该代启动失败，关闭实例，按 policy 和剩余额度决定是否重试。
- 启动期间 self/stop 正常终止沿原有 policy 处理，不把已关闭实例标为 ready。

每个实例从默认状态开始，然后自动投递一次启动 Handler；手动重启和自动重启都会重用保存的启动实参。实参按值保存，最多 64 项、每规格 1 MiB 逻辑值、组内合计 8 MiB；可以含当前运行时合法引用，但引用不会在重启后自动重定向。

启动 Handler 在既有 Scheduler 上运行，可调用 helper、Ref/receive、定时器及显式授权的 I/O。它仍是普通 Handler，不增加消息可见性系统；业务入口调用它仍遵守普通规则。文件示例沿用兼容的显式 await 标准库接口，本地启动/监督操作本身不要求 await/async。

## 就绪与名字可见性

启动中的实例存在于 owner 表并占用容量，但业务消息准入被拒绝。child/child_status 只公开 ready 的实例，后者在 starting/backoff 等状态返回 None。具有合法引用的观察者仍可 monitor 或停止启动实例。

初始化可以用 self 获取当前引用并 register；名字先绑定在该实例上，whereis 在初始化成功前过滤它。启动失败的实例经过原有退出清理自动注销名字。成功后，相应引用和名字才可用于业务投递。初始化已经发生的外部副作用不回滚；失败 Handler 的内部候选或 Result::Err 不等同于跨 Actor/I/O 事务。

`child_ready(spec,Worker,timeout_ms)` 返回 Result<Option<ActorRef<Worker>>,String>：

| 返回 | 含义 |
|---|---|
| Ok(Some(ref)) | 取得当时已就绪实例的引用快照 |
| Ok(None) | 等待超时，仍处于启动/退避状态 |
| Err(message) | 规格已停止或启动终态失败 |

未知规格、归属/类型不符仍返回运行 Fault。超时可取 0（查询）至 24 小时；等待让出 worker，共用既有 128 个控制操作 credit 和精确结果票据。等待超时不取消已接受的启动工作；显式 terminate_child/unsupervise 或取消整次请求可清理它。引用是快照，返回后仍可能退出。

有启动回调的 restart_child 会等待新实例 ready 后才返回引用；普通规格保留原行为。terminate_child 保留规格并撤销待启动/退避工作，unsupervise 删除规格；父退出和组关闭一并取消相关任务。

## 阶段与排错

`child_info(spec,Worker)` 返回 ChildInfo：

| 字段 | 含义 |
|---|---|
| phase:String | starting、ready、backoff、stopped 或 failed |
| failures:u64 | 已观察到的失败代数 |
| retry_in_ms:u64 | backoff 剩余毫秒，其他阶段为 0 |
| last_error:String | 最近原因，最多 512 个 Unicode 字符；启动成功清空 |

SupervisionInfo 保留原字段，running 现在只计 ready 实例；新增 starting/backoff、连续失败批次 failures 和 next_retry_ms。serve ready/:info 的 lifecycle 同样增加 starting/backoff 数量，restarts/restartBatches 继续区分替代实例与批次。

## 退避配置

```cer
supervision(Manager,"one_for_one",16,10000);
supervision_backoff(Manager,5,100,20,1000);
```

配置必须在添加子规格前完成，且需先配置 supervision；相同参数重复调用幂等，实例生命周期内不能改写配置清空历史。四个数值依次为首次等待、最大等待、正负抖动百分比、稳定运行后的失败序列重置毫秒：

- 首次等待 0–60000 ms，最大等待不小于首次且不超过 300000 ms；首次为 0 时最大也必须为 0。
- jitter 为 0–50%，每批从指数等待两侧取非加密抖动，并限制在最大等待内。
- reset 为 1–86400000 ms。组内可重启规格无启动/退避/失败，达到稳定时间后，下次失败从首次等待重新计算；temporary 终态不阻止健康序列重置。

连续自动重启批次的基准为 initial × 2^(failures−1)，达到 max 后封顶。未配置退避保持即时重启；手动 restart_child 不人为延迟，但仍计入原重启窗口。

维护线程仅检查单调时钟，不为退避阻塞 Actor worker。多触发与组策略仍先预检整批额度/容量并关闭旧集合，再记录待重启批次；到期再次校验额度、容量、父存活和请求控制，随后构建并登记新一代。等待期间合并的新触发不会不断把原到期时间向后推。

每次实际构建/登记的替代实例就计入重启窗口，即使之后初始化失败也不退还，避免无限启动失败绕过频率限制。窗口超限、容量或构建错误沿组监督规则终结父；启动失败根据 policy 重试。temporary 不自动重试。

组内新实例集合仍统一登记，但有回调的实例分别经过 starting→ready；不承诺整组初始化一起成功或回滚。回调按规格顺序入队，执行可交错，单个实例 ready 后即可服务；初始化不应循环等待仍被当前独占回合占用的父业务接口。

## 预算、取消与报告

首次启动继承创建请求的 options；故障触发的初始化继承该执行回合或显式停止/退出操作的上下文。重试不新建 fuel/输出 ledger，也不延长总请求 deadline；单次启动截止取 callback timeout 与该总截止的较早值。取消、整次请求截止和 fuel/内存/深度/输出额度错误停止该请求的启动工作，不触发无限业务重试；新请求可显式恢复仍有效的规格。

Service 的逻辑 pending 包括启动回执、退避批次和尚未回收的关闭实例。初始化报告在计入原输出/统计前保留交付 credit，不能先宣布静止再把旧输出混入下一请求；组关闭也收集尚未完成的启动报告。Service.cancel_request 按同一个 ledger 取消当前初始化和待重启工作。

serve 的串行请求仍等待全部已接受工作收尾，因此 Create 返回 ChildRef 或 child_ready 超时，不代表命令会立刻结束：后台初始化/退避仍受原总截止约束并被请求收尾等待。若需查看中间阶段，可以在同一 Handler 调用 child_info，或由嵌入宿主读取生命周期快照。

直接并发使用低级 Service 的宿主仍负责请求准入与报告隔离；同父待重启批次沿用首个触发上下文，不能借后续触发重新获得预算。限制为协作检查点与逻辑值额度，不能抢占正在进行的集合原语或已提交文件 syscall，也不提供 RSS/OS 沙箱。

低级宿主若未提供共享 ledger，首次启动链建立有界 ledger，后续缺省继承原链；动态入口仍使用整次请求已有的共享 ledger，不按重试次数重置额度。

## 示例与当前检查

- `examples/actor-lifecycle/startup.cer`：初始化状态/名字、就绪等待、故障后恢复、拒绝启动、状态和显式重启。
- `examples/actor-lifecycle/startup-io.cer`：启动时读取文件；沿可达启动 Handler 图检查 --allow-io。
- `crates/ucell-eval/examples/actor_startup.rs`：嵌入接口源码，仅编译。

```text
ucellc serve examples/actor-lifecycle/startup.cer --actor Manager --check --request 'Configure()' --request 'Create(5,"counter")' --request 'Recover(0)' --request 'Inspect(0)' --request 'Info()'
ucellc serve examples/actor-lifecycle/startup-io.cer --actor Host --check --allow-io --request 'Open("document.txt")'
cargo check -p ucell-eval --example actor_startup --locked
```

十个 Manager Handler 和 I/O 入口通过静态检查，缺少 I/O 授权在创建 VM 前拒绝。日志 `target/actor-startup-*-check.log`、`target/actor-startup-io-rejection.log`；工作区与嵌入编译日志为 `target/actor-startup-workspace-check.log`、`target/actor-startup-embedding-check.log`。没有实际读取文件、启动服务、运行回调/退避/重启或测试。

后续继续远程 Actor/Ref 接入、关闭回调、跨节点故障语义与新类型热更新；当前启动与退避仅属于本地 managed profile。
