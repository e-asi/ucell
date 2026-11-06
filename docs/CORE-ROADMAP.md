# ucell 核心开发路线（2026-11-02 调整版）

分支：`feature/runtime-s0`。目标：实现一门具备 Erlang 式轻量 Actor、高并发、监督、代码热更新能力，并拥有现代静态类型和 LLVM 原生编译的新语言。

## 2026-11-05 范围与命名决议（覆盖此前恢复相关规划）

- **统一对外命名为 VM（ucell VM / 虚拟机运行时）**：Actor Scheduler、Mailbox、EffectExecutor、CodeImage、模块加载与热更新属于 VM 内部组件。此前架构描述中的通用“Host Runtime / Host”应理解并逐步改写为“VM”；已有 `HostV1`、`GuestV1`、`Host` callback 等 ABI 标识暂时保持，避免无意义的二进制兼容破坏。
- **不做进程或机器崩溃后的业务状态恢复**：不开发 WAL、持久化 effect journal、结果落盘、断电重放、跨进程 checkpoint 恢复、分布式 Exactly-Once 或作为语言内核前提的数据库恢复逻辑。旧文档中这些内容均退出核心开发计划。
- **保留正常运行所必需的能力**：Actor 监督与重启、进程内 await 的暂停/继续、取消/超时、有限背压缓冲、CodeImage 版本隔离、热更新时 Actor 状态迁移以及失败时不破坏正在运行的旧版本。这些不是崩溃后的持久化恢复。
- **简化后续研发优先级**：优先贯通 `.cer → 类型检查/Typed MIR → LLVM → 原生 Actor Handler → VM Scheduler/异步 I/O → 热更新`。现有内存型 `RetainedReplyQueue` 可服务当前运行的背压，但不继续扩展为持久化恢复框架。
- 过往带有“恢复”“journal”“Host”的历史文档描述仅作设计过程记录，与以上决议冲突时，以本节为准。

## 2026-11-05 VM 开发记录：Scheduler 竞争路径

- `ucell-scheduler::try_steal` 原来遇到任意一个 `Steal::Retry` 就返回空闲，遗漏后续队列中的可运行任务。现在在固定上限（3 轮）内继续检查全局 injector 和其它 peer，发生竞争时轮换起点。这是减少空转/不必要 park 的调度性能改动，**尚未基准测量**。
- `ucell-runtime` 对外增加 `Vm` / `VmError` 兼容别名，保留 `Runtime` 实现及旧调用方的源码兼容。新应用采用 `Vm::new`，编译器、Actor、Scheduler 和热更新仍是下一阶段主要研发对象。
- 新增并发入队/工作窃取、通过 Vm 处理 Actor 消息的测试源码，当前遵守源码优先原则，**未运行 Cargo 或验收**。
- 继续执行不开发持久化崩溃恢复的范围决定；临时内存队列仍仅作为运行期背压组件。

## 2026-11-05 VM Actor 创建/关闭并发修正

- `Vm::spawn` 现在在 Actor 注册表的同一把 mutex 下复查 `shutdown_requested`。`Vm::shutdown` 首先在该锁下封闭准入并取走注册表，避免新 Actor 在关停遍历之后注册、绕开关闭通知的竞态。
- 添加封闭准入和并发注册竞争测试源码；同时修复之前 `Vm` 示例测试错误调用不存在的 `actor.send`，使用已有的 `try_send` API。
- 这只保证正常运行期间的并发关闭安全；不包含进程崩溃后的恢复，也不替代 CodeImage 热更新的 quiescence / 外部工作租约。
- 当前仍处于 SRC 阶段，测试尚未执行。

## 2026-11-05 VM WaitRegistry 关闭原子性

- `WaitRegistry::close()` 现于单次 mutex 临界区完成关闭标志设置与所有尚未完成票据的 `Pending -> Cancelled` 迁移。RPC 回复的接纳路径使用同一锁，因此关闭与完成结果只有一个先后胜者，不再存在关闭收集票据与逐票据取消之间的时间窗口。
- 释放 VM 等待表锁后才向 Scheduler 发布唤醒；原有已完成的 RPC 事件不会被关闭覆盖。发送准入因等待状态不再 Pending 而失败。
- 新增终止事件竞争回归源码、已有回复保留、取消已领取 effect、关闭后的注册拒绝等检查。**目前仅提交源码，未执行测试和性能测量。**
- 此项是 VM 正常运行期的安全关闭，不实现崩溃持久化恢复。

## 2026-11-05 VM Actor 热更新发布身份校验

- `ActorStore::upgrade_additive` 现要求当前 Actor 已绑定活动 CodeImage，新的 CodeImage `version` 必须严格大于当前版本，同时 `release_id` 不得相同。拒绝回退、同版本覆盖及无原始发布身份的热更新；拒绝时不修改 Actor revision/state/活动代码。
- Actor 的 Schema/Handler additive 兼容验证与状态迁移仍在同一 ActorStore mutex 临界区完成。新版发布身份检查只负责单 Actor 的原子切换；**VM 仍需在外层获得 Actor pause safepoint 并处理外部工作租约**，不得把本方法当作完整集群或多 Actor 原子热更新。
- 补充版本回退、重复发布身份、未固定旧版、拒绝后继续合法升级，以及两个发布版本竞争同一 Actor 的回归测试源码。
- 当前全部仍为 SRC，未运行 Cargo、LLVM verifier 或热更新集成测试。范围不包括崩溃后的持久化恢复。

## 2026-11-05 VM 热更新安全点与全局发布预检

- 修复 `ucell-runtime::ActorTask` 的预算耗尽收尾路径：如果热更新暂停请求在最后一条消息处理完成和 `scheduled` 令牌释放之间到达，VM 现在在同一邮箱锁内发布 `paused=true`，不会留下永远无法达到的安全点。
- 将令牌释放/暂停状态统一抽为 `settle_actor_slice`；增加确定性竞争回归测试与真实调度时间片测试，覆盖空邮箱、有暂停请求、最终消息处理完毕、恢复后继续收消息。测试尚未执行。
- `ucell-upgrade::UpgradeCoordinator::preflight` 现在要求待激活 CodeImage 版本**严格大于**当前 CodeRegistry 默认版本，且 `release_id` 不得复用。避免 VM 全局预检允许一个在单 Actor `upgrade_additive` 层会被拒绝的回退/重复发布身份。失败健康检查的专门 rollback 路径不受影响。
- 补充全局发布回退、重复 release ID、合法前向版本预检的源码回归。保持单分支、SRC-only；不加入持久化恢复，也不宣称 Cargo/LLVM/运行测试已通过。

## 2026-11-05 VM 热更新发布后的最终放行门槛

- `ucell-upgrade::PublishedActorBatch::resume_verified` 新增最后放行检查：以**同一 CodeRegistry 发布锁**确认注册表身份，并对全部仍持有暂停令牌的 Actor 重新验证 Handler 路由与活动 CodeImage 的确切 Arc 身份，然后才调用 `resume_all`。
- 如果路由集合长度错误、指向旧发布版本、非当前暂停 Actor 或来自其他 CodeRegistry，返回 `(LiveReleaseError, PublishedActorBatch)`；暂停令牌与独占发布锁继续归调用方所有，VM 不会错误重新开放消息入口。
- 成功升级流程的源码测试已改用 `resume_verified`，并增加路由数量不匹配、外来 CodeRegistry 的失败回归。**此接口未锁住单独的 Handler route 写锁**，调用方仍须串行化外部 rebind；不宣称跨组件原子事务。
- 本轮源码未编译、未运行测试；与既定方针一致，不扩展崩溃后的持久化恢复。

## 2026-11-05 VM Handler 路由校验与消息恢复的并发封闭

- `ucell-upgrade::actor_route::fence_paused_routes` 在最终校验时保留**全部** Actor 的 Handler 路由读锁，确认每个暂停令牌、Handler 当前 CodeImage 的精确 Arc 身份及 CodeRegistry 活动发布 epoch。多个 route 的锁由返回的 `VerifiedRouteFence` 统一持有。
- `PublishedActorBatch::resume_verified` 在 `resume_all` 结束前持续持有上述读锁与已有 CodeRegistry 独占发布许可，防止并发的 Handler `rebind` / `HandlerRebindReceipt::rollback` 在最终检查与恢复 Actor 消息入口之间插入修改。读锁在放行后释放，不覆盖实际原生 Handler 调用。
- 增加锁排他回归测试源码：持有校验 fence 时 `try_write` 应失败，释放后应成功；原有成功发布与校验失败后保留暂停令牌的测试继续适用。
- 注意：旧 `resume_all` 方法仍为兼容保留，但不自行验证路由；新 VM 发布流程应调用 `resume_verified`。本轮未执行编译、测试或性能基准；不涉及持久化崩溃恢复。

## 2026-11-05 源级 Actor Handler 进入 VM 邮箱（SRC）

- 新增 `ucell-nested-vm::vm_actor_bridge::VmActorBridge`：一个真实的 `ucell-runtime::Vm` ActorRef，处理带 `handler_id`、Typed MIR 参数和一次性回复通道的请求；每次调用均以绑定的 `ActorPlan`、`ActorStore`、`CodeImage` 执行并通过 ActorStore revision 锁原子发布完整状态。调用方使用 `try_call` 非阻塞地向有界邮箱提交，容量不足、暂停或关闭时返回原始请求所有权。
- 同一桥支持解释型 Typed MIR Handler 与不安全原生 `NativeEntrypoint` 两种模式。原生入口必须由外层已验证 CodeImage 的签名/ABI 元数据解析，桥本身不认证原生函数地址；暂不支持在执行中替换此桥的代码镜像。
- 每条消息最多执行指定数量的 MIR/native 指令预算。预算内未完成则取消本次调用并**不提交部分状态**，避免无限占用 VM Scheduler 线程。此版本是**受限同步单消息 Handler 桥**，不声称实现多调度片续体或完整异步 Actor Handler。
- 补充 Actor 邮箱顺序执行/状态递增、未知 Handler、执行预算取消、热更新暂停中请求拒绝与恢复后重试等测试源码。仍遵守暂不编译/测试的开发阶段约定。
- 与既定方向一致，不实现磁盘日志或崩溃持久化恢复。下一步是为大计算量 Handler 增加真正的独立续体与跨调度片公平执行。

## 2026-11-05 VM Actor Handler 端到端示例与后续边界

- 新增 `examples/vm-actor-bridge` 并加入 Cargo workspace。示例使用 `program.cer` 定义带 `@id` 的 Actor Counter，运行期执行 parse → ActorPlan::compile → CodeImage → VmActorBridge::spawn → ActorRef 有界邮箱 → 2 次 typed Handler 调用 → ActorStore 原子状态提交，最终断言 `revision=2` 且 `state.count=9`。
- 验收阶段可运行 `cargo run -p ucell-vm-actor-bridge-demo`；**此阶段尚未执行命令**。
- 此示例使用 Typed MIR 的进程内执行路径。LLVM 原生路径已有 `unsafe VmActorBridge::spawn_native` 接口，但实际加载、认证 native `entry` 和 CodeImage 元数据仍需要后续编译/加载器集成。
- 现阶段单条消息采取有上限的同步执行预算；超出预算**拒绝提交状态**，不是跨调度片可续跑的完整 Actor Handler。后续以独立续体保存、优先级/公平调度、异步完成投递替换此执行策略。

