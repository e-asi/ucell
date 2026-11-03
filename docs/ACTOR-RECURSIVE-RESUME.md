# ucell 递归 Actor 的可恢复执行位置（实验性 SRC 实现）

这一阶段新增 `ucell-nested-vm`：直接执行经过 `ucellc_mir::nested::verify` 的递归 SSA/CFG，而不是在 LLVM 机器函数的执行预算耗尽时**从头调用 Handler**。

## 两条执行路径必须区分

| 路径 | 当前执行方式 | 预算用尽后 | 位置/值是否保留 |
|---|---|---|---|
| `nested_guest_llvm` | 原生 LLVM + GuestV1 指针 ABI | 返回可恢复的失败状态，不提交新状态 | **否**；当前不能继续 LLVM 机器栈 |
| `ucell-nested-vm::Machine` | 类型化 MIR 的栈无关执行器 | `Poll::Yielded`，释放调度线程 | **是**；保留基本块、操作游标、Phi 前驱和所有 SSA 值 |

MIR 路径适合在复杂 LLVM 续体状态机尚未实现时提供**真实**的 Actor 协作式调度，避免错误重试带来的重复计算或副作用。此阶段只有已验证的无外部副作用同步 Handler 可以进入 MIR 执行器；`Op::Call` / `Op::CallUnit` 在入队前拒绝。Actor 声明的 Handler 降级逻辑与 LLVM 路径复用 `ucellc_actor::nested_guest_llvm::lower_actor_plan`，而不是重新编写一套不一致的语法编译器。

## 每个执行片的过程

1. 通过 `ActorPlan::compile` 从完整 `.cer` Actor 声明生成精确状态/消息契约和 recoverable Typed MIR。
2. `ActorStore::start` 在某一单调状态版本上取得规范状态快照；`Task::new` 验证所有输入类型和 SSA 结构，并持有 `Arc<CodeImage>` 旧镜像引用。
3. Scheduler 给 `Runnable::run(budget)` 分配预算，`Machine` 按**块进入（包括同时执行 Phi）/普通操作/跳转或返回**分别消耗一个逻辑执行单位。暂停时保留正在执行的真实操作位置，下一次从游标继续。这个计数与 LLVM 的“每基本块一单位”不同。
4. 一个任务在整个生命周期中最多获得一次 Scheduler 入队令牌；其 `Machine` 在 Mutex 内单消费者执行，防止同一任务重复入队、并发重跑和终端结果覆盖。调度返回 `true` 后 Scheduler 可以把任务交给其他工作线程继续。
5. 循环回边进入新块时，Phi **同时读取全部旧寄存器值，然后一起写入**；避免逐项覆写造成相邻 Phi 的循环变量串值。
6. 完成后只产生 `Completed { reply, state }` 的已验证类型化值，不直接写 Host Actor 状态。取消、非法标签、溢出、除零、显式 Trap 均产生失败结果；不能发布半成品。
7. `ActorStore::commit` 在同一把 Actor 状态锁内校验旧版本和旧状态快照，再完整校验下一状态和回复、递增单调版本号并替换存储的状态。这是**进程内单 Actor 原子提交**；两个从相同版本启动的计算任务只允许一个提交，另一个被拒绝。

## 代码入口

```text
crates/ucell-nested-vm/src/lib.rs
crates/ucell-nested-vm/src/actor.rs
```

示例：

```text
cargo run -p ucell-actor-resume-demo
```

`examples/actor-resume-demo` 读取 `examples/actor/recursive-native-budgeted.cer`，创建两个 Scheduler worker，将一个 Actor Handler 在多个执行片内推进，并展示状态版本、新状态和类型化回复。**本轮尚未运行该命令。**

## 安全、资源和升级约束

- 本模块已经扩展 `Machine::checkpoint/restore`、`Task::take_parked_checkpoint` 与 Actor 级状态版本绑定 Ticket，支持将执行游标、规范化 SSA 寄存器和原 CodeImage 身份保存为有界检查点字节。**仍不具备完整可靠的跨进程恢复**：恢复依赖原版 CodeImage，缺乏存储刷盘/可信认证/防回滚以及跨版本稳定 MIR ABI。详见 `docs/ACTOR-CHECKPOINT-HOTUPGRADE.md`。
- 函数最多允许 2,048 个 SSA 寄存器、128 KiB 的逻辑 inline frame 总布局，单工作片最多 16,384 个执行单位；并继承 MIR 验证器的 CFG、操作数和块上限。大规模 Actor 上应继续优化帧大小和寄存器活跃区间。
- 暂不支持任意外部函数调用、FFI/I/O、异步等待、嵌套可恢复调用栈；需要这些功能时应在进入该执行路径前拒绝。普通 Rust/LLVM 同步函数不是自动可挂起的。
- `Arc<CodeImage>` 在任务排队、执行、让出期间保持原镜像存活，避免旧库在被使用时释放。**这不等于**允许把一个旧 SSA 游标映射到新版本代码；当前不跨 CodeImage 直接迁移续体。
- `ActorStore::commit` 必须由 Host 同步处理，它通过本地锁保护读版本和写新版本。没有跨节点一致性协议、分布式提交、持久化日志或网络副作用回滚。旧事务被拒绝后，Host 如要重新处理消息，需要以最新版本重新创建一个**新的**、经明确调度的 invocation。
- `CodeImage.state_schema` 的版本一致性已检查；签名 CodeImage 中的递归类型目录认证与原生 Handler/类型契约强制绑定仍未实现，不能把开发用 CodeImage 冒充可信发布版本。
- 取消由任务标记并在下一执行单位检查；无法强行终止不合作的外部机器代码（该路径也禁止这种调用）。

## 验收边界

已经写入未执行的回归测试源码，涵盖：小预算多次让出与一次性执行结果相等、Phi 回边、完整 u64、嵌套 sum、溢出、取消、错误参数、非法 helper 调用、旧 CodeImage pin、Scheduler 工作窃取、并发旧状态拒绝以及 unit Handler。**状态：SRC**，没有执行 Cargo check/test、Rust 原生运行、CI、性能或故障注入验收。

后续已新增独立 LLVM Stackless 源码生成、原 CodeImage 绑定检查点、ActorStore 增量热升级、版本 CAS 及索引邮箱协调器。仍需签名 CodeImage 身份强校验、持久化防回滚、I/O/async 续体、原生链接验收和高并发性能优化；详见 `docs/ACTOR-NATIVE-STACKLESS.md`、`docs/ACTOR-CHECKPOINT-HOTUPGRADE.md` 和 `docs/ACTOR-SELECTIVE-INBOX.md`。
