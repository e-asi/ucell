# Actor 与异步 Owned 值（2026-11-12 源码批次）

后续源码已增加具体同步 helper 调用和显式 async Actor driver，见[可暂停调用与异步 Actor](可暂停调用与异步Actor.md)。下文保留前一批次边界，其中“普通 helper/async Actor 待开发”的表述以上述新入口为准，原 native ABI 限制仍在。

本批接通同步 Actor 的解释 VM 路径，以及普通 async 函数的 Owned 暂停帧。代码仅通过 Cargo 编译衔接；没有执行示例、测试、原生程序或外部 I/O。原生 Actor/async ABI、async Actor Handler 和自动 Reactor 提交仍待开发。

`cargo check --workspace --all-features --locked` 已通过，日志位于 `target/owned-actor-async-development-check.log`，包括新 Rust 嵌入示例的编译检查，不代表其中 .cer 代码已实际执行。

## 已加入源码的链路

| 组件 | 当前能力 |
|---|---|
| `ucellc_mir::value_wire` | 独立于 native layout 的逻辑值编码；String/Vec/Map/Binary、用户 struct/enum 与嵌套 Option/Result |
| `ActorTypeContract` | 新类型的状态默认值、消息、返回值、目录身份与边界校验；纯常量初始化，不运行任意函数 |
| `ActorPlan::compile_vm` | 同步 Handler 的集合更新、while/for/推导式、完整状态捕获，复用协作邮箱与 revision/CodeImage 提交栅栏 |
| `ucellc_async_mir::owned` | 普通具体 async 函数按顶层 await 切段，段内复用集合/循环/推导式 MIR |
| `owned_async::Frame` | 精确游标分片、一次性 await 请求、带实例/序号/CodeImage 的票据、类型化 resume、累计 fuel 与取消 |
| MIR 帧生命周期 | 活值逻辑预算、终结/取消释放、既有进程内停放帧的 Owned 编码与精确 Vec 容量保留 |

## 同步 Actor

使用 `ActorPlan::compile_vm(program,actor,version)`，再将 plan 交给既有 `CooperativeVmActor` / ActorStore；旧 `compile` 保持原 native 编译剖面。VM plan 明确拒绝 native descriptor、native frame 和 native restore，不能凭 CodeImage pin 把解释计划当成已验证原生 ABI。

`state.field` 读取生成私有值快照；赋值及集合修改接收者写回同一个隐藏状态根，嵌套索引只求值一次。返回值和全部状态按稳定字段 ID 一起捕获，成功后才能通过 ActorStore 的完整校验/revision 栅栏提交。算术错误、trap 或取消不提交候选状态；返回的 Owned 数据与之后的状态修改独立。

可使用纯字符串/集合内建和枚举构造。普通 helper 调用、print、借用、async Handler、带参数 Actor constructor 与源码 upgrade 块仍明确拒绝。字段/消息 schema 可通过已有兼容迁移基础继续推进；这里没有增加崩溃后业务恢复。

源码见[Library Actor](../../../examples/actor-owned/handlers.cer)。可编译的 Rust 嵌入示例是 `examples/vm-actor-bridge/src/bin/owned_state.rs`：使用邮箱执行 Add/Snapshot/Reset 并解码类型化返回值，本批未运行。

## 普通 async 的 Owned 帧

`owned::lower(program,function)` 先做独立 HIR/effects/ownership 检查；`Frame::new(code,plan,parameters,options)` 保存原 CodeImage 与具体参数。每次 `poll(slice_ticks)` 执行有限指令边界，返回 Yielded、Awaiting、Complete 或 Failed，不会在一次 poll 内重跑整个已完成段。

`take_request()` 只转移一次 await intent，不自动执行 callee；调用方提交工作、取得结果后，用原票据调用 `resume(ticket,reply)`。票据绑定一次实例、递增序号及原发布版本，错票据/错类型不覆盖当前等待，成功 resume 只能发生一次。这里尚未自动接入 Reactor、RPC 或普通函数调度，源码中的 async callee 声明提供精确参数/返回类型。

暂停边界保留参数求值后的顶层局部值；目前保守保留全部可见局部，包括已 move/不再使用的内部槽。原始源码的 move 检查仍完整执行，这些内部快照不会让用户重新访问已移动变量。等待、失败、取消与终结都清理对应内部值；交给外部调用方的请求数据由调用方管理。

局部推导增量（2026-11-13）：顶层局部和 await 结果可以由 HIR 推导，显式类型继续校验。其余首版限制：最多 256 个 await；边界记录最多 64 字段且 nominal layout 不超过 256 字节。拒绝嵌套/循环内部 await、后续 await 之前的提前 return；普通 helper/print 已由后续调用链增量接入，借用传播仍不支持。段内无 await 的 while/for/推导式可用。

源码见 `examples/async-owned/main.cer`；Rust 显式回复示例 `examples/vm-actor-bridge/src/bin/owned_async.rs` 只模拟 enrich 的回复，没有启动网络或执行真实 I/O。

## 编码、限额与精确恢复

逻辑 carrier 使用 `UCELVAL1`，验证完整类型目录、长度、UTF-8、tag、Map 唯一键和尾部字节；不包含原生指针、padding 或 native 字节布局。单 carrier 最多 8 MiB、目录 64 KiB、65,536 个值节点、深度 32；现有语言类型图和外层消息/状态仍有自己的更严格额度。

消息和状态编码不保留 Vec 的预留容量，解码后 capacity=len；容量不属于可移植业务数据。停放中的执行帧则必须保持 `vec_capacity` 的观测结果，因此新 `UCELMC02` 使用独立有界 sidecar 保存所有嵌套 Vec 的逻辑容量，并在恢复后重新校验值/预算。旧 inline `UCELMC01` 与 native 帧编码保持独立；帧整体仍限制 512 KiB，CodeImage/MIR 指纹必须精确匹配。这是既有进程内转交，不是持久化业务恢复或跨版本 PC 迁移。

Machine 活跃寄存器值有 64 MiB 逻辑预算；async 总 fuel 跨段、初始化和 resume 累计，取消/deadline 在解释器检查点处理。单个大集合操作仍是不可拆分的 Rust 运算，逻辑预算不是 RSS 限制或 OS 沙箱；细化大操作让出与精确活值回收继续开发。

## 开发命令

```text
ucellc actor-vm-check examples/actor-owned/handlers.cer Library 1
ucellc actor-vm-mir examples/actor-owned/handlers.cer Library 1
ucellc owned-async-check examples/async-owned/main.cer workflow
ucellc emit-owned-async-mir examples/async-owned/main.cer workflow
```

这些入口已加入 CLI 源码，仅检查/展示对应 VM 计划；当前 `ucell run/eval` 仍只执行普通同步程序。以上命令和嵌入示例本批均未实际执行。