## 2026-11-05 真实 VM Actor 跨调度时间片续跑（SRC）

- `ucell-runtime::Vm::scheduler_handle()` 对执行器开放统一 VM Scheduler 的任务准入句柄，不需要创建第二套 worker。
- 新增 `ucell-nested-vm::vm_actor_cooperative::CooperativeVmActor`。Actor 邮箱本身只负责高效接收请求；真正执行在同一 VM Scheduler 上由单独的 `Runnable` 按 `quantum` 推进。每条 Handler 续体保留原始 `ActorInvocation` 或 `NativeActorInvocation`，预算耗尽时**继续下个时间片**，而不是取消/重复启动。一个 Actor 仅允许一条活动续体，按 FIFO 顺序提交各消息的最终状态。
- 独立有限 `inflight` 预算约束已从邮箱取出的续体数量；内部排队满时回复明确错误。每条已准入的续体持有 `ActorWorkGuard`，在所有执行、状态 CAS 与资源清理结束之前阻止热更新安全点过早成立。CodeImage 被执行器持有，原生函数必须通过 `unsafe spawn_native(handler_id,entry)` 预先正确认证并绑定 Handler ID。
- `examples/vm-actor-bridge` 已切换使用 `CooperativeVmActor`、每片 1 指令的演示，并断言实际执行时间片数超过 2；新增 FIFO 两次调用与暂停屏障的回归测试源码。
- 新增显式 `CooperativeVmActor::close()`：关闭 Actor 消息入口，并将已经转交执行器、但尚未开始的内部续体队列逐项取消，给等待方返回 `Fault::Cancelled`，在锁外释放 ActorWorkGuard；已经执行中的 Handler 仍允许完成当前调用。补充取消与失败 Handler 不阻塞后续请求的测试源码。**注意：直接调用 `Vm::shutdown()` 尚未自动执行该桥的逐条取消回包**，后续需完成 VM 关停钩子衔接。
- **仍有限制**：当前仅为进程内 Actor Handler 调度，不是完整 await/网络 Reactor；VM 统一关停回包、原生代码装载器和热更新切换至新代码的桥接仍需继续开发。所有源码未经过 Cargo 编译和单元测试验收。
- 不开发持久化崩溃恢复功能。

## 2026-11-05 VM 统一关闭协作式 Actor 续体（SRC）

- `ucell-runtime::Vm::register_shutdown_hook` 现在在 VM Actor 注册表的互斥边界登记关闭清理函数，确保关闭准入后不再接纳新 Hook；所有邮箱被标记关闭后、Scheduler worker join 前调用。Hook 的执行和失败清理均在 VM 内部锁之外进行，且捕获各自 panic，防止一个原生清理回调妨碍剩余资源释放。
- `CooperativeVmActor` 注册弱引用关闭 Hook，VM shutdown 无须外部手动调用 `bridge.close()` 即会设置关闭标志、取消已进入执行器内部队列和尚处于跨调度片停驻状态的 Handler，并给等待的请求回复 `Fault::Cancelled`。取消处理在 mutex 外释放 `ActorWorkGuard` 和 CodeImage pin，不保留暂停/退出屏障的计数。
- 正在运行中的单次 VM 调度时间片不会被强行抢占：时间片结束时观察关闭标志；如 VM 正在关闭，则不再入队后续续体，也不提交已被取消的部分状态。关闭与停驻续体交错通过同一内部队列锁协调，避免漏掉重新停驻的帧。
- 新增 VM Hook 关闭顺序、单次执行、异常隔离以及排队/停驻 Handler 自动取消的回归测试源码。
- **边界**：尚未进入协作执行器的普通 VM Actor Mailbox 消息由原 Actor 关闭逻辑释放，其 reply channel 可能表现为断开而非 `Fault::Cancelled`；后续如需统一明确取消事件，应在邮箱撤销接口上建立一次性回包协议。仍为源码阶段，尚未执行 Cargo 编译/测试。

## 2026-11-05 VM Actor 邮箱请求取消回包统一（SRC）

- 原 `VmActorCall` 直接持有 `mpsc::Sender`，VM 关闭时尚未转交执行器的邮箱消息被销毁只会导致接收端断开。现引入 `VmActorReply` 一次性回复所有者：正常 Handler 或协作续体通过 `send` 完成一次结果投递；请求若未执行就被 Actor 关闭丢弃，`Drop` 自动投递 `Err(Fault::Cancelled)`。
- 一次性完成标记保证：正常回包之后销毁消息不会追加虚假取消，重复 `send` 返回错误；即使上层 reply receiver 已断开，仍不会重复尝试。该保护为进程内所有权语义，不涉及持久化恢复。
- `VmActorCall::new(handler_id,arguments,reply)` 接受常规 `mpsc::Sender` 并封装一次性回复；同步 VM Actor Bridge 和协作式 Bridge 均改用同一消息构造方式。直接创建 `VmActorCall` 时 `reply` 类型现为 `VmActorReply`，外部调用方应迁移到 `new`。
- 新增 VM 关闭竞态源码回归：一个 Handler 正在执行、另一个请求在 Actor 邮箱未被处理时，后者应立即收到 `Cancelled`，前者允许完成当前调用；另检查正常回包不会触发额外取消。
- 此外已有协作执行器内部待运行/停驻续体的取消路径继续使用同一个回复所有者。当前仅提交源码，**尚未运行 Cargo 编译、单元测试和性能基准**。

## 2026-11-06 LLVM stackless Actor 原生装载入口（SRC）

- `ucell-loader::image_from_trusted_stackless_native` 新增独立 CodeImage 装载入口，用已验证 SHA-256 的可信原生动态库构造 CodeImage，**不再强迫 stackless Actor 使用互不相干的 GuestV1 回调表**。要求调用方提供受信任的不可变暂存目录、完整依赖闭包及额外的发布签名验证；文件哈希本身不能消除 TOCTOU 或验证恶意本地代码。
- `NativeCode::resolve_stackless_entry` 只允许有界的、由编译器生成的 `ucell_stackless_...` 符号命名空间，解析私有的 `unsafe extern "C" fn(*mut u8,*mut u32)->i32` 续体 ABI。
- `CooperativeVmActor::spawn_loaded_native` 从同一 ActorPlan 的 Typed MIR 产生 Handler ID 对应的 `NativeStateMachine.entry_symbol`，在当前 CodeImage 绑定的 NativeCode 中解析函数入口，并绑定协作式 VM Scheduler 的原生续体执行器；缺少 native library 和不存在的 Handler 会在 spawn 前拒绝。
- **安全边界未消除**：入口符号存在不代表其机器码具有正确帧布局。实际执行前仍须由上层校验已签名的 Handler/ABI/fingerprint 清单；新 API 特意标注 `unsafe`，不是完整的安全原生装载器或沙箱。
- 添加原生符号命名空间校验、缺失 native image/Handler 的负向测试源码，以及 `examples/vm-actor-bridge/src/bin/emit_native.rs`：在以后验收阶段运行 `cargo run -p ucell-vm-actor-bridge-demo --bin emit_native -- ./counter.ll`，由实例 Counter 的 `.cer` 源直接生成带命名入口和帧指纹的 stackless LLVM IR，供外部 LLVM/Clang 编译实验。原先 `cargo run -p ucell-vm-actor-bridge-demo` 的默认入口已通过 `default-run` 保留。**暂未运行任何 Cargo、LLVM verifier 或真实 SO/DLL 测试**。

## 2026-11-06 原生 Actor Handler 的发布描述符校验（SRC）

- `ActorPlan::native_descriptor(handler_id,&CodeImage)` 从实际验证过的 Typed MIR/LLVM `NativeStateMachine` 派生 `NativeHandlerDescriptor`，包含 Handler ID、CodeImage 版本和 release ID、状态 Schema、Actor type ID、Handler 目录哈希、ABI major、编译器生成的符号名、帧大小和布局指纹。该结构供可信发布链签名的原始清单使用，**它本身不提供密码学验证**。
- 新增 `CooperativeVmActor::spawn_manifest_native(...,&NativeHandlerDescriptor)`：在符号解析、VM Actor 注册以及任何原生代码执行前，将来自已认证发布链的完整描述符与当前 ActorPlan/CodeImage 派生结果逐字段对比。不匹配则拒绝，包括 frame fingerprint、size、version、release ID、Schema、Actor type ID、Handler 目录哈希、ABI 以及 symbol。
- 原 `unsafe spawn_loaded_native` 暂留作低层接口；业务加载器应优先使用经过外部签名验证的描述符 + `spawn_manifest_native`。不能仅依赖原生符号名或编译器指纹证明 DLL/SO 内容可信；进一步需要编译产物、清单和签名的同一构建链绑定。
- `examples/vm-actor-bridge/src/bin/emit_native.rs` 现额外输出 `.handler.txt` 描述符，每字段一行，明确标识 **UNSIGNED** 示例数据；后续验收可用它与 DLL/SO 符号表、发布清单核对。
- 已新增错误 release ID/version、Schema、帧大小/指纹、ABI major、符号的拒绝测试源码；尚未执行 Cargo、LLVM verifier、签名认证或原生库集成测试。

## 2026-11-06 协作式 VM Actor 实际在线热切换（SRC）

- `CooperativeVmActor::upgrade_mir_paused` 将原先独立的 `ActorStore::upgrade_additive` 接入真实协作式 Actor 执行器：检查暂停令牌属于正确 Actor 且达到真正 quiescent，确认内部没有待提交续体/队列，再在同一个执行器代码绑定锁下迁移状态并切换后续 Handler 的 `ActorPlan` 与 `CodeImage`。必须由调用方成功升级后显式 `pause.resume()`，失败保持暂停，可重新审查或取消。
- `Driver` 的执行版本由固定不可变字段转成 `Mutex<CodeBinding>`；每个新 Handler 续体读取同一组 plan/image/mode。版本切换时与旧执行器 prepare 采用一致锁序（内部 queue → code binding → ActorStore），避免把新 Schema 状态与旧的 Handler 配对。旧 CodeImage Arc 在内部锁释放之后销毁，便于安全执行资源清理。
- 初步热切换只支持 **MIR→MIR**；Native Handler 的热切换仍必须先完成新发布的签名、符号、ABI、frame fingerprint 与运行期绑定校验，不允许悄然退回或把旧 native 函数指针延续到新 CodeImage。新 `current_code_image()` 只读接口可返回当前发行版本的强引用 pin。
- 增加从版本 1 的 Counter 执行 → quiescent → 新增字段并迁移 → 更换版本 2 的 Handler → 恢复同一 Actor 接收消息 → 校验新版回复及状态的源码回归；额外覆盖其他 Actor 的错误暂停令牌、版本回退被拒且不改变旧状态。
- `unsafe upgrade_native_manifest_paused` 进一步接通同一个安全点的原生切换：先派生并比对新 Handler 的 `NativeHandlerDescriptor`，确认当前 CodeImage 真实持有 NativeCode、解析新 stackless 原生符号；这些准备工作全部成功后才在内部队列锁和 `CodeBinding` 锁下迁移 ActorStore 并替换新的原生函数入口。错误指纹、无原生库等全部在迁移前失败。旧版原生 Handler 被新版 MIR 替换须拒绝无认证的 `upgrade_mir_paused`。
- 增补真实 Actor 工作租约未释放前拒绝切换、租约释放后允许前向切换的回归；旧 CodeImage 被保留至锁外销毁，新版本身份可通过 `current_code_image()` 检查。
- **待继续**：已经通过可信发布链认证的新原生 DLL/SO 的实际 end-to-end 执行测试、批量 Actor 升级的原子回滚、热更新跨 Actor 的总发布控制、async/await 与 Reactor 完整化。所有功能仍为源码实现，尚未运行 Cargo 编译/单测。

