# 异步 Actor 自动调度与定时器（2026-11-12 源码批次）

后续已新增可选文件工作池与 TCP Reactor 接线，见[标准库异步文件与 TCP](../services/标准库异步文件与TCP.md)；本文保留定时器批次的接口及当时边界。

在[可暂停调用与异步 Actor](可暂停调用与异步Actor.md)的分段计划、独占回合与候选状态提交上，新增 `ucell_nested_vm::scheduled_actor::Service`。它复用 VM 的 M:N Scheduler 和 WaitRegistry，创建一个专用时钟线程；Actor 等待时退出工作队列，到期或收到结果后重新调度。源码仅做 Cargo 编译衔接，尚未执行示例或运行验收。

## 源码与接入

```cer
actor Clock {
    state { value:String="" }
    async on After(text:String,milliseconds:u64)->String {
        state.value="waiting";
        await std::time::sleep_ms(milliseconds);
        state.value=text;
        return state.value;
    }
}
```

`std::time::sleep_ms(u64)` 是 Owned async 编译剖面的内建 async 签名，返回 `void`，无需用户声明占位函数。内部签名注入只用于类型、效果、所有权检查及 await 分段；不会执行空函数体。限定名保留给编译器，禁止同名覆盖。

Rust 嵌入方创建 `Service::attach(&vm,Config::default())`，以 `spawn(plan,image,mailbox_capacity)` 创建 Actor。`actor.try_call(handler_id,arguments)` 返回单次调用 handle，用 `receiver()` 接收回复，用 `cancel()` 取消当前或排队请求；不需要自己循环 poll/resume/expire。`try_call_with_options` 支持独立 fuel 与绝对 deadline，取消由 handle 管理，拒绝外部原始 cancel flag，以免挂起后只改 atomic 却无人唤醒。

同一 Actor 同时只执行一条 Handler。等待期间，其他消息继续进入有界 FIFO，不观察候选状态；最终成功后才通过原有 schema/revision/CodeImage 校验一次性提交。让出计算配额、连续 await、结束后的排队消息均沿用同一个调度 token。定时器没有在 Actor worker 上调用 sleep。

示例：`examples/async-timer/main.cer` 与 workspace 的 `examples/vm-actor-bridge/src/bin/scheduled_actor.rs`。后者演示定时器、排队 Peek、整体提交与 VM shutdown；本批仅编译 Rust 源码，内嵌 .cer 尚未运行。

## 等待和关闭

WaitRegistry 新增 `register_timer`，把完成时间和可选调用 deadline 原子注册到两个有界堆；按时间先后处理，deadline 与完成时间相同则 deadline 胜出。`expire_due` 每次最多检查限定数量的堆槽，旧槽只保存时间/票据，不保存任务或代码；堆超过容量四倍时清理失效槽。统计字段 `deadline_entries` 现在包含两种堆槽。

注册的任务为弱引用唤醒代理，并绑定原 invocation/await 序号；代理只安排 Actor 的唯一调度 token，业务 MIR 不在时钟线程上执行。Actor 消费结果时再检查来源和原 CodeImage 的 version/release，晚到结果无法恢复其他请求或新版本。定时器精度受 tick、工作队列与协作式运行影响，不承诺硬实时。

`Call::cancel` 同步移除匹配的排队请求；若取消当前回合，同时清理帧、撤销等待并安排后续消息。丢弃 handle 本身不撤销已准入调用。`Service::shutdown`、最后一个服务 owner 的 Drop 或 VM shutdown hook 会封闭准入、取消全部回复、撤销等待并停止/加入时钟线程；清理不依赖后续 worker 回合。等待注册表增加精确票据 `discard`，在锁外释放任务和代码引用。

服务最多 4096 个 Actor，默认 1024；每个 Actor 同时最多一个等待。每个 mailbox 的既有 1–4096 条请求和 8 MiB 排队参数限制继续生效；调用栈/帧仍共享 64 MiB 逻辑 live-value 上限。时钟默认 tick 为 5ms，每轮检查最多 256 槽，独立时钟 API 上限 4096；定时器时长不超过 24 小时。服务通过 `remove(id)` 关闭并移出 Actor，槽位可再次用于新 Actor。

调用 deadline 在计算指令、等待注册/完成与恢复处检查；排队请求在开始执行时检查 deadline，取消 handle 可立即移除它。单个大集合操作内部仍不可抢占，逻辑额度不等于进程 RSS 限制。

## 外部效果接入

除内建 sleep 外，已声明 async callee 继续表示宿主效果意图，不自动执行其源码体。Actor 到达等待后，宿主事件循环以非阻塞 `actor.take_effect()` 取走一次 `Effect`，通过 `request()` 读取不可修改的 callee、参数与结果类型。无需效果时不必轮询这个入口；定时器完全内部驱动。

宿主必须在发起外部 I/O 前调用一次 `begin_submission()`，它以精确注册票据/关联 ID 检查 pending、取消与截止。未提交意图的 Drop 会取消等待；成功进入提交后，取消不表示已撤销远端效果。没有自动重发、远端 exactly-once 或远端副作用回滚承诺。

效果完成后用 `encode_result(reply)` 按原结果类型编码；错误保留原 intent 与值。生成的 `Reply::try_deliver` 只提交已完成结果，错误保留同一编码结果，容量恢复后可再次尝试；不能因此重新执行外部操作。单个 RPC 结果上限 1 MiB，全部未消费回复默认共用 8 MiB；`void` 使用空载荷。回执错类型、旧票据、重复结果均不能修改当前帧。

外部 await 默认 30 秒超时，与更早的调用 deadline 取最小值；Config 可设置 1ms–24h。定时器按 sleep 参数及调用 deadline 执行，不受该外部效果默认超时限制。宿主外部提交的并发数和缓冲仍由宿主管理，本服务不执行文件、网络或任意回调。

## 当前边界与编译检查

普通 `ucell run/eval` 继续只执行同步程序，尚未加入 Actor 启动语法与异步服务生命周期。Reactor 的真实文件/socket 操作、监督树绑定、自动 async callee 调度、循环/分支内 await、native Owned ABI 和在途热更新继续开发。回合间 `upgrade_when_idle` 复用上一批的版本/schema 校验，在途等待不升级。

本批必要检查为 `cargo check -p ucell-nested-vm --locked`、嵌入示例 bins 编译，以及最终工作区 all-features 编译衔接。未运行测试、Clippy、.cer/Rust 示例、网络服务、原生或 Linux 验收；旧增量缓存锁清理权限提示仍存在。日志在 `target/scheduled-async-actor-development-check.log`、`target/scheduled-async-actor-examples-check.log` 和 `target/scheduled-async-actor-workspace-check.log`。
