# 语言内本地 Actor 与消息调用（2026-11-12 源码批次）

生命周期后续源码见[监视、链接与监督](../architecture/runtime/Actor生命周期监视与监督.md)：源码子 Actor 执行错误退出、类型化监视/子规格、one-for-one 与名字注册已接入；根请求错误恢复和预算取消的边界另列说明，旧批次待办以新文档为准。

后续增量：[常驻 Actor 服务与请求隔离](../architecture/services/常驻Actor服务与请求隔离.md)已加入 serve、每请求预算续期/清理、self/stop 和嵌入会话源码，仅编译和静态检查，尚未启动服务。下文记录首批 spawn/send/call 的单次入口与历史限制；相关待办以新文档为准。

在[异步调用链与输出捕获](../architecture/runtime/异步调用链与输出捕获.md)上加入带类型的 ActorRef，以及源码中的 spawn/send/call。当前是 managed VM 的本地 Actor 组，已完成编译与静态入口检查，没有执行示例、消息或 I/O；不表示分布式 PID、监督或常驻命令已经完成。

## 源码接口

```cer
actor Counter {
    state { total:u64=0 }
    on Add(value:u64) { state.total+=value; }
    on Get()->u64 { return state.total; }
}
async fn main()->u64 {
    counter:ActorRef<Counter>=await spawn(Counter);
    await send(counter,Counter::Add(5));
    total:u64=await call(counter,Counter::Get());
    return total;
}
```

| 表达式 | 返回值与完成含义 |
|---|---|
| `await spawn(Counter)` | `ActorRef<Counter>`；实例已经创建并进入组内表，使用默认状态 |
| `await send(ref,Counter::Add(5))` | `void`；有界目标邮箱已经接受消息，不等业务执行结束 |
| `await call(ref,Counter::Get())` | Handler 声明的返回类型；等待该消息处理及状态提交完成 |

消息选择器必须写为已声明的 Actor::Handler(arguments)，编译器检查参数数量、类型与返回类型。三种操作均需 await，保留顶层 await 和显式类型局部变量限制；spawn/send/call 在该语言剖面中为保留操作。Actor 构造参数和源 upgrade 块仍未开放。

## 引用与编译

ActorRef 是编译器拥有的带 Actor 类型参数的句柄，不代表通用泛型 struct 已实现。它可复制、跨 await、作为其他 Handler 的参数，或包含在受支持的容器/聚合中；不同 Actor 类型的引用不可混用。源代码不能构造或修改内部字段，CLI --arg 也不导入 ActorRef；引用来自当前运行时的 spawn，后续增量也支持 self。

`celc_actor::local_actor::prepare` 将类型和操作转为私有名义类型及受控 await 签名；已有 HIR、所有权、Typed MIR 和消息 codec 继续校验数据。内部签名不会作为可执行入口，也不会调用占位体。runtime Catalog 在业务执行前编译 Actor 计划与精确操作目录。

引用 carrier 只有逻辑字段，不含原生指针。路由时同时检查组 identity、未复用的 slot 和 Actor type ID；已移除/关闭、类型不符或来自其他运行时的引用被拒绝。它是进程内执行组引用，不是分布式地址或可持久化句柄；命令结束后不能用于下一条命令。JSON 显示 Actor 类型与调试 ID，不暴露内部字段。

## 调度、背压与等待环

每个 Actor 继续保持独占回合和有界 FIFO；等待其他 Actor 时让出 worker。一个控制线程处理创建/入队与非阻塞回复收集，不在 Actor worker 上等待邮箱或 receiver。目标校验、邮箱满、关闭和运行错误会回到原等待，而非伪造业务返回值。

call 建立 Actor 间等待边，自调用和当前等待图形成的同步环会被拒绝。send 不建立业务等待边，可以向自己入队；回合结束后才执行该消息。控制线程先清理完成/取消的旧调用再处理新命令，避免把上一回合的边带到下一回合。

最多 128 个在途操作 credit，覆盖命令、等待业务回复、已入队 send 的完成跟踪和暂缓递交结果。send 的确认和目标消息跟踪共享同一 credit；目标未完成时不会提前归还，以免 fire-and-forget 绕过容量。回复遇到注册表背压保留原结果，只重试递交，不重发消息。call 的结果载荷沿用等待注册表单回复 1 MiB 限制。