## 2026-11-06 同一 Actor 地址在线热升级示例（SRC）

- 新增 `examples/vm-actor-bridge/src/bin/hot_upgrade.rs`，演示从 v1 `Counter` 源码构建 ActorPlan，VM Scheduler 接收首条消息并提交状态，取得同一 Actor 的 pause safepoint，执行 v2 additive 状态迁移及新 MIR Handler/CodeImage 切换，显式 resume，再向**相同 ActorId**投递新版消息并检查返回语义、旧状态迁移值、revision 连续性。
- 验收阶段执行 `cargo run -p ucell-vm-actor-bridge-demo --bin hot_upgrade`。本阶段仍未实际编译执行；示例仅覆盖同进程 MIR 热更新，不代表跨多个 Actor 的整体发布原子性或 DLL/SO 原生热加载已获验收。

## 2026-11-06 协作式 Actor 分组暂停与热更新协调（SRC）

- `CooperativeVmActor::switch_paused` 在持有内部队列锁与 CodeBinding 锁时重新验证 `ActorPause::is_quiescent` 和 shutdown seal，防止最初安全点检查与最终状态切换之间出现 VM 关闭竞态。
- 新增 `ucell-nested-vm::vm_actor_upgrade_batch::PausedCooperativeUpgradeBatch`：一次性获取同质 Actor 的整组 `ActorPauseBatch`（包括跨 Runtime 的真实 mailbox 身份去重），等待所有 Actor 进入安全点，通过 `upgrade_all_mir` 执行前向变更；全部切换成功并再次核对 CodeImage 后，才允许 `resume_all` 重新开放 ingress。
- 批量热更新先对所有 Actor 执行无副作用预检，检查 release 版本/身份、模式、状态 Schema、添加式迁移兼容性与无未完成续体，尽早在迁移第一个 Actor 之前拒绝已知错误。实际逐个 CAS 提交仍可能遇到并发外部写入：若中途失败，会报告 `Partial{completed,cause}` 并保留所有暂停令牌，**不声称自动回滚、多 Actor 原子事务或分布式一致性**。
- `cancel` 仅用于尚未升级的批次；底层 `ActorPauseBatch::cancel` 消耗所有令牌，失败时通过已成功恢复的数量报告，不错误地返回已消耗的令牌。丢弃未完成 Batch 保持 fail closed。
- 恢复前增加 `CooperativeVmActor::verify_paused_binding`：在队列与代码绑定锁下，对比执行器持有的 CodeImage 和 ActorStore 实际 pin 的**同一个 Arc**，并复查 Actor pause 和内部剩余续体。即使外部写入绕过执行器锁修改 Store 的 CodeImage，批次也必须拒绝解除暂停；增加 Store 被外部前向升级导致版本偏离的负向测试。
- 增加双 Actor 版本切换、未升级禁止恢复、重复 Actor 预检拒绝、错误 Schema 在第一个 Actor 提交前拒绝的回归测试源码。新增 `examples/vm-actor-bridge/src/bin/batch_hot_upgrade.rs`，演示两个独立 Actor 经过同一批次的暂停、状态迁移、Handler 切换和恢复；后续验收命令：`cargo run -p ucell-vm-actor-bridge-demo --bin batch_hot_upgrade`。此阶段尚未编译或执行测试。
- **下一阶段**：进一步加入 group prepared state 的完整可逆事务/失败回滚、真正的已认证原生 batch 切换、锁与版本生命周期验证，以及 async/await + Reactor 运行期贯通。

## 2026-11-06 内存态多 Actor 热更新可逆提交（SRC）

- `ActorStore::rollback_paused_upgrade` 新增针对**准确迁移 revision + 当前 CodeImage Arc**的 CAS 回退，恢复旧 Actor contract/schema、原始状态及旧 CodeImage。不会把 revision 倒退或重用：升级 `r→r+1` 后回滚产生 `r+2`，防止旧续体 ABA 提交。原生代码资源析构在状态锁外执行；接口仅供持有暂停令牌的 VM 执行器使用。
- `CooperativeVmActor::prepare_mir_rollback` 在暂停且没有任何续体/外部工作的情况下捕获旧 MIR plan、状态、版本和 CodeImage pin；`rollback_mir_paused` 使用同一组内部队列/代码绑定锁，确认未关闭、原生模式未混入、CodeImage 和 revision 未被其他写入替换，然后同步回退 Store 与未来 Handler 绑定。
- `PausedCooperativeUpgradeBatch::upgrade_all_mir` 在整组预检完成后，为**所有 Actor**捕获回滚凭据才开始逐个提交。新 `rollback_all()` 对已成功提交的 Actor 逆序回滚，失败时返回 `RollbackConflict{remaining,cause}` 且保留整组暂停令牌；成功后允许通过 `cancel()` 安全恢复原版消息入口。
- `upgrade_all_mir_or_rollback()` 为部分提交失败提供自动尝试逆序回滚的入口；能回滚时返回 `Reverted{rolled_back,cause}`，存在外部状态写入或安全点丢失时直接返回冲突且**绝不主动恢复 ingress**。批次同时持有目标 CodeImage 强引用，`resume_all()` 以 `Arc::ptr_eq` 验证每个执行器绑定的确实是同一个发布对象，而非仅比较版本号和 release ID。此方案是内存内批次恢复，不包含崩溃后的磁盘日志、集群原子提交或跨 VM 事务。
- 新增双 Actor 完整升级后逆序回滚、revision 单调前进及原始消息逻辑恢复，以及 Store 被外部升级后回滚 CAS 失败仍保持暂停的回归测试源码。
- **状态**：本轮全部是 GitHub 源码提交，尚未运行 Cargo 编译/单测；真实原生 DLL/SO 完整升级和 async/await Reactor 集成仍待后续开发。

## 2026-11-06 原生批量发布与失败逆向恢复（SRC）

- `PausedCooperativeUpgradeBatch` 新增 `unsafe upgrade_all_native_manifest` 与 `unsafe upgrade_all_native_manifest_or_rollback`：在同一组 Actor 暂停令牌下，对全部旧 MIR Actor 预验证新发布的 ActorPlan/CodeImage、添加式 Schema、签名描述符字段、`NativeCode` 存在性及原生 stackless symbol；只有全组预检通过才逐 Actor 切换到同一个 CodeImage 与原生 Handler 指针。各提交仍使用 ActorStore revision CAS，失败则继续持有整组暂停令牌。
- `rollback_mir_paused` 允许从已安装的原生 CodeImage 恢复到回滚凭据中记录的**旧 MIR** Handler：通过准确 installed CodeImage Arc、revision 及原 Actor 状态 CAS 检查；原生资源的释放在执行器锁外进行。不能把此能力理解成对任意原生旧版本的自动逆向更新。
- 自动尝试回滚路径在部分原生批次提交失败时恢复已切换的 Actor；如有外部变更，则 `RollbackConflict` 拒绝恢复 ingress。当前是内存进程内的批次恢复，不是跨节点一致性协议。
- 在 `CooperativeVmActor` 预检与 ActorStore 最终迁移提交处**同时**保留一个额外 revision 槽供回滚：当 revision 达到 `u64::MAX-1` 时禁止热更新，避免前向迁移成功但回滚计数溢出。
- 新增确定性注入第二个 Actor 提交失败的回归测试，验证第一位 Actor 已切换后自动恢复旧镜像、旧 Handler 和旧状态，revision 继续单调递增；补充原生库缺失、指纹错误在首个提交前被拒绝，以及模拟已安装 native 绑定后恢复原 MIR Handler 的测试源码。同步修正已有测试中旧 ActorPlan/Schema 与新 CodeImage 版本不匹配的问题。
- **认证边界**：这些 `unsafe` API **不会替上层验证发布签名、完整 DLL/SO 依赖树以及函数指针实际 ABI**。原生装载的阳性端到端用例尚未运行；Cargo 编译、单元测试及性能验收依照开发阶段约定暂缓。

## 2026-11-06 Stackless Actor 原生编译和 ARB 签名流水线（SRC）

- `ucellc actor-stackless-llvm-build INPUT.cer ACTOR VERSION OUT_DIR`：复用原有 recursive Actor lowering + 每个 Handler 的 LLVM stackless IR 生成，按数字 Handler ID 稳定排序后通过 Clang `-shared -O2`（非 Windows 加 `-fPIC`）直接链接一个平台相关动态库 `actor-stackless.dll/.so/.dylib`。每个 release 输出目录必须是新目录，不能覆盖以前已经发布的 CodeImage。生成的帧头、寄存器布局和 Actor 类型目录继续随产物保留。构建依赖用户环境提供 clang；当前未执行。
- `ucellc actor-arb-sign INPUT.cer ACTOR VERSION stackless PROJECT_DIR NATIVE_FILE TARGET KEY_ID PRIVATE_KEY_FILE COUNTER OUTPUT.arb`：新增 stackless profile；签名前**重新从相同 .cer 源码编译** ActorTypeContract、Handler 帧清单、初始状态、消息目录与类型目录，并与生成目录内的实际字节逐一核对。复用原有 Ed25519 ARB 签名，不另造容器格式。
- `ucellc-packager` 将 `native-frame-layout.txt`、`actor-type-directory.bin`、`actor-type-directory.sha256` 成对收纳为已签名元数据，强制目录 SHA-256 与文件内容一致；文件夹中缺失配套文件、文件被改写、类型清单与重新编译结果不一致均拒绝签名。ARB 同时签署原生动态库字节。
- 测试源码新增按数字 Handler ID 收集 LLVM 文件、拒绝空文件及超限 IR、签名后检查元数据条目、改写帧布局后拒绝源对照、篡改目录哈希后拒绝打包。
- **限制**：这些步骤并不自动完成 release manager 对 ARB 的信任根验证、全动态依赖闭包安全检查或 Frame ABI 的机器码证明；真实 DLL/SO 端到端调用、跨 Windows/Linux 构建兼容以及 Cargo/Clang 验收依约暂缓。

## 2026-11-06 ARB 验签到原生 Stackless VM Actor 装载桥（SRC）

