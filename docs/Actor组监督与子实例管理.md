# Actor 组监督与子实例管理（2026-11-13）

后续增量：[启动回调与重启退避](Actor启动回调与重启退避.md)接入 supervise_start、就绪准入/等待、阶段信息和指数退避，SupervisionInfo 增加启动/退避字段，running 改为只统计 ready；下文无回调的首批组策略保留，启动相关限制以新文档为准。此增量仅编译/静态检查，仍待运行验收。

在[生命周期、监视与监督](Actor生命周期监视与监督.md)上扩展 managed 语言接口，加入 one-for-all/rest-for-one、组内滑动窗口额度、子实例管理和监督信息。新源码按 [Ref/receive](Ref与选择性接收.md) 方向编写，内部仍复用等待帧；不要求用户显式写 await/async。

本增量只通过编译与静态入口检查，未执行组重启、业务程序或测试；此前集中运行记录不覆盖本增量。策略范围参考 [Erlang supervisor 官方文档](https://www.erlang.org/doc/apps/stdlib/supervisor.html)，当前并非完整 OTP 监督者。

## 配置与顺序

```cer
actor Fleet {
    on @id(1) Configure(strategy:String) {
        supervision(Fleet,strategy,16,1000);
    }
}
```

`supervision(当前Actor类型,strategy,max_restarts,window_ms)` 返回 unit，必须在该实例第一次添加子规格前配置。策略为精确字符串，次数限定 1–1000，窗口为 1–86400000 毫秒；运行时验证调用者实际类型。同一实例生命周期内配置固定，重复同一配置幂等，不能重设窗口来清空历史。全部子规格删除后配置及有效历史仍保留。

已有 `supervise(Worker,policy,child_limit,child_window_ms)` 保持原接口；不配置 supervision 时，使用原有 one-for-one 和每子规格额度。显式配置后，组额度与每子规格额度同时生效，子实例仍返回属于父 Actor 的 ChildRef。

| strategy | 可自动重启的子实例退出时 |
|---|---|
| `"one_for_one"` | 只替换本批观察到的合格退出实例 |
| `"one_for_all"` | 关闭同父组内当前存活的兄弟，替换合格实例 |
| `"rest_for_one"` | 从本批最早创建的合格退出子规格起，关闭并替换后续合格实例 |

顺序按子规格首次创建时分配的单调 ID，删除规格不会改变其他规格的先后；后加规格排到末尾。组可包含不同 Actor 类型，每个替代实例使用自己的原计划与默认状态。

policy 仍为 permanent/transient/temporary。temporary 活实例会因兄弟组关闭而停止，但不会自动重建；当前存活的 transient 兄弟可以被组重建。已经正常退出、管理停止或本来就未运行的其他规格不因后续兄弟失败复活。temporary 的已停止规格仍按既有接口保留，直到 unsupervise 或父退出。

## 整批检查、关闭与发布

维护先收集已观察到的退出及连锁关闭，同父触发项合成一批。组额度以**成功替换的实例个数**计数：一个 three-child one-for-all 批次需要三个名额，不是一个批次名额。每个替代实例也分别占用其自身历史窗口额度。

处理顺序：

1. 计算关闭集合与替换集合，预检整个批次的组额度、每子额度和实例容量，包含将释放的受影响子树。
2. 按规格创建逆序关闭仍存活的旧实例；撤销活动帧/等待、排队消息、名字和旧引用准入，清理所拥有的子树。
3. 按创建顺序构建全部替代实例。全部构建成功且父仍存活后，在 owner 准入锁内统一发布新实例集合。
4. 成功发布后记入历史与计数。旧实例和未发布候选的 Arc 在 owner 锁外释放。

超额或预检容量不足时，父监督者以明确原因退出；不会先发布部分替代实例再发现剩余额度不足。候选构建失败不发布任何候选，关闭父并清理其他子实例；没有自动部分重试。业务引用查找与准入共用 owner 锁，看不到半批新地址。

旧 ActorRef 始终失效，旧监视取得旧实例的退出原因；不会重定向引用、迁移崩溃状态、重发旧 mailbox 或自动重绑名字。同一已选集合中同时观察到的其他失败并入该批；更早位置或其他父组后续观察到的独立退出继续处理。

这不是跨 Actor/I/O 事务：关闭前已提交的状态/外部副作用保留。等待原执行片段退出使用 Actor 执行互斥锁，集合原语不能被硬抢占；已提交文件 syscall 等后台效果不属于重启静止保证。无启动/关闭回调，也没有原生代码进程级故障隔离。

## 显式子实例管理

```cer
let before=child_status(spec,Worker);
let stopped=terminate_child(spec,Worker);
let current=child_status(spec,Worker);
let replacement=restart_child(spec,Worker);
```

| 接口 | 语义 |
|---|---|
| `child_status(spec,Worker)` | Option<ActorRef<Worker>>，有效规格未运行返回 None；错误归属/类型或未知规格返回 Fault |
| `terminate_child(spec,Worker)` | 管理关闭当前实例并保留规格；关闭原因 Shutdown，不触发自动组重启；已未运行返回 false，实际关闭返回 true |
| `restart_child(spec,Worker)` | 只接受已经停止并完成回收的规格，从默认状态创建一个新实例，返回新引用 |
| `unsupervise(spec,Worker)` | 删除规格并管理关闭当前实例，后续不能继续操作该 ChildRef |

手动 restart 只替换指定规格，不触发兄弟组重启；所有 policy 均允许所有者显式重启，temporary 仍然不自动重启。成功重启同时记入子规格与已配置组的窗口历史；达到额度时返回 Fault，保留已停止规格及父实例，不清空额度。未知规格、正在运行、容量/构建失败同样返回错误，不自动重试；自动重启超额则按上一节关闭父。

管理操作不是状态事务：terminate/restart 已准入后，即使调用者本回合之后失败，也不撤销已经发生的实例变化。所属父实例退出时仍关闭并删除其所有子规格，原有 ChildRef 不转移所有权。

## 信息与计数

`supervision_info(Fleet)` 返回普通名义记录 SupervisionInfo：

| 字段 | 含义 |
|---|---|
| configured:bool | 是否显式配置组策略 |
| strategy:String | 当前策略；隐式默认也是 one_for_one |
| max_restarts:u64 / window_ms:u64 | 组额度与窗口；未配置时均为 0，表示只有各子规格额度 |
| recent_restarts:u64 | 当前组窗口内已发布的替代实例个数 |
| children:u64 / running:u64 | 该父所属规格总数及当时仍存活的实例数 |

快照不是容量预留。serve ready/:info 的 lifecycle 增加 supervisors 和 restartBatches，前者只统计显式配置的组，后者统计成功发布的自动批次和手动重启；restarts 继续统计替代实例个数，u64 使用无损字符串 JSON。

组配置最多 128 个，子规格仍最多 128 个，存活实例受 --max-actors 约束；每份滑动历史不超过其配置额度，不会随服务时间无限增长。组配置、规格和状态属于有界 owner 资源，不等同于帧内存/RSS 硬限制。

## 示例与检查

`examples/actor-lifecycle/groups.cer` 提供 Fleet 的 Configure/Create/Add/Read/Crash/Status/Terminate/Restart/Remove/Info；业务回复用 request 返回的 Ref 和 receive 消费，运行时 Fault 是该回复的 Result::Err，监视退出原因另走 down。Rust 嵌入示例为 `crates/ucell-eval/examples/supervision_groups.rs`。

```text
ucellc serve examples/actor-lifecycle/groups.cer --actor Fleet --check --request 'Configure("rest_for_one",16)' --request 'Create("permanent")' --request 'Add(0,5)' --request 'Crash(0)' --request 'Status(0)' --request 'Terminate(0)' --request 'Restart(0)' --request 'Remove(0)' --request 'Info()'
cargo check -p ucell-eval --example supervision_groups --locked
```

这些命令只编译和检查请求形状，不会配置实际组、创建 VM 或执行重启。日志为 `target/supervision-groups-source-check.log`、`target/supervision-groups-build.log`、`target/supervision-groups-workspace-check.log` 与 `target/supervision-groups-embedding-check.log`。运行验证留待集中调试；下一步继续启动回调/退避、远程监督与新类型热更新。