caller 取消会撤销本地等待并请求取消对应的目标 call；已提交的外部效果和已经完成的 Actor 状态不回滚。已经确认入队的 send 独立存活，直到处理或组关闭。每个 Actor 独立提交状态，不提供根函数覆盖整个 Actor 组的事务。

## 动态入口与资源额度

```text
cel run examples/local-actors/main.cer --check --json
cel run examples/local-actors/main.cer --max-actors 64 --mailbox-capacity 64 --json
cel run examples/local-actors/io.cer --allow-io --check --json
```

以上为使用方式；本批只执行了带 --check 的编译入口。run/eval 的完整 async 程序自动接入 Actor 组；--actor/--handler 选择的根 Handler 也可执行这些操作。动态多模块目前仍不链接 Actor 声明。

默认最多 64 个实例（包含入口 Actor），可设置为 1–128；默认每个源 spawn 实例 mailbox 为 64，可设置 1–4096。旧每个邮箱的 8 MiB 排队参数限制继续生效。Actor 引用全部离开作用域不会自动销毁实例，组 owner 负责其生命周期；重复 spawn 到达上限会给出错误。

普通本地 Actor 的每个 Handler 独立扣减默认 fuel，同一次调用中的 async/helper 继续累计使用该额度。默认执行 deadline 30 秒也传给子消息，宿主收集的输出仍受 --output-bytes 限制。CLI 显式传入 --fuel 时沿用组内共享预算。Rust 宿主也可通过 `Runtime::shared_actor_budget` 选择有限执行的共享预算，常驻宿主按请求或服务策略累计扣减。--max-depth 约束单个 Actor 的 async/helper 调用栈，Actor 间等待链由组容量和环检测约束。--memory-bytes 是各帧的逻辑内存额度，统计中的 peak 为各帧 peak 的最大值。

根完成后，CLI 会继续处理已接受的消息和待交回复，直到组静止、失败或达到执行截止时间，再关闭 Actor、等待、控制线程与 I/O。子 Actor 的运行时 Fault 会使本次命令失败，业务 Result::Err 仍是普通返回值。I/O 授权沿可达消息处理器和 async 调用图检查。

CLI 在有回复的回合完成或取消时收集报告，直投回合的统计先在 Actor 内累计，再在读取报告或关闭时归并。输出按收集顺序拼接，保持 Actor 内的打印顺序。普通本地运行只在实际输出时扣减组内输出额度，超限的 Handler 会在该次输出处停止。显式共享预算的宿主也可读取燃料账本的累计用量。

## 嵌入与生命周期

宿主先 prepare，再用 `cel_nested_vm::local_actor::Catalog::compile` 和 `Service::attach_local` 接入；源码由 spawn 创建的实例会持续存在于该 Service 中。宿主可以保留 owner 并显式投递更多消息、查看 local_stats/local_report 或移除实例，最后调用 shutdown；shutdown_local_report 同时关闭并交回最终汇总。

关闭与入队共享 owner 准入封口，清理不依赖新的 Actor worker 回合；控制线程持有 Weak owner，退出时处理等待和回执，并避免自己 join 自己。嵌入用例见 `examples/vm-actor-bridge/src/bin/local_actors.rs`，只编译未执行。

当前额度按执行组累计，尚没有常驻服务的预算续期/请求隔离策略；CLI 的常驻端点、Shell、stop/self、监督、monitor/link 和远程 Actor 操作仍待开发，不能将当前 owner 存续能力作为完整服务验收。

## 本批检查

- main 多 Actor、Forward 消息调用、子 Actor I/O 的静态 lowering 通过。
- 错误 ActorRef 类型在编译期拒绝；缺少 I/O 授权在运行前拒绝。
- 工作区 Cargo 编译通过，日志 `target/local-actor-workspace-check.log`；主源码检查日志 `target/local-actor-source-check.log`。

没有跑测试、Clippy、示例程序、网络服务、原生或 Linux 验收；本机旧增量缓存锁清理权限提示仍存在。