- `ucell-release::stackless::prepare_signed_stackless` **独立于 GuestV1**：复用既有 ARB Ed25519 验签（keyring + 最低 release counter）、固定 target/ABI 检查和 `ImageCache::stage`；严格要求 `actor=... / version=... / profile=stackless` 的已签名顶层 manifest。
- 运行时用 Typed MIR `ActorPlan` **重新派生** 类型目录、消息目录、初始状态，以及每个 Handler 的原生函数符号、frame entry PC、step count、frame size/fingerprint、register slot、reply slot、state slot。逐字节比对签名元数据；拒绝重复 Handler ID、缺失字段、未知字段和越界/不一致布局。不能只相信 ARB 内签过名但与当前编译器不同的帧清单。
- 仅全部签名/类型/ABI 检查通过后才将 ARB 中的**唯一**原生代码条目暂存于受保护 ImageCache，并调用 `image_from_trusted_stackless_native` 创建 CodeImage；依次解析全部预期 `ucell_stackless_...` 符号。返回的 `PreparedStacklessRelease` 持有 CodeImage pin 和不可外部伪造的 Handler 描述符；其 `unsafe spawn_actor` 将已验证 Handler ID 与原生入口绑定到同一 VM Scheduler 的 `CooperativeVmActor`。
- `ucell-cache` 增加 macOS `.dylib` 签名原生条目的受保护暂存支持（原有 Windows `.dll` / Linux `.so` 保持）。
- 用户后续验收流程（命令格式示意，不代表已经执行）：
  ```bash
  ucellc actor-stackless-llvm-build counter.cer Counter 1 ./build/counter-v1
  ucellc actor-arb-sign counter.cer Counter 1 stackless ./build/counter-v1 ./build/counter-v1/actor-stackless.so x86_64-unknown-linux-gnu my-key /secure/signing-key.seed 1 counter-v1.arb
  ```
  运行端从受信任的 Ed25519 keyring、明确的最低 release counter、目标平台、ActorPlan 和受保护缓存调用 `prepare_signed_stackless`，再通过返回的 `PreparedStacklessRelease::spawn_actor` 启动 Actor。运行时不要直接载入项目目录内任意未验签的 DLL/SO。
- 补充签名有效但 Handler frame size 被改写仍拒绝加载的测试，以及完整帧槽布局比对的测试源码。
- **仍需验收与加固**：系统动态链接器在装载时可能执行构造器；ARB 签名仅确认证书授权的内容，不能自动认证 DLL/SO 的间接系统依赖或保证原生代码内存安全。目标目录和所有父目录必须对非受信任写者不可写；实际 Linux/Windows/macOS 动态库加载、跨版本 schema 热迁移与端到端性能测试尚未执行。进程内方案不引入 SQL、数据库事务或运行时 WAL。

## 2026-11-06 已验签 Stackless 原生发布与多 Actor 热更新的直接衔接（SRC）

- `PreparedStacklessRelease::upgrade_paused_group(&mut PausedCooperativeUpgradeBatch, Arc<ActorPlan>, handler_id)` 将**从同一份已验签 ARB** 生成的 CodeImage 和 Handler 描述符直接交给底层原生分组升级器。调用方无需、也无法通过此封装混搭另一个动态库 CodeImage 与其他发布的 frame descriptor；未知 Handler ID 在开始任何提交之前拒绝。
- 在整个暂停批次中，原生升级沿用完整的 ABI、符号、Schema、CodeImage 和发行身份预检；在部分提交失败后尝试逆序恢复旧 MIR 状态与执行入口。只要回滚发生冲突，就保留整个批次的暂停令牌，不自动开放邮箱。
- `prepare_signed_stackless` 新增拒绝 `code_version=0` 与 `release_counter=0`，避免不具备正向发布身份的原生 CodeImage 进入动态加载。旧 Actor 的单调版本比较依然由 `CooperativeVmActor` 升级预检/ActorStore 最终 CAS 维护。
- 新增经过验签发布对象封装后仍拒绝未知 Handler 的负向测试；断言原 Actor CodeImage、状态 revision 不变化且可取消整组暂停。
- 新增 `examples/vm-actor-bridge/src/bin/signed_stackless.rs`：明确读取用户提供的 **32 字节 Ed25519 公钥**、签名 ARB、目标平台与本地 `.cer`，在受保护的 `ImageCache` 中验证装载，然后利用 `PreparedStacklessRelease::spawn_actor` 在 VM 上执行示例 `Counter.Put(u64)`。示例不内置私钥或测试用公钥。后续可用 `cargo run -p ucell-vm-actor-bridge-demo --bin signed_stackless -- SOURCE.cer Counter VERSION RELEASE.arb PUBKEY_RAW_32 KEY_ID TARGET native/actor-stackless.so CACHE_DIR 7` 进行端到端验收（目前没有执行）。
- **重要限制**：本轮仍是源码开发，尚未运行 Cargo 编译、单元测试或实际原生 SO/DLL 端到端验收。实际运维调用仍需保证 Ed25519 信任根、目标平台、最低 release counter、所有动态依赖的可信来源及受保护加载路径。该机制是进程内分组协调，并非跨节点原子事务。

## 2026-11-06 VM-owned source async/await 与 I/O Reactor 接入（SRC）

- 新增 `crates/ucell-nested-vm/src/vm_async_service.rs`，`VmAsyncService::attach(&Vm,capacity)` 使用 **当前 VM 的 SchedulerHandle** 创建容量受限的 `WaitRegistry`，由统一 Service 持有 `AsyncWakeTask` 的强引用和原始 CodeImage pin，**不产生新线程**，等待 RPC/IO 时不占用 Scheduler worker。
- Service 通过 `Vm::register_shutdown_hook` 挂接真实 VM 生命周期：在 Scheduler 停止前先关任务准入，调用 `AsyncWakeTask::abort_on_vm_shutdown` **同步**将等待中的 Frame 完成为 `Failed(Cancelled)` 并清理 WaitTicket，最后关闭 WaitRegistry。不能仅依靠向 Scheduler 排队取消事件，因为 VM 紧接着会停止 worker。对于正在执行当前时间片的 Frame，该操作通过状态锁串行化完成。手动 `close()` 幂等；已进入外部传输的 RPC 不能保证回滚副作用，不运行 Guest cancel glue。
- `start(code,plan,instance,parameters,namespace,timeout)` 为所有源级 Async Frame 提供统一的 Host Admission。使用容量上限和严格递增的 u64 namespace（单一 high-water mark，O(1) 内存），避免等待任务完成后快速复用 namespace，从而误接外部晚到 RPC 的 ABA。提供 `take_effect`、`cancel`、`take_finished` 显式转移异步效果与终态结果；**不得提前销毁 WAITING 帧**。
- `poll_reactor(&OperationTable,Instant,max)` 非阻塞地提取 **已由 OS 确认完成** 的 I/O 结果，并调用 WaitRegistry 的 Deadline 过期扫描；`try_complete_effect` 通过 namespace 与真实 WaitTicket 双重匹配再调用 `try_complete_rpc_ticket_owned`。背压时按原始字节返回拒绝结果给 Host 保管/持久化，**禁止重跑已提交外部 RPC**。
- 新增跨 VM Scheduler 的 source-level await/reply/恢复测试，VM shutdown 拒绝新任务、namespace 重放拒绝、Timer deadline 唤醒、两个不同来源错误 ticket 回包隔离。仍然是源码回归用例，**本阶段未运行 Cargo/单元测试**。
- **待推进**：`ucell-io` 的 OS epoll/kqueue/IOCP 专用完成后端要继续适配并确认最终完成 ACK；`AsyncWakeTask` 目前主要实现源级 RPC await，通用 I/O wait 与 native LLVM Frame 的 await/wake 尚需同一个生命周期协议承接；持久化外部结果/崩溃恢复不能由本进程内 Service 独自保证。

## 2026-11-07 Actor-scoped async/await 的热更新隔离（SRC）

- 新增 `VmAsyncService::start_for_actor(&CooperativeVmActor, ...)`：在建立 `AsyncWakeTask` 前先取得**对应 Actor 的 `ActorWorkGuard`**，再捕获该 Actor 当前 `CodeImage` 并作为 Frame 原始版本的 pin。由服务自身的 `TaskEntry` 持有租约，避免异步任务停在 `await` 时，单 Actor / 分组 CodeImage 热更新误判为真正静止。
- 严格语义：源级 Frame 完成后仍保留 Actor 租约，直到 Host `take_finished` 回收其终态结果；宿主不得先允许旧异步状态写入新版本 Actor。手动 Service close / VM Shutdown 会同步取消 Frame 并在服务内部锁外释放全部 Actor 租约，允许 Actor 正常进入结束/安全点流程。结果在 Service 关闭后仍可通过 `take_finished` 读取。
- `ucell-scheduler::SchedulerHandle::same_scheduler` 比较底层 `Arc<Shared>` 身份。Actor-scoped await 在申请租约后核对 Actor Driver Scheduler 与 Service 所属 VM 相同，否则以 `WrongScheduler` 拒绝；仅比较 Actor ID、worker 数或版本号不能保证同一 VM。零 namespace 在申请工作租约之前直接拒绝。
- `VmAsyncService` 内部任务表由 `Arc<AsyncWakeTask>` 扩展为 `TaskEntry{task,actor_lease}`，原有不绑定 Actor 的 `start` 保持兼容。启动失败、终态结果回收、关闭时的外部工作租约均在 service mutex **外**析构，避免 Actor exit 通知回调重入导致死锁。
- 新增源级 await 阻止暂停安全点、终态回收后放开、Service close 释放并保留 Cancelled 结果、错误 VM Scheduler 拒绝并无租约泄漏、namespace=0 快速拒绝等测试源码。
- **仍需完善**：Native LLVM 续体的 syscall/await lowering 和真实 epoll/kqueue/IOCP 提交尚未完备；现有接入实现的是 `AsyncWakeTask` 源级 continuation 与 Actor 生命周期之间的租约隔离，不等于 Native Handler 的 I/O await 已端到端通过。尚未执行 Cargo 编译和回归测试。

## 2026-11-07 可撤销 Actor Await 与热更新安全点（SRC）

- `VmAsyncService::revoke_and_reap(namespace)` 提供独立于 Scheduler 的**同步撤销**：与已运行时间片串行化，主动结束指定源级 Frame 为 `Failed(Cancelled)`，收回其 WaitTicket、终态结果与对应的 ActorWorkGuard；Actor 工作租约一律在 Service 状态锁外析构。它不会、也不能撤回已开始提交的第三方 RPC 副作用，宿主必须用原始 correlation ID 单独处理不确定结果。
- `revoke_paused_actor_waits(actor,&ActorPause)` 只接受属于目标 Actor 同一 mailbox 的有效暂停令牌，限定相同 Scheduler 域；先在 VM Service 状态锁内快照该 Actor 所属所有 namespace，再在锁外逐个同步撤销并返回每一项结果，不影响同一 VM 内其他 Actor 的独立源级等待。暂停入口阻断后续 `try_begin_external_work`，避免撤销期间新的 Actor await 被接纳。
- 已添加**两个并行旧 Frame**分别阻止 Actor 安全点的测试：撤销一个后仍不能升级，全部撤销后才能到达 quiescent。补充错误 pause token、另一 Actor 未受影响、晚到已提交 RPC 被拒绝的回归测试；增加完整 V1 Actor await → 暂停 → 撤销 → V2 MIR 状态迁移与 Handler 切换 → 同一 Actor 恢复收件的集成测试源码。
- `take_finished` 仍是非破坏性完成路径（等待中的 Frame 不可误回收）；计划中要继续对接真实 OS I/O cancellation ACK 与 LLVM native Frame 的原生 await/wake，不能把源级 RPC await 的完成当作已完成平台 IOCP/epoll/kqueue 实现。
- **验证状态**：只提交代码与测试源码，尚未执行 Cargo 构建或测试。跨进程、分布式的异步效果恢复及 crash durability 不在当前进程内运行时保证内。

## 约束与架构边界

1. **语言核心绝不依赖 SQL / PostgreSQL / 远端数据库 / 外部权威租约。**
   默认单进程 Actor、消息传递和热更新在本地独立完成。任何数据库只是未来的可选标准库驱动。
