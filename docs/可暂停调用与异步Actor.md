# 可暂停调用与异步 Actor（2026-11-12 源码批次）

后续源码已接入 Scheduler、等待注册表、定时器及类型化外部效果回执，见[异步 Actor 自动调度与定时器](异步Actor自动调度与定时器.md)。本文保留显式 driver 的接口说明；下述“自动接线待实现”是本批当时的边界。

本批增加具体同步 helper 的可暂停调用栈，并把普通 Owned async 帧接到一个显式驱动的 Actor 队列/状态提交器。仅做 Cargo 编译衔接，没有执行 .cer 示例、测试、原生程序或服务。

`cargo check --workspace --all-features --locked` 已通过，日志 `target/resumable-calls-development-check.log`；本机仍有既有增量缓存锁清理权限提示。

## 调用栈

同步 Actor VM Handler 和普通 Owned async 段可调用具体同步函数、嵌套调用和递归。编译器按源码顺序选取可达 helper，检查完整签名/所有权，MIR 调用必须落在同一个不可变函数集合中。未 await 的 async 调用、泛型 helper、print/外部函数和间接调用继续拒绝。

每个调用保存调用者函数、SSA 值、游标及返回位置，callee 不在 Rust 栈上递归执行。普通 return 只恢复上层帧，最外层结束才交出业务结果/Actor 状态。让出、取消、错误和原 CodeImage pin 贯穿整条调用链；取消/终结清理所有父帧。

最大调用深度 128（包含根帧），整个调用栈共享 64 MiB live-value 逻辑额度。普通 async 的累计 fuel/deadline 跨 helper 保留；Actor Task 延续按指令分片。单个大集合操作仍不可在内部抢占，预算不是 OS/RSS 限制。

旧无 helper 的暂停帧编码继续支持。**含 helper 调用的帧当前明确拒绝导出 checkpoint**，避免只保存当前 callee 而丢失调用者；运行期 yield/resume 不受影响。原 native Handler/continuation ABI 没有开放 helper 调用。

## async Actor 的显式驱动

`ucell_nested_vm::async_actor::Plan::compile` 编译 schema、具体 helper 和每个 Handler 的分段计划。源码写法：

```cer
async fn fetch(key:String)->String { return key; }
actor Cache {
    state { @id(1) value:String="" }
    async on @id(1) Load(key:String)->String {
        state.value="pending";
        let fetched:String=await fetch(key);
        state.value=fetched;
        return state.value;
    }
    on @id(2) Peek()->String { return state.value; }
}
```

`async_actor::Actor::new(plan,image,capacity,options)` 创建状态及有界 FIFO，`try_call` 入队并返回单次回复 receiver；拒绝时返回原参数。容量为 1–4096 个在途/排队请求，排队参数另有 8 MiB 逻辑上限。`try_call_with_options` 可给每个请求独立的 fuel、绝对 deadline 与取消 flag；普通 try_call 复制 owner 的默认 options。

外部驱动反复调用 `poll(slice_ticks)`。一个 Handler 等待时始终独占该 Actor 回合，后续消息只排队；`take_request` 只交出一次 await intent，外部完成后用原 ticket 调用 `resume`。错票据和错回复类型不会覆盖当前等待。这里不自动执行 fetch 的源码体、不提交网络 I/O、不创建后台线程。

得到 Awaiting 后，应由完成、取消或截止事件安排下一次 poll，不能通过自旋代替等待注册；这部分自动唤醒接线仍待实现。

状态在整次 Handler 成功时才一次性提交：生成的内部结果先求业务 reply，再抓取全部候选状态；ActorStore 校验 CodeImage、原始状态与 revision，全部类型验证通过后才替换状态。上例等待时，外部 snapshot 与排队的 Peek 都不会观察到临时的 "pending"。错误或取消保留旧状态；外部已经发生的效果不承诺回滚。

`cancel_current` 清理当前帧并完成一次取消回复。`shutdown` / Drop 同时取消当前回合与全部排队消息；晚到回复不能续到下一个请求。外部已取走的效果请求归外部驱动管理，丢弃 Actor 不表示已撤销远端效果。

`upgrade_when_idle` 只允许在完整回合之间进行 additive cutover，要求新版本/发布身份、schema 和目录兼容；在途等待时返回错误，原帧继续固定旧版本。已排队、尚未开始的请求在切换后使用新版本。新 CodeImage 的真实性由调用方验证，该 API 不代替签名准入。

## 当前边界

- 2026-11-13 起，普通解释 async 与 VM async Actor 支持 if/while/for/嵌套块内 await、提前 return 和循环控制，各层 locals 可由 HIR 推导，见[异步控制流](异步控制流.md)。跨 await 记录仍受 256 字节/64 字段布局上限约束。async Actor 当前最多 24 个状态字段。
- 同步 Handler 也能放进该驱动，作为没有 await 的一段；其顶层 let 同样支持类型推导。
- 新驱动需要嵌入方显式 poll/resume，**尚未自动绑定既有 M:N Scheduler、Reactor、等待注册表或监督树**。同步 Actor helper 已复用既有 CooperativeVmActor。
- 原生 helper/Owned continuation、嵌套 await、自动 async callee 调度、泛型 helper、完整调用栈 checkpoint、source constructor/upgrade 块仍待开发。

## 入口与示例

```text
ucellc actor-vm-check examples/actor-calls/main.cer Counter 1
ucellc actor-async-vm-check examples/async-actor/main.cer Cache 1
ucellc actor-async-vm-mir examples/async-actor/main.cer Cache 1
```

源码示例：`examples/actor-calls/main.cer`、`examples/async-actor/main.cer`；现 workspace 的 Rust 嵌入源码是 `examples/vm-actor-bridge/src/bin/resumable_calls.rs` 和 `async_actor.rs`，包含递归分片、等待期不提交、排队请求延后处理的调用方式。仅编译这些 Rust 文件，不代表内嵌 .cer 已执行。
