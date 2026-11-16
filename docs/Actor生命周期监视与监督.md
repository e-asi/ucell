# Actor 生命周期、监视、链接与监督（2026-11-12 源码增量）

2026-11-13 后续：[组监督与子实例管理](Actor组监督与子实例管理.md)已加入三种组策略、组窗口额度、显式停止/重启和信息查询，仅编译/静态检查；原“只有单子 one-for-one”限制以此增量更新。新示例沿用 Ref/receive 入口，不要求显式 await/async。

在[常驻服务](常驻Actor服务与请求隔离.md)上连续接入退出原因、monitor/down/demonitor、link/unlink、单子 Actor 监督、本地名字注册、trap_exit/receive_exit 及生命周期计数。以下均为 managed 本地 Actor 组源码，已通过编译与静态检查，尚未执行程序、重启或服务验收。

接口参考 Erlang 的[进程、监视与链接](https://www.erlang.org/doc/system/ref_man_processes.html)和[监督策略](https://www.erlang.org/doc/apps/stdlib/supervisor.html)，首批采用类型化句柄与显式 down 等待；不宣称完整 OTP 信号、邮箱 receive 或分布式兼容。

## 退出原因与故障边界

编译器提供名义枚举 `ActorExit`：

| 变体 | 当前来源 |
|---|---|
| `ActorExit::Normal` | 当前回合通过 self/stop 申请自停，回合终结后关闭 |
| `ActorExit::Stopped` | 其他 Actor 用 stop 停止目标 |
| `ActorExit::Failed(String)` | 执行错误、显式 exit、异常链接传播或监督重启失败；原因最多 512 个 Unicode 字符 |
| `ActorExit::Shutdown` | Service/宿主关闭、取消监督、父监督者退出等管理关闭 |
| `ActorExit::NoProcess` | monitor 注册时目标已不在实例表 |

源码 spawn 和 supervise 创建的子实例遇到未处理的算术、类型值、显式 trap 等执行 Fault 时关闭；失败回合不提交状态，排队消息和等待被取消。取消、deadline、fuel、深度、内存和输出额度错误只终止该请求的帧，避免协作预算控制触发重启风暴。业务 Result::Err 仍为正常返回。

serve 的入口以及旧宿主 Service::spawn 保留逐请求错误后继续的行为。根实例也会因显式 exit、异常链接传播或监督强度超限关闭；此时会话 reason=actor_failed，JSON 保留实际退出原因，CLI 返回失败状态。

`await exit(ref,Worker,"reason")` 立即以 Failed 关闭目标，取消活动/排队消息和等待；目标是自己时不会继续执行该回合。它不同于允许当前回合返回/提交的自 stop。已经提交的状态或 I/O 不回滚，文件 syscall 的取消限制沿用既有 I/O driver。

## 监视与 down

```cer
let worker:ActorRef<Worker>=await spawn(Worker);
let watch:MonitorRef<Worker>=await monitor(worker,Worker);
await stop(worker,Worker);
let reason:ActorExit=await down(watch,Worker);
```

`MonitorRef<Worker>` 是不允许源代码构造或修改字段的类型化能力，携带组与单调注册 ID；运行时还检查创建它的观察者 Actor 及目标类型。可以保存在原观察者状态中跨请求使用；传给其他 Actor 不会转移消费/取消权限。CLI 和 Shell 请求常量不导入此类能力，JSON 仅显示类型与调试 ID。

- monitor 在 owner 准入锁内检查目标的退出快照并注册；目标已经关闭但尚未回收时取得实际原因，目标已回收时取得 NoProcess。没有无限保留的历史 tombstone。
- down 让出 worker，经精确等待票据取得一个退出原因，并消费该监视。每个监视只允许一个等待者；第二次 down 或使用已取消句柄返回明确错误。
- `await demonitor(watch,Worker)` 返回 bool，移除监视及尚未消费的事件；已经消费或移除返回 false。没有业务邮箱中的 DOWN 消息需要额外 flush。
- down 的事件在成功准入精确等待注册表时消费；在此之前遇到背压、超时或取消，保留事件/监视供原观察者重试或 demonitor。准入后与调用者取消竞争时不承诺重放已经递交的事件，也不依赖业务状态成功提交。观察者自身退出时自动移除全部监视。源引用离开作用域不等同于自动 demonitor。
- 每组最多 1024 个监视，每个观察者最多 64 个；尚未等待或尚未消费的退出事件也占用额度。down 等待及结果交付共用既有 128 个在途控制操作 credit。

down 与 call 共用等待环检测，拒绝等待自己或构成当前同步等待环的请求。其返回值会经过普通类型/所有权/MIR/值编码校验，结果背压时保留原事件，不重复停止或重新执行目标。

向监督目标，或在准入时已受监视/已链接到捕获退出者的目标 send 时，目标执行 Fault 交给退出处理链路，不再无条件使整个请求组失败。call 的 Fault 仍传给等待的调用者；未由这些机制接管的 send 执行 Fault 仍按原规则计入组错误。入队失败、类型错误或 mailbox 满始终回到发送者。

## 链接

```cer
await link(peer,Worker);
let removed:bool=await unlink(peer,Worker);
```

link 在当前 Actor 与目标之间建立双向关系；重复 link 幂等，自 link 无额外记录。unlink 返回是否移除了关系。每组最多 1024 对链接，类型、组和实例身份继续校验；对已消失目标 link 返回 Fault，不伪造一个可用链接。

默认 Failed 异常退出会关闭仍然存活的链接对象，继续传播并记录来源；Normal、Stopped 和 Shutdown 不作异常传播。启用 trap_exit 的对象改为接收信号，见下节。控制维护循环处理连锁退出，并为各实例填充监视事件、移除名字和相关资源。已独立关闭的实例不再覆盖退出原因。

link 的默认行为用于让故障传播到同组相关实例；需要观察异常并继续运行可使用 monitor 或下节的退出信号捕获。尚无通用 EXIT 业务消息、显式 kill 特权信号或远程链路。

## 捕获与接收退出信号

```cer
let previous:bool=await trap_exit(Observer,true);
await link(worker,Worker);
await exit(worker,Worker,"worker failure");
let signal:ActorExitSignal=await receive_exit(Observer);
let old:bool=await trap_exit(Observer,previous);
return signal.reason;
```

trap_exit 的第一个参数是当前 Actor 的显式类型，运行时验证调用上下文；返回旧开关。开关启用后，链接对象的 Normal/Stopped/Failed/Shutdown 退出进入当前 Actor 的专用 FIFO，异常不再直接关闭该对象。显式 exit 自己、Service shutdown、父监督者清理和队列溢出不受捕获开关阻止。

ActorExitSignal 是普通名义记录，字段为 actor_id:u64 和 reason:ActorExit；actor_id 是已退出实例的调试 ID，不是可构造消息目标的 ActorRef。receive_exit 必须指定当前 Actor 类型，让出 worker 后消费一条退出信号。它不是通用 mailbox receive，也没有模式选择或任意消息匹配。

每 Actor 最多 64 条待收信号，每组最多 1024 条；达到容量时以明确原因关闭接收者，避免丢信号后假装正常。关闭开关保留之前已排队的信号，receive_exit 仍可读取；之后的异常链接按默认退出传播。Actor 自身退出时清空队列/开关。没有消息时等待受本次 deadline、取消与控制操作 credit 限制。

信号同样在精确等待注册表接受结果时消费；结果背压期间保留原 FIFO 头及串号，不重复出队。等待先超时/取消则保留事件供后续调用；已经递交的结果与请求取消竞争时不重放。该队列不使用 Actor 的业务状态提交作为消费事务。

## 单子 Actor 监督

```cer
let spec:ChildRef<Worker>=await supervise(Worker,"transient",3,1000);
let worker:ActorRef<Worker>=await child(spec,Worker);
let total:u64=await call(worker,Worker::Add(5));
await unsupervise(spec,Worker);
```

supervise 使用默认状态创建子实例，并返回属于当前父 Actor 的 `ChildRef<Worker>`；最后两个参数是每个子规格的重启次数和窗口毫秒数，分别限定 1–1000 / 1–86400000。policy 是精确字符串，非法策略或额度在运行时准入拒绝。策略如下：

| policy | 自动重启范围 |
|---|---|
| `"permanent"` | Normal、Stopped、Failed |
| `"transient"` | Failed |
| `"temporary"` | 不自动重启 |

管理关闭 Shutdown 不自动重启。父 Actor 退出时删除其规格并关闭子实例；嵌套监督者退出会继续关闭其自己的子实例。每组最多 128 个规格，当前存活子实例仍占 --max-actors；已停止的 temporary/transient 规格保留，直到 unsupervise 或父退出。

控制维护发现退出后，先撤销旧实例准入、等待、监视、名字和链接，再从原计划/CodeImage 的默认状态构建新实例。新实例使用全新 ID；旧 ActorRef 不转向新地址。child 从规格取当前引用，返回的是当时快照，仍可能在随后的消息准入前退出。没有自动重发旧 mailbox 或恢复崩溃业务状态。

unsupervise 删除规格并管理关闭当前子实例，防止其重新拉起。窗口内超过次数，或替换实例创建失败/容量不足时，关闭父监督者并保留原因；其他子实例随父退出清理。首批使用每子规格强度限制与 one-for-one 策略，尚未接入 one-for-all/rest-for-one 组策略、重启退避、启动/关闭回调、手动重启和全组统一强度统计。旧 Rust closure supervisor 的组策略不代表本 managed 语言接口已具备这些能力。

重启仅创建默认状态实例，不执行业务 Handler，不取得新请求执行额度；后续消息继续继承实际调用者的 ledger/deadline。关闭/重启不会回滚其他 Actor 已提交的状态与 I/O，也不会自动发布新代码版本。

## 本地名字注册

```cer
let registered:bool=await register(worker,Worker,"counter");
let found:Option<ActorRef<Worker>>=await whereis(Worker,"counter");
let removed:bool=await unregister(worker,Worker,"counter");
```

名字是组内区分大小写的 String，限定 1–128 UTF-8 字节且不含控制字符，每组最多 1024 项。register 检查目标存活与精确类型；名字已占用返回 false，不覆盖原绑定。whereis 返回具有指定 Actor 类型的当前存活实例，没有匹配项返回 None；unregister 仅删除恰好绑定到给定引用与类型的名字，否则返回 false。

退出维护自动注销指向旧实例的名字，whereis 也过滤已关闭实例；名字不持有 Actor 强引用。监督重启后不会把旧名字静默重绑到新实例，需显式 register；这既不重定向旧引用，也不提供分布式注册或发现进程功能。

## 常驻排错与嵌入

serve 的 ready/:info 增加 lifecycle 对象，显示 actors、monitors、links、children、names、exitSignals，以及累计 restarts/exits；u64 计数以十进制字符串输出。根异常关闭返回 actor_failed（进程退出 1），常规根停止仍返回 actor_stopped。单行请求业务错误与整个会话异常退出分别报告。

宿主使用 `Service::maintain` 执行退出传播和重启，`Service::pending` 在检查前也维护；控制线程每轮自动维护，保证无后续消息时也能处理退出。`Session::lifecycle_stats/exit_reason` 与 `ScheduledActor::exit_reason` 提供快照。维护统一按 owner → Actor 锁序操作，worker 只发布自身退出快照，不反向进入 owner；旧实例 Arc 在 owner 锁外释放。

监视、名字和监督规格是有界会话资源，不以当前执行帧内存额度计价；仍非 RSS/OS 沙箱。退出通知和恢复回执沿用精确注册票据、背压和请求清理。已经完成/提交的注册、监视、spawn 等效果不会因父请求之后失败自动回滚，未消费的能力应显式清理或随所属 Actor/组关闭。

## 示例与当前检查

`examples/actor-lifecycle/` 提供 monitor/link、跨请求监督重启、本地注册及 trap-exit 四个源码示例；Rust 嵌入位于 `crates/ucell-eval/examples/actor_lifecycle.rs`。所有示例保持顶层 await 和显式局部类型限制，没有加入嵌套分支 await。

```text
ucellc serve examples/actor-lifecycle/monitor.cer --actor Observer --check --request 'Normal()' --request 'Fault()' --request 'Linked()'
ucellc serve examples/actor-lifecycle/supervisor.cer --actor Gateway --check --request 'Create("transient")' --request 'Crash(0)'
ucellc serve examples/actor-lifecycle/registry.cer --actor Registry --check --request 'Create("counter")' --request 'Find("counter")'
ucellc serve examples/actor-lifecycle/trap-exit.cer --actor Observer --check --request 'Abnormal()' --request 'Normal()' --request 'Reason()'
cargo check -p ucell-eval --examples --locked
```

四类源程序及请求类型静态检查通过。工作区 Cargo 编译日志 `target/actor-lifecycle-workspace-check.log`，示例检查日志 `target/actor-lifecycle-*-source-check.log`，嵌入源码日志 `target/actor-lifecycle-embedding-check.log`。没有执行 Handler、退出传播、重启、定时器/文件/网络程序、测试、Clippy 或 Linux/原生验收；源码行为还需集中调试。