2. 不以强持久化 Actor 为默认模型；磁盘日志、集群一致性及网络容错不阻塞核心编译器/运行时演进。
3. 原生可执行代码版本不可就地覆盖，必须以显式 CodeImage/ABI/版本身份加载、保留和回收。迁移失败必须保留旧 Actor 状态与旧代码的可用性。
4. 以严格类型检查、确定性编译、内存安全和消息一致性为性能优化前提；不通过牺牲正确性获取单点 benchmark QPS。
5. 当前阶段按要求**只实现源码并补测试用例，不执行编译、CI 或性能基准**。这不代表功能已经验收；进入稳定里程碑后必须完整执行。

## 2026-11-03 复审纠偏：先端到端正确性，后扩大特性表面

详见 [复审报告](REVIEW-2026-11-03.md)。本文件已有的 `[x]` 仅代表**已提交实验性源码**，绝不代表编译、单测或跨平台验收完成。

开发顺序调整：先消除必然失败的 backend 测试与入口分歧，再统一 `.cer -> HIR -> Typed MIR -> LLVM` 的类型和控制流语义，然后让 Actor/async 真正走这条编译链，最后完成 CodeImage 与 Actor 的端到端热更新。禁止仅凭微型资源限制或文档追加宣称里程碑完成。

**下一阶段阻断项：**

- [ ] 建立 compiler CLI 的单文件/多文件正负例矩阵；当前仅源码，不视为通过
- [ ] 通过真正的 Cargo 构建与测试，并对 LLVM IR 使用 verifier、clang 和可执行断言（目前按历史约束暂不执行）
- [ ] 贯通 `u64` 全范围常量、混合 unit/标量/Option/Result 调用和完整 SSA 模式匹配
- [ ] Actor/async 与静态模块/LLVM 的统一类型与原生 Handler ABI
- [ ] 热更新从 signed CodeImage 准入、Actor quiescence、状态/路由迁移直到失败回退的真实集成测试

## 优先级 P0 — 编译器与语言完整性

- [x] .cer UTF-8 词法分析，数字字面量，标识符与注释（当前原型）
- [x] AST：函数、Actor、状态字段、if/while、有限标量 match、async/await（当前原型）
- [x] HIR 基础类型检查、模式匹配穷尽性、所有权/effect 早期诊断
- [x] 本次：非 unit 函数全路径 return 证明，checked 2/8/10/16 进制常量及坏字面量拒绝
- [~] 函数级泛型：已提交 `fn id<T>(x:T)->T` 解析、闭世界 i64/u64/bool 类型实参推断、最多 256 份原生单态化函数；**新增浅层泛型 `Option<T>` / `Result<T,E>` 签名、参数与返回类型递归替换，以及 `Some/None/Ok/Err` 构造器的上下文推导**。可生成独立的具体 Tagged MIR/LLVM 函数签名；保留 built-in Scalar/Integer/Bool 约束。**递归嵌套 `Option/Result` 的类型树单态化现已提交**（包含最大 16 层、构造器上下文推导），但原生 Tagged ABI 仍只接受浅层聚合；完整 trait/约束体系、显式泛型参数、Actor/async 泛型仍待开发。所有改动仍为 SRC，未编译验收
- [~] `Option<T>` / `Result<T,E>` / 后缀 `?`：受限同步 Typed Tagged MIR/LLVM 已支持浅层 Sum 参数、显式类型局部变量和 `?` 早返回；SSA 验证拒绝未定义及跨分支值；**本轮新增同一 LLVM image 内标量 i64/u64/bool 和浅层 Sum 函数混合返回/调用 ABI**，涵盖本地函数与静态多文件公开函数。**尚未编译/执行验收**。**同步 unit 函数与 shallow Sum / 标量在同一 LLVM image 内的混合调用已增加源码实现**（`CallUnit`/`ReturnUnit`、`call void`/`ret void`、unit main；未执行）；**浅层 Sum 的闭世界单态化已提交源码**；嵌套 Sum、动态/跨独立代码版本泛型 ABI、FFI、Actor/async、所有权/析构仍待做。
- [~] 嵌套 Option/Result **递归 Typed MIR 与 LLVM 原生执行子集（SRC）**：已具备递归 ValueShape / Value / 类型描述符与规范化编码。新增独立 `ucellc-mir::nested`：严格类型的 SSA Reg、同步签名、常量/Some/None/Ok/Err 动态构造、Checked Test/Extract、函数间传参与返回、`if` 的 Phi 合流、穷尽 `match`、CFG 支配关系及签名一致性验证；新增 `ucellc-llvm::nested_llvm` 通过 `[N x i8]` 生成私有递归聚合原生代码，并由 `emit_ir` 按嵌套类型自动分派；保留浅层 Tagged ABI 不变。嵌套载荷提取前动态检查标签，代码生成限制每值 256 字节与每函数 25 万行 IR；包含 `examples/tagged-native/nested-dynamic.cer` 和未执行的正负例测试。**本轮新增受检 i64/u64 算术、比较、bool 短路、while 循环（头部/退出 Phi、break/continue）和词法块作用域**；新增 `examples/tagged-native/nested-loop.cer` 及未执行的正反回归源码。仍只覆盖受限同步源码和显式局部类型，不支持完整通用表达式、Actor/async/FFI、所有权/析构或跨 CodeImage 热迁移。所有新源码仍是 SRC，未编译/LLVM verifier/执行验收。
- [~] module/import：已提交同步标量模块的安全本地 DAG 解析、pub 可见性、跨文件符号改名和 `ucellc check-project / emit-project-llvm / build-project`（源码未验收）；Actor 跨模块、结构体、增量编译和版本化 ABI 待做
- [ ] 借用/生命周期/跨 await 的严格所有权验证（当前仍是保守 AST 扫描）
- [ ] 完整控制流 MIR、异常和错误返回、类型特化与 LLVM 原生代码生成
- [ ] 稳定诊断 span、错误恢复、覆盖所有负例的编译器回归测试

验收：可实际编译执行多文件 .cer；泛型和 Result<T,E> 跨函数正确；类型错误含来源位置；生成原生 LLVM 代码而非强制运行解释器。

## 优先级 P1 — Actor 与高并发 Runtime

- [x] M:N work-stealing 线程调度、每 Actor 唯一执行 token、bounded mailbox
- [x] 监督策略、退出监视、tag-indexed selective receive（现为源码原型）
- [x] 本次：`ucell-mailbox` 从全局 BTreeMap 改为双链全局 FIFO + 标签索引，常见发送/按标签/按最早接收预期 O(1)，并增加非阻塞选择性接收与单锁批量出队
- [~] **递归 Actor 状态与消息类型契约（SRC）**：新增 `ucellc-actor::nested_contract`，从 .cer Actor 的稳定 @id 生成确定性的状态 Schema、消息 Catalog、完整递归类型目录与 SHA-256 摘要；嵌套 Option/Result 通过带精确类型身份的规范字节载荷接入 UCELWIRE/UCELRESP，验证请求/响应 ID、非法标签和同大小异型载荷；支持类型化状态读取、整体校验后返回新状态补丁、严格同类型的增量迁移与旧消息适配。CLI 新增 `actor-type-contract` 元数据导出，示例与协议说明见 `docs/ACTOR-RECURSIVE-CONTRACT.md`。**尚未接入同步/异步 Handler 原生执行或 CodeImage 强制签名绑定，不属于完整 Actor 原生消息 ABI；没有执行验收。**
- [~] **递归 Actor 同步原生 Handler 桥（SRC）**：新增 `ucellc-actor::nested_guest_llvm` 将受限只读 `state.field`/Handler 参数转换成递归 Typed MIR/LLVM 原生函数，新增 `nested_llvm::emit_library_ir` 无 `main` 的库编译模式；使用仅有 `ptr/i32` 的 C ABI 缓冲桥连接原生聚合和 Rust GuestV1，在调用前后校验精确递归类型、长度和返回载荷；同一 cdylib 生成 `actor.ll`/Rust Guest 桥/Schema/Catalog/类型目录，CLI 新增 `actor-nested-llvm-generate` / `actor-nested-llvm-build` 和 `examples/actor/recursive-native-readonly.cer`。**新增事务化多输出**：通过 `nested::lower_with_captures` 在所有 return 分支捕获状态的实时 SSA 寄存器，`nested_llvm::emit_library_ir_captured` 从单次执行返回 `{reply?,state1,...}` 私有 LLVM 结构，C 指针桥把结果写入 Guest 专用暂存缓冲；Guest 解码和检查所有状态字段及回复之后才创建新状态，失败时不会直接改写 Host 原状态。新增 `recursive-native-transaction.cer`、unit Handler 和分支回归源码。**本轮新增受检 i64/u64 运算与 bounded while**：Actor 专用 `recoverable` LLVM 返回增加 `i1` 成功标志，溢出/除零/错误标签/预算耗尽返回失败而不调用 `llvm.trap()`；每次 Handler 调用传入独立 `u64 fuel=16,384`，在每个基本块的 Phi 后递减，耗尽不提交状态。现已支持简单 `state.field += 1` 等复合赋值和循环回边 SSA，示例 `recursive-native-budgeted.cer`。**这不是可以续跑的抢占式调度**，仍拒绝 async、任意 helper/外部副作用、跨 Actor 原子事务、跨版本签名/热更新，**仍未编译、执行或验收**。见 `docs/ACTOR-RECURSIVE-NATIVE.md`。
- [~] **递归 Actor 可续跑 Typed MIR 执行器（SRC）**：新增 `ucell-nested-vm` crate，将已验证的递归 Actor Handler MIR 解释执行为显式可暂停的栈无关 SSA 状态（基本块、指令游标、Phi 前驱、寄存器）；执行片用尽后 `Poll::Yielded`，M:N `Runnable` 后续从原游标继续、绝不重启 Handler。任务固定 `Arc<CodeImage>` 旧版本引用并持有唯一 Scheduler 入队令牌、取消标志；限制单帧 2048 个寄存器 / 128 KiB inline 布局。通过 `nested_guest_llvm::lower_actor_plan` 复用 Actor Handler 语义、`ActorPlan` 严格校验参数、`ActorStore` 在同一 Actor 锁内完成单调 revision 检查和下一状态/回复一次性消费/提交，拒绝陈旧的并行执行结果。新增 `examples/actor-resume-demo` 和 `docs/ACTOR-RECURSIVE-RESUME.md`。**这是原位、进程内 MIR 续跑，不是 LLVM 机器码续体，也不支持持久化/跨进程恢复；LLVM 原生耗尽预算仍返回失败。** 不支持外部调用/FFI/await/持久化日志/跨 CodeImage 移帧/强签名验证，测试源码未执行。
- [~] **递归 Actor LLVM 原生 Stackless 续体（SRC）**：新增 `ucellc-llvm::nested_resume_llvm`，把经 `nested::verify` 的受限无外部调用 Actor CFG 拆成基本块 Entry/Phi、单操作、终结步骤，生成 `ptr frame / ptr fuel -> i32` 原生 C ABI；帧保存 PC/前驱/规范化 SSA 寄存器、已固定 CodeImage 的版本/发布 ID 与函数布局指纹，耗尽预算返回 Yielded 并保留执行位置。新 `NativeFrame / NativeTask` 在 Host 内持有 CodeImage pin、逐字段验证输出并接入 M:N Scheduler；`ActorPlan::start_native` 和 `ActorStore::commit_native` 共享严格类型校验及状态 revision CAS。CLI 新增 `actor-stackless-llvm-generate` 导出每 Handler 的 `.ll`、frame-layout、初始状态与精确类型目录。见 `docs/ACTOR-NATIVE-STACKLESS.md`。**这是 LLVM 原生可续跑状态机的源码生成和 Host 桥接，尚未真实 clang/LLVM verifier/动态库/签名加载/运行验证；不能宣称机器码实际跑通。** 帧仅在同一已 pin CodeImage 内有效，外部 I/O、签名目录强制绑定、可持久化 checkpoint 和跨版本 PC 迁移尚未实现。
- [~] **Actor 请求去重与幂等重放（SRC）**：新增 `ucell-nested-vm::actor_dedup`，对每 ActorInbox 的 Request ID 建立有界、过期可清理的 Pending/Completed 索引；指纹绑定 Actor 精确类型目录、稳定 Handler ID、完整规范化递归参数和原 CodeImage 发布身份，重复执行中请求直接合并，已完成请求在 TTL 内可重放 UCELRESP（含 128-bit correlation ID 和错误隐私）。批量请求先一次性检查 ID 冲突、类型和容量，失败整批返还原对象；达到容量时背压而非驱逐未完成任务；和现有 ActorStore revision CAS 一起防止同一输入在保留期内重复更新状态。见 `docs/ACTOR-REQUEST-DEDUP.md`。**仅进程内有限 TTL 幂等，尚无持久化 Exactly-Once、重启重放日志、跨发布/跨节点去重和网关鉴权绑定；测试源码未执行。**
- [~] **Actor 异步 I/O / RPC / Timer 等待唤醒（SRC）**：新增 `ucell-nested-vm::wait_registry`，对递归 Actor 续体提供有界非阻塞等待注册（`WaitSource::Io(OpToken {slot,generation})` / Rpc(u128) / Timer(u64)）、不可回绕的一次性 WaitTicket、CodeImage pin 和单次唤醒；OS 最终确认的 `ucell-io::ConfirmedCompletion` 在旧 native callback pin 作用域内完成通知，绑定原 CodeImage 版本及 release ID，取消后的 OS ACK 不会错误地产生业务成功。等待期间不占 Scheduler worker；完成、取消或定时器到期后才入队，Scheduler 停止时仍保留可领取事件。定时器按带 tombstone compaction 的 deadline heap 和有界单轮预算处理；RPC 单条限制 1 MiB、全表未领取回复默认 8 MiB（可调至 64 MiB），有界等待票据容量 65536。 与现有 `OperationTable::try_take_ready_async` 接入 `drain_confirmed_io(max)`，每轮最多分发 4096 条 OS 最终确认的完成事件，按原 Token 返回 Scheduled/Deferred/UnknownSource/WrongImage 等结果；添加并发重复完成、内核取消、旧 generation、错误 release、Scheduler 失败及保留 pin 的源码回归。见 `docs/ACTOR-ASYNC-WAIT-REGISTRY.md`。**此注册表仍是 Host 事件唤醒基础层：受限 `.cer async fn` 已通过另行新增的 `AsyncWakeTask` 连接并使用 RPC 等待，但递归 Actor Handler 的泛型/Option/Result 状态跨 await、自动真实 I/O 提交及生产级 Linux/Windows 验收均未完成；源码测试未运行。**
- [~] **源级 `.cer async fn` 的等待票据与续体恢复（SRC）**：新增 `ucell-nested-vm::async_wake::AsyncWakeTask`，直接使用现有 `ucellc-continuation`、`ucell-async-vm::PlanMachine` 和 `ucell-coro::Frame`，在源语言 `await` 停止执行时注册完整 RPC 关联票据，原 continuation 释放 Scheduler worker，RPC 回复/超时/取消一次性唤醒并从原状态继续。单次 effect 意图仅允许 Host 领取一次，关联 ID 用 Actor namespace 高 64 位加本 instance request ID 低 64 位防跨 Actor 冲突；超时后不再向外暴露待发送效果。新增 Canonical Waiting Checkpoint 信封，将 CodeImage 版本/release ID、Actor namespace、原关联 ID 和原 PlanMachine 指纹绑定；恢复入口只能等待原回复而不能重发副作用。跨相同 WaitRegistry 的并行恢复通过 DuplicateSource 拒绝。新增 `examples/actor-async-wake-demo` 连续两个 await 的源码示例，WaitRegistry 新增 `try_complete_rpc_owned`，在 BufferFull 等入口错误时返还原始 reply Vec，避免丢失响应。见 `docs/ACTOR-ASYNC-AWAIT-BRIDGE.md`。**不是递归 Actor Handler 全类型 await，也不是原生 LLVM 自动 I/O/签名 CodeImage 认证；没有运行 cargo、demo 或真实 I/O。**
- [ ] Actor 分层优先级与公平调度、选择性接收的编译器模式规则、减少邮箱锁竞争
- [ ] 运行时抢占/预算检查、长原生调用隔离、suspend/resume 与取消的资源清理
- [ ] 事件驱动异步 I/O：Windows IOCP / Linux io_uring 或 epoll，背压与 socket 所有权
- [~] **Actor 检查点、兼容热更新、按 Handler 索引邮箱（SRC）**：新增 `Machine/NativeFrame` 的带类型与 CodeImage 版本身份的有界检查点导出恢复；`Task/NativeTask` 支持停靠、一次性导出，`ActorInvocation` 的 Ticket 绑定 Handler、Actor 状态快照和 revision；`ActorStore::upgrade_additive` 在同一锁内原子迁移 Schema/状态/类型目录及当前 CodeImage，并拒绝旧任务提交；`ActorStore::export_snapshot/restore_snapshot` 持久化已提交状态的规范版本化字节。消息运行时新增 `ActorInbox`，复用已有 `ucell-mailbox` 索引队列实现选择性接收、公平连续处理上限、容量背压、串行 Handler/原子提交、请求 deadline/取消及热更新旧消息拒绝。实现与限制见 `docs/ACTOR-CHECKPOINT-HOTUPGRADE.md`、`docs/ACTOR-SELECTIVE-INBOX.md`。**仍为 SRC 未运行验收；快照 SHA-256 不提供认证、持久可靠防回滚和跨 CodeImage 迁移仍未完成。**
- [ ] Arena/对象池/region/引用共享消息、跨 Actor 所有权和内存安全的完整保证
- [ ] 监督树规模化与 actor 生命周期、内存泄漏/竞态的可重复并发测试

验收：Actor 唯一消费与无唤醒丢失；大量 Actor 的内存上界、负载均衡、选择性接收 FIFO 正确性，跨 Linux/Windows 的真实 I/O 验证。

## 优先级 P2 — 单文件产物和热更新

- [x] 原型：签名 ARB、版本化 CodeImage、原生动态库装载、版本持有
- [x] 原型：Actor 状态快照、版本号绑定、邮件箱串行迁移和 old image 保留
- [ ] 明确定义单文件构建：本机原生 code + schema + stdlib 元数据 + 资源的完整签名包
- [ ] 常量时间新入口选择与旧帧留存，禁止悬挂函数地址和未结束回调提前释放
- [ ] Shadow state 验证→切换→回退的事务化时序；已启动 continuation 的安全生命周期
- [~] Actor 状态升级、兼容规则和热迁移失败回退；已新增 `ActorStore::upgrade_additive` 的单锁 Schema/状态/修订版本/CodeImage pin 原子提交，失败保留旧状态，旧续体不能覆盖新版本；迁移期间严格消息顺序、签名装载和跨节点一致性仍待完成。
- [ ] Windows DLL 占用缓存、Linux dlopen/dlmopen 限制与依赖库隔离的跨平台验收

验收：不中断其他 Actor 热升级；保留旧执行帧，卸载时无悬挂指针；迁移失败不损坏旧状态。

## 优先级 P3 — 性能

- [ ] 减少跨 Actor 消息拷贝，零拷贝/引用不可变缓冲与小对象内联
- [ ] 热点调度器和邮箱预分配、缓存局部性、原子操作和公平性优化
- [ ] 高效函数 ABI、inlining、escape analysis、专用内存分配器策略
- [ ] LLVM 优化等级与 LTO/PGO、原生编码 vs 异步状态机成本
- [ ] 分场景基准：1/10/100 万 Actor、消息吞吐、p50/p99、内存、热更新时间

验收：固定环境、可复现 benchmark；每项改动有安全回归和跨平台性能证据，避免仅优化 hello world。

## 优先级 P4 — 标准库与生态

- [ ] 集合、字符串、数值、时间、任务与结果处理
- [ ] 文件系统与 I/O、TCP/UDP/TLS、HTTP、WebSocket 与异步网络接口
- [ ] FFI/C ABI/NIF/Port、多平台加载、panic/error 边界
- [ ] 标准包管理、模块缓存、依赖锁文件和源码映射
- [ ] 数据库只作为**可选库/驱动**，禁止反向侵入 Actor runtime 和基础语言工具链

验收：跨平台标准库、清晰资源所有权、错误语义、可安装发布及稳定 API。

## 本次方向调整的具体变更

- 已从分支删除 `crates/ucell-postgres-authority` 和 `crates/ucell-provider-sql` 两个纯 SQL 集成 crate 及对应 SQL 文档。
- 未删除可独立工作的 `ucell-runtime`、`ucell-scheduler`、`ucell-mailbox`、`ucell-app`、`ucell-code-lifetime` 等语言核心 crate。
- 之前实现的强持久化 inbox / owner-fence 等可选代码暂保留为孤立实验性子系统，**暂停其产品化**，不再把数据库或集群恢复前置到主线。
- 当前开发检查点以本文和 `docs/CHECKPOINT.md` 为准；旧 Git commit 保留作为审计历史，但不决定未来优先级。


### 本批 P0 增量（源码待验收）

- `fn f<T: Integer>(x:T)->T` 等内建约束已打通解析与标量单态化；支持 `Scalar/Integer/Bool`，拒绝未知约束和不合法实例。**用户自定义 trait/泛型聚合、where 子句待做。**
- 从函数返回类型、局部类型、调用形参、其他实参推断泛型类型，包含嵌套调用和无符号正整数常量；不偷偷把非字面量 i64 转成 u64。
- 标量 MIR/LLVM 增加 `CallUnit` / `call void`；跨模块公开 unit 函数可以调用，但 unit 不能冒充值。
- 多文件 LLVM 符号名采用长度前缀防碰撞编码；模块 ABI 仍是实验性约定。
- 严格保持 **无 SQL 核心依赖** 和本阶段 **只提交源码测试、暂不执行编译/CI** 的约定。


### 本轮新增 P0：混合调用、分支汇合和标量 match（源码尚未验收）

- 单个原生 LLVM 编译单元可同时存在返回 `i64/u64/bool` 的函数与浅层 `Option/Result` 的函数，所有直接调用按单个被调函数的真实返回类型生成 ABI；静态多模块公开函数亦支持。不允许隐式把 Sum 当 Scalar，标量返回函数内的 `?` 必须拒绝。
- Tagged MIR `if/else` 支持无返回的分支在后续汇合，保持词法作用域和 SSA 寄存器可用性验证；不支持反向跳转或动态 Phi 写入。
- Tagged MIR 新增受限的**标量模式匹配**：布尔穷尽分支，整数 + wildcard，重复模式/非穷尽/不匹配类型拒绝；实现前向 CFG 条件分支与后续汇合，并有 LLVM 正反例测试源码。
- **未完成：** `Some/None/Ok/Err` 模式解构、带绑定的嵌套类型模式、泛型 ADT、所有权析构、完整 SSA Phi、Actor/async Tagged 运行时和跨独立 CodeImage 热升级 ABI。所有本轮源码均未编译、执行或 CI 验收。


### 2026-11-02 跨阶段源码进展（未经编译验收）

- P0：代数模式匹配 AST 扩展后，补齐标量 MIR、静态模块链接、
  泛型单态化、异步 MIR、Actor async 源码重写和 continuation 指纹的
  非 Copy 类型兼容。尚未实现泛型 ADT/完整所有权。
- P1：调度器入队与停止边界串行化、关闭后队列回收、
  工作线程/定时器自我关闭不再 join 自身。完整抢占、IOCP、规模化
  内存测试和真实调度基准仍待实现。
- P2：CodeRegistry 新增原子 compare-and-activate；升级协调器
  记录并钉住旧 CodeImage，默认发布失败可 CAS 回退。VersionedCell
  新增基于同 Actor 身份和修订号的单步状态检查点回滚。
  **尚无整个 Actor 集合/分布式发布的事务回滚。**
- P3：内存池缓存字节改为 O(1) 计数，分配/清零移至锁外；
  尚无真实性能数据。
- P4：共享表采用每表随机哈希分片并新增安全的 clone-out 读取；
  标准库完整性、包管理和 FFI 验收仍待推进。
- 本批只提交源码和测试，不执行编译/CI/性能验收，SQL/PG 仍非核心依赖。


### 继续推进 P0—P4：进程内升级一致性与底层容量（待验收）

- P0：`ucell-schema` 提供非分配的精确规范编码长度计算，Schema 迁移字段查找由线性重复搜索改为构建索引；与已有 `.cer` 原生编译实现的集成仍待验证。
- P1：运行时关闭弱 Actor 注册表、统一消息丢弃和 Exit 事件已经有源码实现；抢占式任务预算、I/O Reactor 与性能验收仍缺。
- P2：自定义状态转换移到 Actor 锁外，状态变更 CAS 冲突时不提交；多 Actor 加法式升级及检查点恢复支持同进程批量原子提交，失败时整体拒绝。分布式事务、外部副作用补偿、跨 Actor 异步 continuation 迁移尚未实现。
- P3：内存池解决零容量缓存无界增长；候选状态的编码预算统计不再分配临时序列化字节数组，默认批量候选状态的规范字节上限为 64 MiB（不等于迁移全过程实际堆内存上限）。
- P4：编排接口、网络/时间/集合/文件与 FFI 标准库仍需进一步完善。
- 本轮 **只提交源码和测试用例**，没有执行编译、CI、单元测试、运行环境验收或性能测试，也不引入 SQL/PG 核心依赖。


### 热更新阶段推进：镜像生命周期双向保护（仅源码）

- 镜像从预检到提交持有显式 `staged` pin，避免未激活时被并发回收；回滚时旧版本 `previous` pin 保证仍可切换回原代码。
- 版本暂存失败/版本提交完成后释放原生镜像时，不在升级协调器锁内执行析构回调，规避回调重入引发的自锁。
- `try_stage_pinned` 和多 Actor 状态批量检查点/回滚仍需 Windows/Linux 编译验证、故障注入、异步执行帧集成与多节点一致性检验，当前不得声称生产可用。


### 2026-11-02 P2 代码发布世代号进展（仍待实际验收）

- CodeRegistry 版本默认入口具备 `(version, epoch)` 条件切换接口；升级协调器预检、激活、失败回滚及成功提交均检查准确的发布世代，防止 A→B→A ABA 造成错误覆盖。
- 保留旧 API 的兼容行为，建议热更新编排只调用严格的 `activate_if_snapshot`。
- ABI 兼容性审核、版本回收策略、原生代码卸载时机、运行中 Actor/continuation 安全点以及跨机器发布仍未生产验收；本批全部仍为未执行测试的源码与回归用例。


### 本轮 P0/P2 源码完善（未验证）

- P0：Tagged MIR 新增变体载荷控制流证明。仅依赖类型正确不足以安全读取 `Some/Ok/Err` 载荷；现在验证器把构造标签及分支真/假边上的证明沿前向 CFG 传播，在 join 处求交，拒绝所有路径无法证明标签正确的 `Payload`。
- P2：Actor Handler panic 和返回值无效时，将回调载荷析构移到状态锁之外。被后继发布覆盖的升级协调器可经 `abandon_superseded` 释放旧/新代码版本 pin 并退出，但不声称能够撤销外部副作用或已执行的 Actor 迁移。
- P2：默认入口切换世代号耗尽时失败保持原默认不变，新增回归用例。
- 尚欠：完整泛型 ADT、所有权/Phi、Actor 抢占与异步 I/O、跨节点热更新协议及真机验收。测试均为源码用例，未实际执行。


### P1 调度器：异常隔离（待验收）

- Work-stealing worker 对用户 `Runnable` 的 Rust panic 新增任务粒度 `catch_unwind`，丢弃异常任务并保留执行线程，使不相关 Actor 任务可继续处理。
- panic payload 在锁外析构，增加析构回调重新向调度队列入队的回归测试源码。
- 尚不支持对死循环的强行抢占，也无法捕获进程级 native 错误；需要后续实际压测与生命周期验证。


### P0/P1/P2 源码继续完善：构造式匹配与 Actor 无锁处理（尚未验收）

- **P0**：Tagged MIR 现在支持在函数返回类型明确的情况下直接对 `Some(...)`/`Err(...)` 构造值进行 `match`；补充 LLVM 输出测试源码，保持不推断未知/跨家族嵌套 ADT。
- **P1**：新增可选的 `dispatch_optimistic`，在不持有 Actor 状态锁时执行 Handler，通过修订号 CAS 避免迁移或消息竞争覆盖。原有串行 `dispatch` 不变；业务外部副作用和冲突重试应由上层处理。运行时 shutdown 按“全部邮箱标记关闭→释放队列/通知→等待线程”执行，调度器将 Runnable/panic payload 析构再抛出的异常隔离在工作线程边界。
- **P2**：构造 Actor 状态时物化 Schema 默认字段；序列化快照移至锁外，减少持锁时间。仍需真正的热更新 Actor 安全点与端到端验收。
- **待完成**：泛型 ADT、完整 SSA Phi、所有权/析构规范、原生高并发 Actor、异步 I/O、跨代码镜像 ABI、标准库与性能验证。本批仅提交源码，不运行编译或 CI。


### 2026-11-02 P0/P1/P4 后续源码增量（未编译/未验收）

- **P0 / LLVM**：通过 Tagged MIR 的 `Payload` 路径证明，删除 LLVM 内重复的标签判断和 trap，保留必要的 native ABI 边界检查；`match` 的直接 Option/Result 构造式对象与 HIR 返回类型推断统一。性能收益尚未运行基准确认。
- **P1 / Actor**：消息和异常载荷 `Drop` 出错时逐个隔离，避免错误清理阻断剩余消息释放和 Actor 单次退出通知；阻塞原生 Handler、强抢占和真实 I/O Reactor 仍待完善。
- **P4 / 标准库**：TimerService 取消、关闭、回调的嵌套 panic 清理按回调隔离；ucell-io 原生完成回调保护精确 CodeImage pin；ShardedTable 的已存在键替换和删除释放用户键对象移到分片锁外，降低可重入析构死锁风险。
- 本批全部为源代码及测试用例，原分支 `feature/runtime-s0`，没有 SQL/PG 核心依赖，按约定没有提前执行编译测试/CI/性能测试。真正 Linux/Windows、并发、内存、I/O 性能与代码版本切换验收待后续开展。


## 2026-11-02 P0 SSA Phi / native LLVM progress (SOURCE ONLY)

- Tagged MIR now handles typed forward SSA Phi for if/else and match branch assignments of existing i64/u64/bool and shallow Option/Result locals. The verifier checks incoming edge coverage, dominance and type compatibility.
- LLVM now uses actual predecessor tails instead of MIR bbN labels when checked arithmetic/tag traps have split the outgoing LLVM block; regression fixtures cover both if and match branches.
- HIR now resolves contextual sum-constructor assignments using destination type. Unresolved constructors and noninteger compound assignments fail closed.
- Native sum values are range-checked on ABI entry; validated internal match paths omit redundant tag traps, but this is NOT a public cross-image ABI claim.
- P4 ShardedTable gained safe per-shard clear and unwind-safe capacity accounting.
- Pending: loop SSA Phi, generics and ownership, native Actor/async IO/FFI integration, release isolation, compiler verification and performance measurement. No tests, builds, LLVM validations, CI, or benchmarks were executed this turn.


### 2026-11-02 P0 milestone: short-circuit boolean CFG, reproducible Phi (not validated)

- `&&`/`||` are now lowered into lazy CFG branches + bool Phi. The right expression, including function calls and `?` early propagation, is only evaluated along the correct branch, not eagerly. Added positive and negative MIR tests and native LLVM IR regressions.
- Phi node allocation for changed locals in `if`/`match` is sorted for deterministic compiler output. Added LLVM repeated-emission regression source; no benchmark or native verifier was run.
- Tagged MIR now accepts standalone function calls and standalone Option/Result error propagation statements. Scalar integer `+=` remains supported and an old contradictory negative test was updated.
- P4 shared table fixes the full-capacity key rejection Drop path to release the shard lock before user cleanup; existing per-shard bounded map design is unchanged.
- Next implementation steps: while-loop header/backedge Phi, complete generic/ADT/ownership, Actor native scheduling and async I/O, release ABI and multi-node upgrade. No compilation, CI, unit tests or benchmarking has been run under the current source-only workflow.


### 2026-11-02 P0: cyclic SSA loop Phi source implementation (not yet validated)

- Completed source implementation of while-loop headers with zero-iteration and backedge Phi inputs, nested loops, condition-side short circuit and aggregate loop-carried state.
- Switched SSA verifier from forward-only block-number simulation to reachability/dominance analysis supporting backedges. Phi operands are checked at their incoming predecessor edge rather than the destination header.
- Tagged payload proof now performs fixed-point intersection over cyclic CFGs. A verified first-iteration tag is not assumed valid on a later iteration unless all incoming paths establish the same tag.
- LLVM Phi emission now resolves forward-referenced backedge sources after actual native predecessor labels are known. Existing overflow/tag safety splits remain accounted for.
- New source tests include nested loops, sum values, early returns, malformed conditions, forged backedge Phi sources and forged unsafe variant extraction.
- Not complete: break/continue, loop scheduling/preemption, generalized ADT/ownership, stable native ABI and compiler performance tuning. Validation with Cargo, LLVM verifier, actual binary execution, race/ASan/TSan and benchmarks is intentionally deferred under the user's source-only instruction.


### 2026-11-02 P0 compiler progress: nested break/continue (unvalidated source)

- Added explicit break/continue AST nodes, HIR loop-scope legality checks, Tagged MIR header/exit SSA Phi edge merging and nested-loop isolation.
- Legacy scalar MIR and generated Actor loops now emit target-correct control flow instead of rejecting the new syntax. Loop-step accounting remains in generated native Actor handlers.
- Propagated new node variants across project linking, monomorphization, continuation hashing, ownership/effects analysis, and unsupported async backends.
- Added MIR/LLVM regressions for multiple continue paths, early break, aggregate loop-carried values, nested loop behavior, and checked native predecessor labels. All are source tests, not executed.
- Next work: verify nested loop dominance and predecessor edge consistency in actual LLVM, improve path-sensitive ownership and async loop lowering, extend generic user-defined ADTs/FFI and upgrade isolation. No compile/test/CI/bench acceptance under current source-only workflow.


- Loop-control syntax now reserves `break`/`continue` against reuse as identifiers. Generated native Actor handlers have source tests for correct loop jump statements and their existing step budget; runtime behavior is not yet compiled/verified.


### 2026-11-02 P0 Ownership and lifetime source progress (not yet accepted)

- Implemented conservative live-edge ownership merging for returning/breaking/continuing paths. Ordinary blocks and all-live if/match branches respect valid owned-value reinitialization.
- Tracked root provenance of borrowed locals, direct and aliased. Moving/assigning still-borrowed values or allowing a reference to outlive its source block/loop reports a compile diagnostic.
- `while` move/borrow state uses a bounded fixed-point, including break and continue exits; it detects repeated consumption across iterations without assuming one body pass suffices. Added an overall per-function traversal limit to avoid exponential nested-loop analysis.
- Ownership is called in CLI single-file and project compilation pipelines. Source-only test fixtures added. No tests/compiles/LLVM validation/CI benchmarks actually run.
- Future P0 prerequisites: typed MIR region/liveness and precise drop insertion, nonlexical borrow analysis, generics/user ADTs, stable native FFI + cross-image ABI; P1 Actor scheduling, native I/O, and P2 upgrade still outstanding.


### 2026-11-03: Actor batch ingress and ownership safety (source-only; no acceptance)

- P0 ownership diagnostics now reject address-of temporaries and unchecked direct Actor-state references; builtin `Option/Result` containing only Copy types is classified as Copy, while Owned payloads preserve move rules. Typed MIR region/drop analysis is still a prerequisite to a sound borrow model.
- P1 runtime adds all-or-nothing `ActorRef::try_send_batch`, returning the original batch without copying after backpressure or shutdown. One lock and one scheduler admission token cover each successful batch.
- P4 indexed selective mailbox adds atomic tagged batch enqueue and non-reserving headroom with checked sequence-range preflight. Global FIFO and per-tag FIFO remain invariant, including failed capacity checks.
- Added dedicated backpressure specification and regression sources. Next: native event batch integration, high-performance I/O, typed Actor/FFI ABI, ownership regions and hot-upgrade coordination. Nothing was compiled, executed or benchmarked under the existing source-only constraint.


### 2026-11-03 P0/P1/P4 source progress: declared result ownership and indexed selective mailboxes

- P0 ownership call analysis now respects declared Copy/Owned return types for known local functions after specialization, including shallow all-Copy Option/Result, while unknown/native calls remain conservative Owned. Regression fixtures committed, not run.
- P1/P4 selective mailbox changed to intrusive per-tag links stored within each message node, removing a separate VecDeque allocation per tag while maintaining global FIFO and per-tag FIFO in expected O(1) removals. Condvar wakeup moved after queue unlocking. Added model-based 6,000-step regression fixture.
- NEXT: actual compiler/native tests and performance comparison are still required; further typed ownership, general ADT, scheduler and async IO/hot-upgrade integration remain outstanding.


### 2026-11-03 P1/P2 source progress: indexed selective receive and rolling-release primitives

- P1 Indexed TaggedMailbox accepts multi-tag receive with earliest global matching message, bounded batched variant, and blocking Condvar wait. O(number of selected tags) independent of unmatched mailbox backlog.
- P2 Same-process atomic tagged mailbox transfer (`try_handoff_to`) performs checked capacity/sequence/allocation preflight, stable dual-lock ordering and FIFO transfer without cloning or dropping native pins. It is a prerequisite for *local* hot release, not a state/ABI compatibility check or distributed transaction.
- P1 scheduler uses once-initialized worker Thread handles without a hot-path wake mutex; shutdown's queued guest destructor failures are isolated.
- P1 ActorRef supports `close_after_drain` plus admission-closed/drain-pending status, with exactly one terminal notification. Supervisor stable addresses expose batched enqueue and graceful administrative closure without accidental restarts.
- P2 host upgrade executor isolates nested panic payload Drop during optimistic/serialized handler or state converter failure; no revision advancement in the failure case.
- Pending: end-to-end quiescent code-image and mailbox atomic switch, typed Actor native ABI, cancellation and nonblocking reactor, distributed routing, public multi-node upgrade coordination and performance validation. All listed work is source-only, not compile/test accepted.


### 2026-11-03 P1 Supervisor manual rolling restart (source-only)

- Added operator-requested, budget-preflighted full-tree graceful Actor factory restart, driven by management-loop `poll`. Source code reuses the all-child quiescence barrier and stable supervised address publication; overlap is explicitly rejected.
- Test fixtures include per-Actor backlog draining, Permanent/Temporary manual behavior and two-child no-early-publication checks. Not run.
- Still pending for P2: schema migration and CodeImage CAS + mailbox handoff as a coordinated rollback/health-gated release. This manual restart alone is **not hot state migration**. No compilation or benchmark verification has been executed.


### 2026-11-03 P1 true sequential Supervisor rolling restart

- Supplemented manual *group-barrier* restart with `request_sequential_restart()`: each child drains/publishes before the next child stops ingress. Other children remain online during preceding steps; entire rollout budget is preflighted.
- Pending-state and terminal cleanup rules implemented; source regressions added. Distinguish this from P2 atomic CodeImage/state migration and from cluster-wide failover. No compilation or test execution performed.


### 2026-11-03: scoped rollout + migration receipt correctness (source-only)

- P1 added selected sequential Supervisor rollouts with unique/index validation and complete preflight before affecting an Actor. Manual batch plans now fence additions until committed/aborted. A read-only per-rollout progress API exposes current child, completed count and quiescence status, not ABI health.
- P1/P4 indexed TaggedMailbox receive batches have a published 4,096-item fairness cap per call to prevent unbounded lock hold; repeated calls drain larger backlogs.
- P2 `migrate_additive_batch_checkpointed[_bounded]` returns a receipt of exactly the Actor state/version checkpoints that were CAS-committed. Multi-Actor rollback checks all revisions and the target release ID while holding sorted Actor locks. No partial rollback is allowed if even one Actor processed a new message or switched releases.
- Pending: typed native ABI and Actor safepoint orchestration across quiescence, state receipt, message handoff, CodeImage activation and asynchronous I/O; multi-node migration is NOT implemented. No compilation, unit tests, LLVM verifier, CI, runtime or benchmark executed.


### 2026-11-03: gated rollout, multi-tag heap and live Actor safepoints (SOURCE ONLY)

- P1 sequential Supervisor releases now optionally pause between child replacements for operator health approval, validating all previously published children and rejecting advancement if one has stopped. Remaining steps can be canceled without touching unselected child admission.
- P1 selective batched receive uses a per-tag-head min-heap with tag deduplication and a 4096-message turn cap, reducing worst-case repeated tag scans.
- P2 release preparation can create an epoch-bound, non-cloneable ActorPause capability while a live Actor processes its already queued turns. Quiescent pause differs from terminal close: no ActorId replacement or exit event, and an explicit consuming resume is mandatory.
- P2 `migrate_additive_paused_batch` requires ALL ActorPause capabilities quiescent before any VersionedCell migration commit, and returns an exact CAS rollback receipt. Receipt verification checks target release, Actor identity and revision before re-enabling ingress.
- P2 **still outstanding**: single atomic controller combining verified CodeImage publication, state receipt, native async callback pin retirement, external effect fencing, rollback and message gateway swap. See `docs/HOT-UPGRADE-SAFEPOINT.md`. No source builds/tests or runtime benchmarks executed.


### 2026-11-03 P2 source milestone: paused state + native Handler cutover with rollback receipts

- Implemented `ActorPauseBatch` as a fail-closed group safepoint capability, with preflight and aborted-acquisition cleanup. Duplicate identity now relies on actual mailbox Arc, not an ActorId that can collide across separate Runtime instances.
- Added `PausedReleaseSession` connecting explicit process-local Actor quiescence, bounded VersionedCell migration, receipt verification, CodeRegistry CAS activation/health commit and rollback. The PUBLIC healthy finalization method requires a complete group of correct native Handler route bindings. Finalization never automatically resumes old handlers.
- Added `VersionedActorRoute<M>` with per-turn pinned CodeImage/Handler snapshots and pause-gated, Release-ID-checked Handler rebind. `HandlerRebindReceipt` retains the exact old callable for health-failure restoration; `verify_paused_routes` rejects mixed generations before ingress reopens. Native unload cleanup is panic-isolated with Handler destruction before CodeImage unpin.
- Source fixtures now cover successful/rejected three-component release paths, rollback conflicts, wrong Runtime actor identity and native lifetime ordering. See `docs/HOT-UPGRADE-SAFEPOINT.md`.
- **Outstanding acceptance/engineering:** compile and execute all tests, establish verified native ABI symbols and safe replacement adapter, non-Actor async/FFI/timer callback quiescence, exclusive release publisher fencing through final resume, distributed/side-effect-aware compensation, and measured performance of additional Handler routing locks. No compilation, tests, CI or benchmarks executed in this source-only iteration.


### 2026-11-03: registered external work as a native Actor safepoint prerequisite

- P1: Actor mailbox now tracks registered external async/FFI operations with bounded single-owner leases. Pause quiescence and terminal exit wait for BOTH all Handler turns and all registered external work, with atomic admission/pause linearization under the mailbox mutex.
- P2: VersionedActorRoute supplies pinned `NativeWorkLease` values that preserve the originating HandlerVersion/CodeImage and defer native completion cleanup until the lease finishes. Multiple cleanup callbacks isolate panics; no active-task pin is silently dropped during a release.
- P2: Rollback state mutation preflights the coordinator's exact active CodeRegistry publication ticket. Still missing: a true single-writer release permit through all Actor state/route/registry steps, native IOCP/epoll/io_uring integration, cancellation ownership for every timer/FFI callback, and multi-node coordination.
- All source-only regressions remain UNEXECUTED. Actual compilation, race stress and benchmarking must precede performance and safety acceptance.


### 2026-11-03 P2: exclusive CodeRegistry release-publisher lease (source-only)

- Added `PublicationPermit` to `ucell-code-lifetime`: every public active-code-image mutation respects a nonblocking single-writer gate while read-only operations remain independent. This prevents two in-process release coordinators from concurrently overwriting the default native image during a transaction.
- `UpgradeCoordinator` can CAS activate/commit/rollback through the exact owned permit and verifies the preflight baseline version + publication epoch under that permit before any Actor ingress is frozen. Concurrent/adversarial releases return explicit Busy or ConcurrentActivation.
- `PausedReleaseSession` now carries the permit across quiescence, state CAS migration, native Handler rebinding/verification and health commit; `PublishedActorBatch` carries it through the final Actor resume barrier. Incomplete publication tokens fail closed; interrupted resumes retain remaining pauses and writer ownership.
- Source fixtures committed but NOT RUN for conflicting coordinator admission, cross-thread direct-publisher refusal, ABA preflight, permit-protected rollback, and post-commit/pre-resume writer exclusion.
- P2 still outstanding: code-image and Actor-state mutation authority for ALL external writers, general rollback after arbitrary native side effects, strongly typed/ABI-checked callback factories, cluster-wide release leadership, actual builds, tests, sanitizers, and benchmarks.
