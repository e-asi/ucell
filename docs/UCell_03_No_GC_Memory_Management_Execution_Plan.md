# UCell 无 GC 内存管理与回收性能专项执行计划

> 文档版本：v1.0（2026-11-29 讨论汇总）  
> 用途：作为内存架构、编译器所有权优化、运行时开发和性能验收的专项执行依据。  
> 审查基准：`e-asi/ucell` / `opt/actor-runtime-performance-20261129` / `f2908bb8479b8610dd7dc70724324d2b767bc140`；实施前重新确认实际 HEAD。  
> 配套文档：`UCell_01_Runtime_Performance_Execution_Plan.md`、`UCell_02_Language_Compiler_Execution_Plan.md`。

---

## 0. 执行摘要

UCell 应坚持 **静态所有权 + 精确生命周期 + 必要的引用计数 + 独占内存复用 + 有界延迟析构** 的内存架构，不重新引入扫描整个 VM 或整个 Actor 域的通用追踪式 GC，不恢复已禁用的任意可变 `Shared<T>`。

无传统 GC 不等于不自动回收，也不意味着没有暂停、内存碎片或泄漏。当前主要问题是 Owned/Heap 对象表的共享锁与重复复制、引用计数成本、临时对象的分配和释放、Actor 冷态保留、大对象析构尾延迟、长期缓存及热更新版本生命周期。目标是在保持正确性、资源配额和可预测延迟的前提下减少这些开销。

本计划包含 **MEM-01 至 MEM-18 共 18 项任务**。优先修复所有权、计数和生命周期的正确性问题；随后建立性能基线，按证据优化；最后进行百万 Actor 与长稳验收。P0/P1 是本专项内部的优先级，不表示应越过依赖、修改已冻结的语言版本或无条件开启新优化。

### 0.1 与前两份计划的关系

本计划是内存管理专项的细化，而不是另建一套 VM、另造一套编译器优化器。RV 系列负责运行时系统集成；LC 系列负责语言和编译器规范；MEM 系列负责内存机制及其跨模块契约。重叠任务共享实现、回归和验收结果，避免两组开发同时修改同一路径。

### 0.2 证据边界

本计划基于此前实际读取的仓库源码与讨论，不是新一轮编译、压力测试或 benchmark 报告。源码中可见的缺陷、边界风险、性能嫌疑和设计提案必须区分。既不保证性能倍数，也不假定 Dot 已测试。旧 Shared 文档描述的是历史机制，不能证明当前仍启用全域追踪 GC。

---

## 1. 当前实现与关键审查证据

源码链接固定到审查 SHA，避免行号随分支移动。

| 对象或机制 | 已有实现 / 实际发现 | 处理原则 |
|---|---|---|
| 普通标量与聚合 | 原生标量布局、类型化值、Rust 所有权与析构；不同后端布局不同 | 不重复实现，提升寄存器化、最后使用及一致性 |
| Binary | `SharedBytes` 使用 `Arc<Vec<u8>>` / `Arc::make_mut`；部分 JIT 路径有 COW 与切片 | 保留值语义，减少复制与无效引用计数 |
| Owned / lazy Heap | 全进程 `Mutex<CellTable>`，带 generation 的 u64 句柄，计数 retain/release | 核对计数及代次边界，按证据分片、减少复制 |
| 深层 Owned 析构 | TLS 工作队列迭代释放，取出 cell 后锁外析构 | 已避免深递归；补充析构工作量和尾延迟限制 |
| Arena 名称 | `cranelift_jit/arena.rs` 是 JIT Vec 分配器适配（非 Windows Global、Windows MiMalloc） | 不把它当作已实现的 region/bump allocator |
| 分配池 | 邮箱节点池、寄存器缓冲池、部分 native heap 节点池已有实现 | 统一预算及统计，先测量再合并或替换 |
| 资源回收 | owner 反向索引、Actor 退出事件、Table 大对象后台析构 | 保留已有机制，将有界异步析构推广至适合的对象 |
| Shared 泛型 | 编译入口已禁用；Shell 仍有历史 `shared_session` 与收集路径 | 先核对可达性、兼容性，再清理；保留拒绝测试 |
| 类型与 codec 缓存 | shape cache 未见淘汰限制；Prepared codec 缓存已有 32 项限制 | 分别审查，不把所有缓存都误判为无界 |
| Native memory meter | 调用作用域记录分配地址/字节、深度和燃料等 | 保留正确性审计和失败清理，测量计量成本 |

### 1.1 主要源码位置

- [heap_codec.rs:248-343 — 类型缓存、OwnedHandle、CellTable](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucellc-mir/src/heap_codec.rs#L248-L343)
- [heap_codec.rs:361-489 — generation、retain/release、迭代析构](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucellc-mir/src/heap_codec.rs#L361-L489)
- [heap_codec.rs:490-571 — 创建、查找、复制与校验](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucellc-mir/src/heap_codec.rs#L490-L571)
- [heap_codec.rs:797-828 — 有界 Prepared codec 缓存](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucellc-mir/src/heap_codec.rs#L797-L828)
- [heap_ownership.rs — 类型化 MIR 引用计数义务](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucellc-mir/src/heap_ownership.rs)
- [vector_liveness.rs — 最后使用分析、缓冲复用及下标证明](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucellc-mir/src/vector_liveness.rs)
- [sum_layout.rs:40-127 — SharedBytes 和 Value 表示](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucellc-mir/src/sum_layout.rs#L40-L127)
- [heap_fast.rs — native heap 及缓存](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-value-runtime/src/heap_fast.rs)
- [meter.rs — native 分配计量及作用域清理](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-value-runtime/src/meter.rs)
- [arena.rs — 当前 JIT 分配器适配](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-nested-vm/src/cranelift_jit/arena.rs)
- [async_actor.rs — Actor 状态、FastBurst、邮箱 quota](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-nested-vm/src/async_actor.rs)
- [scheduled_actor.rs — 直接消息、Ref、等待及退出](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-nested-vm/src/scheduled_actor.rs)
- [concurrent/reclaim.rs — Table 回收线程与配额](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-nested-vm/src/concurrent/reclaim.rs)
- [shared.rs — Shared 禁用入口](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucellc-async-mir/src/shared.rs)
- [shared_session.rs:84-97 — 历史 Shell 可达性收集](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-nested-vm/src/shared_session.rs#L84-L97)
- [shell.rs:447-469 — Shell 编译分支](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-eval/src/shell.rs#L447-L469)
- [shared_disabled_tests.rs — 当前禁用契约](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-eval/src/shared_disabled_tests.rs)

---

## 2. 目标架构与取舍

### 2.1 分层内存模型

```text
UCell VM（配额、统计、生命周期协调；不是每次分配的全局锁）
├─ CodeImage / 类型布局 / JIT 机器码（版本 pin）
├─ 不可变共享数据（Frozen / Binary backing，必要时 RC）
├─ Worker 分配设施（allocator / 有界 slab / frame buffer）
├─ Actor A
│  ├─ 私有长期状态及候选状态
│  ├─ Mailbox / Ref 回复 / I/O pin
│  ├─ 活跃 Handler / Continuation
│  └─ Turn Arena（不逃逸临时数据）
├─ Actor B（相同逻辑所有权边界，可在 Worker 间调度）
└─ 有界 Reclaimer（已退休对象，额度尚未返还）
```

逻辑所有权与物理分配器分离：不要求每个 Actor 都有独立的 OS heap，也不要求空闲 Actor 预分配 arena、slab 或消息块。Worker 迁移不改变 Actor 身份、对象可见性或资源归属。

| 方案 | 适用范围 | 决策 |
|---|---|---|
| 全局追踪式/分代 GC | 任意可变引用图 | 不引入 |
| 静态所有权、Move、Borrow | 私有对象、局部值、跨 Actor 转移 | 核心机制 |
| 引用计数 | 不可变共享值、必要的 code/I/O pin | 按需使用；避免独占路径上的冗余计数 |
| COW | Binary、适合的集合和文本 | 保留值语义；写入才复制，不默认所有对象均 COW |
| Region / Arena | 不逃逸、同生命周期的临时值 | 优先研究并分阶段实现 |
| Slab / Size Class | 高频小对象 | 优先复用现有分配器；实测收益后采用 |
| Deferred Drop | 大型对象及旧版本退休 | 有界后台回收，禁止提前退还物理额度 |

### 2.2 生命周期与所有权转移

| 区域 | 允许持有的对象 | 生命周期和退出规则 |
|---|---|---|
| Function Arena | 不逃逸临时值 | 函数返回/错误时清理；结果需转移 |
| Turn Arena | 单个 Actor 回合的临时数据 | 完整 Handler 结束、取消或失败后释放；挂起时继续存活 |
| Actor private heap | 已提交状态、长期业务数据 | 状态替换、显式退休或 Actor 退出 |
| Mailbox / Ref storage | 入队参数、相关回复 | 消费、取消、关闭后归还；转移时同步额度 |
| Immutable heap | 只读配置、共享 backing | 最后一个有效引用及 pin 消失时释放 |
| Retired queue | 不再业务可见的对象 | 析构完成且分配预算满足归还条件后释放额度 |

跨区域采用 move、提升（promotion）、复制或显式 pin；禁止把短命 arena 指针直接放进长命状态、跨 Actor 邮箱、Native callback 或跨挂起帧。移动后旧位置不可再次使用。非 POD 对象的析构义务必须独立记录。

### 2.3 内存配额契约

- 区分逻辑值大小、真实分配大小、保留容量、共享 backing 与 OS 驻留页；不能把它们简单相加。
- 跨 Actor 消息所有权转移时，目标先获得合法准入，转移成功后原所有者释放对应额度；失败时恢复原值或遵守现有显式失败契约，不丢对象、不重复扣费。
- 共享对象的物理字节只计一次，逻辑持有量可以另行记录；每 VM、每 Actor、请求、邮箱和资源分类分别维持必要限制。
- 回收队列中的对象仍然占用真实内存额度；池中缓存不等于活对象，单独受保留字节上限控制。
- 优化不得改变已经公开的燃料、输出、取消、超时及内存限制语义；若计量由逻辑成本改为实际成本，需要明确规范和版本迁移，不以减少检查冒充优化。
- 任何预算不足必须走现有安全失败或背压路径，不能使用无界暂存、无限析构队列或隐式逃逸突破上限。

---

## 3. 专项任务清单

| ID | 优先级 | 任务 | 主要依赖 |
|---|---|---|---|
| MEM-01 | P1 | 清理遗留 Shared GC | MEM-02/17 的安全契约、入口审计 |
| MEM-02 | P0 | RC 与句柄边界安全 | 基线、现有句柄 ABI |
| MEM-03 | P0 | Owned 全局对象表分片 | MEM-02/16 |
| MEM-04 | P0 | 独占与不可变共享对象分离 | MEM-02/03/17、LC-11/22 |
| MEM-05 | P0 | 消除 Owned 创建/读取与消息复制 | MEM-02/04/09 |
| MEM-06 | P0 | Function / Turn Arena | MEM-07/09/16/17 |
| MEM-07 | P1 | Actor 私有内存生命周期 | RV-03/04/09/12 |
| MEM-08 | P0 | 编译器引用计数消除 | LC-02/27、MEM-02/09 |
| MEM-09 | P0 | 最后使用、提前释放和自动 Move | LC-11/27、MEM-17 |
| MEM-10 | P1 | 内联、逃逸分析与标量替换 | MEM-09、LC-27 |
| MEM-11 | P0 | 通用有界异步回收 | MEM-02/07/16、RV-12 |
| MEM-12 | P1 | Worker 分级内存池 | MEM-16、RV-07/12 |
| MEM-13 | P1 | 跨线程释放与批量归还 | MEM-03/11/12 |
| MEM-14 | P1 | 高水位、碎片与 trim | MEM-11/12/13/16 |
| MEM-15 | P1 | 类型与 JIT 缓存生命周期 | RV-14/15 |
| MEM-16 | P0 | 内存统计、归因和诊断 | 可先独立实施 |
| MEM-17 | P0 | 循环引用防护与所有权验证 | 可先制定规范并补负例 |
| MEM-18 | P0 | 百万 Actor 与长稳验收 | 相关任务正确性通过、RV-06/16、LC-30 |

> 依赖表示完整方案的前置要求；可在前置任务尚未全部优化完成时先做诊断、负例、独立安全修复或小规模原型。不得跳过正确性门禁。

### MEM-01：遗留 Shared GC 清理（P1）

**现状：** `Shared<T>` 已被明确禁用，原 `shared_gc.rs` / `shared_resources.rs` 不在当前树中，但 `shared_session.rs` 仍实现历史可达性收集，Shell 仍有相应 backend 字段、编译及收集逻辑。不能仅凭文件存在就断言普通程序仍在执行 GC。

**实施：**

1. 枚举 source、project、Shell、resident、AOT、包加载、旧字节码和低层宿主入口对 Shared 的实际可达性，识别 `Registry` 的兼容职责与取消请求 marker 的独立用途。
2. 核对 `validate_source` 遍历是否覆盖 Typed/Case、impl/trait、别名、宏、泛型替换和生成代码；优先统一 AST visitor 与后置类型检查，避免新增语法漏过拒绝门禁。
3. 对确实不可达且无兼容义务的旧收集后端、创建分支、空 registry 逐步移除。旧包若不再支持，返回清晰错误；不要使其绕过拒绝检查。
4. 历史 Shared 正向用例按业务意义迁移至 Table/Atomic/Mutex 或 Actor 私有状态，保留原有关键断言与 Shared 禁用负例。更新语言规范、Shell 文档、示例和支持矩阵。

**验收：** 所有普通入口继续拒绝 Shared；旧包有明确兼容结果；Shell 正常 Actor/Ref/闭包功能不受影响；普通运行不执行历史图遍历；测试数变化有逐项说明。严禁为了通过测试重新启用 Shared 或删除尚未迁移的业务断言。

### MEM-02：引用计数和句柄安全（P0）

**源码证据：** `owned_retain_raw` 使用 `fetch_add`，`owned_release_one` 使用 `fetch_sub`；`OwnedHandle::clone` 未处理 retain 失败；当前 generation 为 30 位并循环到 1。正常执行是否能触发异常尚未复现。

**实施：**

- 先列出安全 Clone/Drop、低层 retain/release、FFI、native ABI 和反序列化入口的所有持有义务，明确谁拥有最后一个引用、谁只是临时 pin。
- 计数增减使用已证明有效的受检操作；拒绝溢出、下溢、陈旧句柄和错误 kind，正常 clone 不能凭空产生未 retain 的拥有者。选择与 Rust `Clone` 契约相容的不可恢复错误策略或可信内部不变量，外部入口提供 fallible retain；不要令析构在 unwind 中再次 panic。
- generation 达上限后永久退休槽位，避免陈旧 handle 因回绕重新命中。记录 retired slots，评估容量耗尽时的明确失败与扩容策略。
- 明确 refcount 与表锁的线性化点：取最后引用与 lookup/retain 不能产生悬挂对象；锁外销毁；不得以裸地址代替可验证 handle。对 raw handle 保留代次、kind、schema 与 domain/ABI 检查。

**验收：** 正常生命周期、重复释放、陈旧 handle、伪造/错误 kind、缩小位宽的代次耗尽模拟、计数上下界模拟、多线程 retain/release 与最后引用竞态。原有 deep-chain、slot reuse、lazy heap kind 隔离及 native 内存审计仍通过。未证实的极端风险不写成已发生事故。

### MEM-03：Owned / Heap 对象表分片（P0 性能）

**现状：** 全进程 `OnceLock<Mutex<CellTable>>`，创建、查找及计数访问共享锁；CellTable 已有 free-list 与 generation 检查。

**候选方案：**

| 方案 | 优点 | 代价 |
|---|---|---|
| 全局表 + 缩短锁临界区 | 小改动、低风险 | 多 Worker 仍有竞争 |
| 固定分片 Slab | 兼顾稳定句柄与并发查找 | 需要分片编码、统计与冷热管理 |
| Worker 本地 Slab + 跨域 pin | 本地性更好、减少原子操作 | 迁移、远端释放、退出协议复杂 |

**推荐顺序：** 先测 1/2/4/8/16 Worker 的 alloc、read、retain、release 锁等待；如果瓶颈成立，使用固定分片及分段 slots；在不破坏已有 handle 位布局和 ABI 的情况下编码 shard/slot/generation，无法兼容时设计新 ABI 版本。先保持表锁内计数所有权清晰，不同时引入 lock-free reclamation。空分片惰性创建，统计使用分片聚合或低频快照，防止伪共享。

**验收：** 分片容量、跨分片引用、Worker 迁移、关闭、回收竞态及旧 handle 隔离；同机 A/B 比较各操作吞吐、锁等待、P99、实际分配与 RSS。若 scalar Actor 消息不经该表，不将 Owned 微基准收益冒充整体消息吞吐收益。

### MEM-04：独占对象与共享不可变对象分离（P0）

- 将表示分为 unique/owned、borrowed view、immutable shared；逻辑语义仍按源语言 Move/Copy/Clone 规则，不能根据当前线程数随意更改。
- 对独占对象证明没有共享引用及宿主 pin，优先直接移动，不增加原子计数；需要跨 Worker 转移时发布并转移所有权，不能在另一线程仍持有引用时使用非原子 RC。
- 对 `Frozen<T>` 和只读 backing 使用必要的 thread-safe RC；类型检查拒绝包含可变共享、未受控 FFI 能力及不安全借用。禁止以 `Frozen` 包装一个仍可外部变更的对象绕过约束。
- COW 只在明确的值语义和写入边界触发；对独占值原地修改，对共享值保证旧引用不观察到新写入。
- 与 LC-22 共用 Frozen 类型规范与运行时表示，不新增通用共享可变 cell。

**验收：** 独占/共享路径差分、多线程只读、COW 修改、跨挂起和跨 Actor 转移、热更新配置切换、旧引用释放；统计 RC 操作数、共享物理字节及复制字节，不以 Arc 克隆称为全路径零拷贝。

### MEM-05：消除不必要的创建、读取与消息复制（P0）

**现状：** `cell_alloc_shared` 先 `value.clone()`，`cell_read` 在锁外克隆逻辑值；大型对象可能有与载荷大小相关的成本。需要保留已经做好的锁外 Clone/Drop，避免重入全局锁。

**实施：**

1. 为内部唯一所有权路径提供消耗 `Value` 的构造入口，保留普通借用构造的原有行为；在错误时返回原值或按既有消费规则清理。
2. 读取路径区分短期只读 pin/借用、返回独占值、返回共享不可变引用及必须深拷贝的场景。借用不能在对象表锁内执行任意业务回调。
3. 本地 Actor 消息尽量直接 move 到邮箱并转入 Handler；只在远程 wire、真实 ABI 边界、必要的状态迁移时编码。审查 DirectArgs、queued/active 交接及 callback/Ref 回复链，避免重复 Vec 构造。
4. 编译器最后使用证明通过后，消除多余 clone；失败、背压、取消及版本不兼容场景仍须安全返还参数或明确失败。跨节点不能传本地 handle；零拷贝是局部优化，不意味着网络或所有后端完全不复制。

**验收：** 小标量及 1 KiB/64 KiB/1 MiB 等合法 payload，独占/共享、成功/拒绝、不同 Worker、跨节点、状态快照、RPC 回包；测 clone 次数、复制字节、alloc/op、吞吐和尾延迟；验证原输入的可观察值和消息顺序。

### MEM-06：Function / Turn Arena（P0）

**前提：** 当前 `arena.rs` 并非通用 bump allocator。新 Arena 是提案，不能仅通过更换 allocator 宣称实现了区域回收。

**分期方案：**

- A：首先对同步不逃逸 POD 临时对象使用小块 bump allocation，支持 alignment、checked size、预算和 reset；不影响现有通用堆回退。
- B：推广到 Actor Turn；Arena 随逻辑 Handler 而非当前 OS 线程。Yield/await 后原区域仍有效；只回收证明不再活跃的数据，取消/异常必须按规定清理。
- C：对非 POD 值建立 drop obligations，按必要顺序析构；禁止把引用计数、File、Socket、Mutex 等需要清理的值直接遗忘。大对象独立分配，避免短时尖峰永久放大 arena。
- D：跨状态、返回值、邮箱及 I/O 的逃逸值使用 promotion/move/拥有 backing，禁止短命引用逸出；提升过程须计量峰值和失败回滚。

**决策：** 初期 region 对用户透明，不强制新增 `arena` 关键字。只有明确的效果、所有权和逃逸证明通过才进入快速路径。普通 function Arena 可后续与 LC-27 优化器联合实现。

**验收：** 对齐、零尺寸、极限容量、嵌套作用域、循环、递归、错误、取消、await 后跨 Worker 恢复、对象返回/存入状态、Native pin 和热更新；测 alloc/free 次数、arena 高水位、promotion 成本、RSS、P99。回收时无 UAF、double free 或未执行析构。

### MEM-07：Actor 私有内存生命周期（P1）

与 RV-09/12 合并实施，不重复改造 Actor 状态、目录和退出机制。

- 标记状态、候选状态、邮箱节点、回复、执行帧、I/O pin、资源所有者和退休对象的归属；定义从创建到销毁的生命周期转换表。
- 冷态 Actor 不持有不必要的 Frame/HotState/缓存；针对 eager RPC 完成后保留对象的路径建立空闲回收策略，遵循热状态 dirty/clean、revision 与旧代码 pin 契约。
- 状态更新必须保留候选提交/失败回滚语义；业务 `Err` 当前仍属正常返回，不能由内存优化擅自变成回滚。若 LC-15 新增显式 rollback，应使用同一候选状态生命周期。
- Actor 退出时首先封闭准入，处理等待、Ref、队列、作用域资源、退出通知；剩余对象按实际所有权与退休机制清理，不需要扫描其他 Actor 的私有堆。
- Worker 迁移与资源释放保持合法归属；外部 Arc/pin 未释放时不能假装 Actor 内所有物理内存已归还。

**验收：** idle/active/parked/曾活跃再 idle，停驻取消、关闭竞态、重复 stop、热更新失败、邮箱背压、I/O 完成和跨线程转移；live Actor、wait、Ref、资源、代码 pin 和 quota 恢复到可解释水平。

### MEM-08：编译器引用计数消除（P0）

**现状：** `heap_ownership.rs` 已区分 Adopt/Retain、入口参数保留、Phi 并行替换与退出清理；`vector_liveness.rs` 已有最后使用信息。新增 pass 应复用其分析结果，而不是简单删除 RC 指令。

**实施：**

1. 建立所有权 SSA 使用图，标注 unique、borrow、shared、escape、pin、Adopt/Retain，识别冗余 retain/release 对。
2. 对最后使用的唯一值直接转移所有权；对短期只读参数在可证明整个调用期间源对象存活时采用 borrowed ABI；未证明的边界保留原 RC。
3. 按控制流分析每条路径的引用义务。Phi 必须先获得全部 incoming 引用再释放旧槽，防止互换引用时提前析构。跨循环、早返回、Trap、挂起及取消，清理 obligations 均应完整。
4. 通用 pass 在所有适用后端共用，不能只修一个 JIT 分支。对 LLVM/Cranelift、解释执行、可恢复执行及宿主调用分别验证 lowering。
5. 优化报告输出每个函数减少的 retain/release、原因、回退条件；以测试开关做独立消融，生产默认由验收决定。

**验收：** 复制链、move 链、别名、分支 Phi 互换、嵌套 owned、回调、异常、取消、异步恢复及不同代码版本；IR 中已证明冗余的 RC 被消除，实际计数与分配数据下降，外部活引用仍可使用；不得仅靠 debug 测试结果判断原生正确性。

### MEM-09：最后使用分析、提前释放和自动 Move（P0）

与 LC-11/27 使用统一的 liveness、borrow 和 escape 分析。目标不是隐式复制用户已经移动的值，而是让满足现有所有权规则的表达式不产生冗余运行时操作。

```cer
// 目标优化示例，不代表当前所有写法均受支持。
players = load_players(),
total = calculate_total(&players),
// players 最后一次使用已结束；在安全点释放其存储。
calculate_result(total).
```

- 标记最后读取和最后所有权消费，处理 partial move、字段访问、索引、闭包捕获、循环与 SSA Phi；只有没有外部别名、借用和后续读时才能移动。
- 对纯数据，提前释放不再活跃的槽、临时集合和字段；对于用户可观察的析构、文件/socket/锁等资源，保持规定的析构时序，不把 liveness 当作任意提前关闭资源的许可。
- 跨 await 只保存真正活跃的值、等待关联身份及必要的清理义务；Actor 候选状态与提交/回滚信息属于隐式活跃数据。
- 优化死结果推导式、临时中间集合、短期函数值；与 LC-03/04 复用，不重复写一套死代码消除。保留 head 副作用、错误顺序、合法性检查和已定义的计量规则。
- 验证数据借用不能逃到更长生命周期，错误、取消、短路和跳转均不会留下悬挂引用；释放计划与后端 IR verifier 协同。

**验收：** 大临时 Vec 后接长计算/挂起、分支最后使用、循环复用、部分移动及生命周期负例；比较优化前后 IR、活跃字节、continuation size、clone/alloc、峰值内存。Shell 持久绑定属于活跃根，不能被优化器当作普通未使用变量释放。

### MEM-10：小对象内联、逃逸分析与标量替换（P1）

| 对象 | 候选表示 | 限制 |
|---|---|---|
| 小型 tuple/struct | SSA 标量、寄存器或栈 | 必要时重构完整值 |
| Option/Result 小标量 | 内联 discriminant + payload | 不牺牲完整整数取值或 ABI 校验 |
| 短 String | Small String / 内联 buffer | UTF-8、clone、切片与 FFI 一致 |
| 小 Vec/DirectArgs | 内联有限元素 | 不放大所有 `Value`、邮箱节点或 idle Actor |
| 小 Map | 紧凑连续条目，规模上升后索引 | 保留相等、顺序和覆盖语义 |
| 不逃逸闭包 | 直接调用、标量捕获或局部存储 | 不能硬编码旧热更新入口 |

优先编译器 SROA/escape analysis，之后根据类型尺寸分布研究运行时小对象表示。已有 `DirectArgs::Empty/One/Many` 与小表实现不重复引入。任何 layout 修改先确认 `size_of`、对齐、跨线程缓存行、Native/FFI/portable schema，内部布局不得成为持久字段 ID。

**验收：** 小对象与边界尺寸、未逃逸/已逃逸、跨 await、闭包调用、跨版本编解码；记录每 Actor/Value/消息节点字节数、分配数及 cache miss。若小对象优化使百万 Actor 常驻内存或大对象性能恶化，不设为默认。

### MEM-11：通用大型对象有界异步回收（P0）

**已有基础：** Table reclaimer 保留 resource slot/rows/bytes 至真正析构完成；Owned 迭代析构避免深层栈溢出，但仍会同步处理整条对象链。

**设计：**

```text
Alive --最后所有者释放/退休--> Detached（业务不可见）
      --小对象直接析构-----------------> Reclaimed
      --大对象/对象链--> Retired Queue --> Reclaiming --> Reclaimed
```

- 对最后一个逻辑引用解除目录可见性及 handle 访问，保证无仍可访问的 pin；在锁外处理析构。退休后仍占物理额度，真正释放完成才归还对应额度。
- 小对象继续内联析构；对深层 Owned 链、巨大 Vec/Map、Actor 大邮箱、旧状态等安全可转移数据，按对象数、估算字节和实际耗时执行有限批次，后台回收线程消费。避免重复把递归释放错误地认为已消除时间成本。
- 明确线程亲和性和析构效果。只有可安全跨线程且不要求当前线程及时释放业务资源的对象才可异步销毁；Socket、锁、NIF、回调、CodeImage 先完成规定的逻辑关闭和 pin 屏障。
- 回收任务携带剩余额度、分配器 identity 和必要 code pin；所有任务及字节有硬上限。队列满时按契约选择背压、有限协作式回收或安全同步回退；禁止丢弃回收任务或无限排队。
- VM shutdown 需停止新 admission，确保在途与退休对象正确完成/移交；不在 Actor 执行锁或目录锁内等待回收线程。后台线程的 panic/错误要可诊断，不能提前释放额度或遗失对象。

**验收：** 深链、大树、共享子对象、百万节点的受限测试、Actor 退出风暴、关闭中仍有 I/O pin、队列饱和、shutdown、回收器故障。比较 close 响应 P99、全部内存实际归还 P99、正常 Actor P99/P999、backlog 峰值和 CPU；不能只报告 close 变快而忽略未回收内存。

### MEM-12：Worker 分级内存池（P1）

基于 RV-07/12 与现有 MPSC 节点池、RegisterBuffers、native node cache，统一可测的分配类别与内存预算，不要求统一成一个全局锁池。

- 邮箱小节点使用适配尺寸的缓存或分段队列；执行帧缓冲用 size-class 复用；临时数据优先 MEM-06；大 Binary 使用已有适合的 allocator，避免复制进小对象池。
- 先比较当前系统 allocator、mimalloc 和已有 TLS cache；Linux/Windows 实际路径不同，不假设相同配置天然最优。
- 对自定义 pool 设置每 Worker、每 VM、每尺寸类的字节及数量上限；根据真实分配分布确定 class，不为冷 Actor 预分配空页。
- 只缓存已经销毁活值的原始存储，复用前初始化所有字段，清除旧引用、JIT 证明及业务值；保留对齐与匹配释放 API。
- 记录 pool hit/miss、跨线程释放、保留/活跃字节和退回 allocator 次数；无明显收益时保留简单路径。

**验收：** 不同尺寸及 Worker、并发初始化、分配失败、线程退出/VM shutdown、对齐、缓存满、跨版本复用；对照 alloc/op、CPU、RSS、尾延迟，不以缓存命中率独立证明优化有效。

### MEM-13：跨线程释放与批量归还（P1）

- 首先实测现有 allocator 的跨线程 free 与 TLS/shared pool 批次是否足够，避免重复实现 mimalloc 已有能力。
- 若远端 free 明确为热点，按 size-class/owner shard 建立有界 remote-free queue，批量归还已不含活对象的存储；不要让 Worker 线程 ID 成为对象永久可见身份。
- 所有发布/获取采用正确同步；远端线程退出后仍能归还对象。队列满回退到匹配 allocator 或有界同步路径，不无限增长。
- 内存配额与实际回收仍遵守 MEM-11；批量更新统计可有延迟，硬额度不得因批次出现重复返还或超过规定上限。

**验收：** 同 Worker 与跨 Worker 的不同释放比例、Work Stealing、Worker shutdown、批次满和空、并发生产者；A/B 对照 remote-free latency、锁/原子次数、cache miss、队列峰值和 RSS。

### MEM-14：高水位、碎片与主动收缩（P1）

**问题区分：** live object 不下降可能是引用泄漏；live 下降但分配容量不下降可能是池/Slab 保留；allocated 下降而 RSS 不降可能是 allocator/OS 驻留页和碎片。不能仅凭 RSS 断言泄漏。

**实施：**

- 记录各 pool/slab 高低水位、占用率、空页数、缓存年龄、保留容量与内存压力；给出可配置且有上限的收缩策略，避免每轮回合都 trim。
- 释放空 slab 页与过冷的大缓冲；保留代次及旧句柄拒绝信息，禁止直接搬动仍被访问的对象或重新使用已失效身份。
- 与 MEM-15 统一清理不再活跃的版本/类型缓存；与 allocator 支持的 purge/trim 接口适配，按平台实际行为报告，不保证立刻降低 OS RSS。
- 设计 `std_memory:trim()` 或管理面 equivalent（目标 API），默认受权限、速率和工作量限制，只处理可安全归还的缓存；不是全局 GC，不暂停全部 Actor 扫描根。

**验收：** 多次 10K/100K/1M 创建-激活-退休循环、冷热负载交替、碎片尺寸混合、trim 与活跃 Actor 并发；观察 live/reserved/RSS 曲线和复用收益，避免频繁收缩导致抖动。预期平台差异必须记录。

### MEM-15：类型、JIT 与热更新缓存生命周期（P1）

**源码证据：** `shape_cache` 的 `HashMap<[u8;16], Arc<S>>` 未见淘汰机制；另一个 Prepared cache 已有 32 项上限。不能把后者重复实现为新缓存，也不能未检查 key/ABI 就合并两者。

- 统计类型描述、codec、实例化、IR、JIT code、disk cache 和旧 CodeImage 的数量/字节；找出全进程强引用、弱引用与版本归属。
- 类型描述可采用弱引用 interning、有界缓存或 CodeImage 绑定，按 digest 与实际 schema 校验；清除缓存项不影响仍持有有效 Arc 的调用。
- 版本镜像 pin 持续至执行帧、旧状态析构、I/O completion、回调及宿主引用结束。只有确认无有效 pin 才卸载旧 native code；避免 TLS destructor 在 DLL 卸载后访问旧代码。
- 缓存键继续包含 Program/IR、编译参数、目标、ABI、链接库和计量模式；磁盘与进程内缓存分别治理。不得让同名函数或相似 schema 错误复用镜像。
- Native meter 的分配表及计量成本可以 profiling 后优化（例如小型追踪表/减少不必要的临时分配），但保留 begin/end、错误路径回收、宿主边界和 audit，不以关闭计量取得提升。

**验收：** 多 Program 同名函数、重复泛型实例化、连续数百次以上兼容/不兼容更新、旧回调与挂起帧、失败候选撤回、Windows DLL 卸载及 Linux native；统计 cache bytes/entries、旧版本 pin 与最终释放。不假定旧版本 pin 长期保留必然是泄漏，先确认持有者。

### MEM-16：内存统计、诊断与基线（P0，可提前开发）

优先建立可验证的内存观测能力，避免仅根据微基准猜测。已有 `OwnedStats`、native audit、Actor stats、等待/IO quota 应复用或统一汇总。

目标 API（设计示例，当前未宣称已实现）：

```cer
std_memory:stats()
std_memory:actor(actor_ref)
std_memory:allocator_stats()
std_memory:reclaimer_stats()
std_memory:trim()
```

| 指标类别 | 建议字段 / 定义 |
|---|---|
| 活跃逻辑内存 | actor_state、mailbox、retained_replies、continuation、owned_heap；明确是否重叠 |
| 临时内存 | arena_live、arena_capacity、frame_buffers、native_scratch |
| 共享内存 | shared_immutable_physical、logical_holders、pinned_backing |
| allocator | allocated_live、allocator_reserved、pool_cached、free_pages；能力不足返回 unavailable |
| 回收 | pending_reclaim_bytes/items、oldest_age、retire_latency、reclaim_latency |
| 代码 | jit_code_bytes、image_count、retired_image_count、pins_by_kind、metadata_cache |
| 分配事件 | alloc_count、free_count、allocated_bytes_total、clone_bytes、retain/release_count、remote_free |
| 系统 | Linux VmRSS/PSS（注明来源）、Windows WorkingSet/PrivateBytes（分别列出）、peak、CPU |

`total_allocated` 等名称必须明确是当前量、累计量还是高水位。共享 backing 物理字节不能被多个 Actor 重复计入 VM 总量。诊断读使用分片统计、采样或非阻塞聚合，不为每条消息强制获取全局统计锁。禁止暴露私有消息内容或凭据；按 Actor 的详细统计可限制权限和频率。

**验收：** 小规模已知分配与手工对账、共享值不重复物理计数、reclaimer 未归还前额度不变、Actor 退出、重复 trim、Linux/Windows 指标差异；无支持时明确缺项。比较启用/禁用高详细度采样的开销，正式性能数据采用相同 instrumentation 配置。

### MEM-17：循环引用防护与所有权验证（P0）

引用计数不能自动回收任意强引用环。UCell 不重新引入通用 GC 的前提，是限制可构造的强引用图，并明确宿主资源生命周期。

- 递归类型本身不等于引用环。审查 `Heap<T>`/`Owned<T>` 不可变构造、递归聚合、闭包、Frozen、ActorRef、FFI 和可变借用是否允许构造实际强引用环；已有 data-only 校验继续保留。
- ActorRef 是目标身份，不应通过互相保存 ActorRef 让整个 Actor 永不退出；生命期由现有 owner/lifecycle 管理。审查 runtime Arc/Weak 和 callback capture，避免宿主强环。
- 对需要反向关系的数据结构优先使用弱引用、稳定 ID/index 或拥有者控制的索引；新增 Weak 语义须明确升级失败、代次与线程安全，不默认暴露任意可变共享指针。
- 冻结数据只允许可安全共享的不可变引用图。构造器、FFI、wire decode、旧包加载与热更新迁移必须共同验证不变量；禁止伪造句柄或将短期借用藏入长期对象。
- 不将 Ref、资源句柄、Native pin 的外部生命期误当作普通引用计数；分别定义取消、关闭、移交、退出与错误清理。若未来确有循环图需求，优先考虑显式 owner 容器/region，而非重新扫描全部 Actor。

**验收：** 合法递归树/链表、共享 DAG、非法环构造或明确拒绝、弱引用失效、FFI 非法 handle、Actor 相互引用后退出、闭包捕获、跨 await/版本所有权负例；借助随机图模型与小规模并发交错测试验证回收结果。不要求支持尚未批准的任意循环引用类型。

### MEM-18：百万 Actor、内存回收与长稳验收（P0）

前置条件：执行最新 HEAD 的正确性回归，必要的资源、取消、热更新、跨平台功能已通过对应验收；性能专项与 RV-06/16、LC-30 共用基线，不能拿旧 SHA 的跑分当作新实现结果。

覆盖：对象表扩展性、临时区域回收、跨线程消息转移、独占/共享 COW、回收器积压、Actor 长期 idle、反复热更新、Native 卸载、网络半包与迟到 completion、异常及资源耗尽等。按第 5 节执行并保存原始报告，未执行项目明确标记。真实性能无显著收益或显著恶化尾延迟时，回退该项或保持实验开关；禁止通过减小工作量、减少输出/校验及关闭配额得到好看的结果。

---

## 4. 推荐开发批次和跨计划协调

| 批次 | 任务 | 交付物 |
|---|---|---|
| M00 | MEM-16/17（基础） | 当前 HEAD、代码/测试矩阵、统计定义、所有权/循环图契约、基线脚本 |
| M01 | MEM-02 | 受检 RC、generation 耗尽策略、并发及陈旧句柄回归 |
| M02 | MEM-01 | 遗留 Shared 可达性审计、兼容决议及安全清理 |
| M03 | MEM-03 | 全局表锁 profiling、分片实验、独立 A/B |
| M04 | MEM-09/08 | liveness/RC 优化器与差分测试（同 LC-27） |
| M05 | MEM-04/05 | 独占/共享表示、move/borrow 构造读取、消息边界消融 |
| M06 | MEM-07 | Actor 内存归属、冷态缓存生命周期、退出验收（同 RV-09/12） |
| M07 | MEM-11 | 大对象有界异步析构、额度、shutdown 与回收尾延迟 |
| M08 | MEM-06 | 不逃逸 POD arena，再扩展到 Turn/await/promotion |
| M09 | MEM-10/12 | 小对象布局与现有分配池优化，各自独立测量 |
| M10 | MEM-13/14 | 跨线程释放实验、高水位收缩及 trim |
| M11 | MEM-15 | 类型/镜像缓存、旧版本 pin 与卸载验证 |
| M12 | MEM-16/18 | 统计补全、全仓正确性、容量、长稳、性能验收 |

M00/M01/M02 可以与运行时正确性审查协调推进；不建议在已有正确性失败时叠加大量不相关的性能改造。每批可拆分成小提交，但必须保持单项可归因、可回退。

### 4.1 重叠任务责任矩阵

| MEM | 前两份计划的对应任务 | 统一交付点 |
|---|---|---|
| MEM-03/12/13 | RV-07、RV-12 | 现有 allocator、MPSC pool、Actor 目录和分片堆测量；避免重复建 pool |
| MEM-05/07/11 | RV-03、RV-04、RV-08、RV-09、RV-12 | 邮箱及 Ref quota、state/Frame/关闭与异步回收 |
| MEM-15 | RV-14、RV-15 | CodeImage 版本生命周期、缓存与卸载 |
| MEM-04/05/09 | LC-11、LC-22 | Move、Borrow、COW/Frozen 表示与跨 Actor 约束 |
| MEM-06/08/09/10 | LC-02、LC-03、LC-04、LC-27 | 统一效果/所有权分析、DCE、RC elision、escape、SROA |
| MEM-07/11/17 | LC-12、LC-14、LC-15 | 资源句柄、defer/using、状态回滚；析构顺序与逻辑关闭 |
| MEM-16/18 | RV-06、RV-16、LC-28、LC-30 | 一套统计、测试和正式 A/B，不重复跑相同验收 |

---

## 5. 功能、性能与回收验收标准

### 5.1 正确性门禁

- 执行实际支持的 Linux/Windows、MIR/VM、Shell、Cranelift、可恢复 JIT、LLVM AOT 测试矩阵，记录具体构建 profile/feature、命令及退出状态；平台不支持项列出原因，不伪造通过。
- 单元测试覆盖 RC、代次、重复释放、pin、分片、区域提升、失败归还、内存额度、对齐与 pool 回收。
- 并发回归覆盖最后引用竞态、跨 Worker move/释放、MPSC close/publish、取消与 completion、回收器饱和、跨版本 native 回调、VM shutdown。
- 编译器测试覆盖 SSA Phi、分支、循环、last-use、所有权负例、逃逸、借用挂起、显式析构和优化开关前后差分；每个 pass 运行必要 verifier。
- 根据当前环境与工具链支持程度运行 Rust Miri（适用纯 Rust unsafe 小模块）、Loom/状态模型（适用并发协议）、sanitizer 或 native memory audit；不能把不支持 JIT/FFI 的工具结果当全系统内存安全证明。
- 保持已知失败的原始测试与日志，按语义分类：当前缺陷、历史接口迁移、环境阻塞。不可把旧失败隐藏在 ignore 列表中宣称全通过。

### 5.2 正式 benchmark 场景

| 场景 | 规模/变量 | 必须核对 | 指标 |
|---|---|---|---|
| Owned alloc/read/retain/release | 1/2/4/8/16 Worker（按机器能力），共享/独占 | live 最终回到基线，句柄不重用 | ops/s、锁等待、RC/alloc、P99 |
| 临时对象/Arena | 标量、struct、Vec/Map；同步/挂起 | 输出与错误顺序、promotion | alloc/free、峰值、arena bytes、CPU |
| 大载荷 Actor 消息 | 小标量、1 KiB、64 KiB、1 MiB（符合额度） | 完整载荷、FIFO、取消、背压 | bytes copied、吞吐、P99、RSS |
| COW/Frozen | 多 Actor 持同一配置，独占和共享修改 | 旧视图不受影响，热更新版本正确 | 物理/逻辑 bytes、RC、复制成本 |
| Actor 容量 | 10K、100K、1M；idle/active/曾 active | 创建、退出、wait/Ref/资源数 | live bytes/Actor、peak RSS、回收延迟 |
| 大对象析构 | 深链、树、Map/Vec/Table，合法尺寸 | quota 实际归还、无遗漏析构 | retire/reclaim P50/P95/P99/P999 |
| 退出与分配风暴 | 成批创建/销毁、不同尺寸混合 | 无失效句柄，活对象可用 | allocator reserved、碎片、队列峰值 |
| 热更新 | 重复兼容/不兼容更新，保留旧 pin | 旧 frame/回调仍正确、失败回滚 | code/metadata bytes、旧版本清理时间 |
| 长期混合服务 | 稳定负载与尖峰、网络/定时/升级 | 所有成功数、业务状态、资源边界 | 吞吐、P99/P999、RSS 曲线、CPU |

### 5.3 可复现性能协议

1. 记录 baseline SHA、candidate SHA、独立构建目录、编译器/依赖、OS、CPU、内存、allocator、worker 数、CPU 亲和性（若设置）、负载、随机种子、测量周期、预热条件及统计开关。
2. 两个版本执行相同工作量与校验，独立进程，同机同负载同 worker，交替 A/B 至少 5 次；报告全部样本及中位数、波动，不只取最佳值。尾延迟需要足够的请求样本，不把五次运行当作五个请求样本。
3. 对大规模内存测试先小规模正确性，再逐步扩容；不够物理内存时记录环境阻塞，不能把交换分区带来的性能当作实现差异。
4. 分开记录构建/预热、steady state、停止准入、逻辑退休、实际回收完成、缓存收缩后的数据；区分共享进程峰值 RSS 与单个 Actor 真实占用。
5. 共享 CI 仅作正确性 smoke；正式性能优先独立机器。不要额外开启付费 Actions 或自动恢复已停用的 Dot 协作。
6. 长稳建议先执行 1 小时重复负载，稳定后再执行 8–24 小时。时长是建议验收方案，不是本次已运行结果；若环境不足，明确缩短与原因。

### 5.4 成功标准与取舍

| 类别 | 必须满足 |
|---|---|
| 安全 | 无新增 UAF、double free、泄漏、错误对象复用、绕过类型/代次、失效 pin；在可测范围全部通过 |
| 语义 | Actor 串行、消息顺序、取消、超时、状态提交/回滚、热更新和资源配额保持一致 |
| 资源 | 退休待回收数据受限；所有可归还额度最终恢复；残留内存可归因于活对象/版本/pool/allocator |
| 编译优化 | 有可检查的 IR 证据及实际执行分配/RC 数据，不能只依靠机器码偶然优化 |
| 性能 | 相比真实同机基线，目标指标有可重复收益，无不可接受的吞吐/尾延迟/常驻内存退化 |
| 可观测性 | 能区分物理、逻辑、缓存、退休及代码内存；统计自身成本可测 |

不预先指定任意固定提速倍数或绝对 RSS 门槛。根据 M00 真实基线、业务 SLA 和测试误差设定可量化目标；若候选仅在单一微基准受益但损害真实业务，默认不采用。可证明不需要结果的优化应核对实际分配为零的范围（例如无结果容器分配，不等于整个函数零分配）。

---

## 6. 工程执行与记录模板

执行环境允许时，先确认 `git rev-parse HEAD`、分支与工作树状态，重新核对本文件链接对应的源码是否已变化；若已有更新先读差异，禁止重复修复。使用仓库实际测试/benchmark 入口，禁止凭空假设工具名称或 feature 存在。下列命令仅作为通用 Rust 工作区示例，应根据当前 Cargo.toml 与平台适配：

```bash
git status --short --branch
git rev-parse HEAD
cargo check --workspace --locked
cargo test --locked -p ucellc-mir
cargo test --locked -p ucell-nested-vm
cargo test --locked -p ucell-value-runtime
```

正式修改前确认相关 native feature/toolchain 与现有集成脚本；上述命令不能替代全仓及跨平台验收。内存/性能改动不能以先堆积大量无关任务、最后一次性跑测试的方式进行；每个独立优化至少需要相应正确性门禁，正式跑分可集中在阶段结束执行。

### 6.1 每批记录格式

```text
任务 ID：MEM-xx / 关联 RV/LC ID
状态：TODO / IN_PROGRESS / BLOCKED / IMPLEMENTED / VERIFIED
审查基准 SHA：
实际新 SHA（如有）：
已有实现与缺陷证据：
根因及影响范围：
设计取舍、备选方案、兼容性：
改动文件与关键不变量：
测试命令、工具链、环境、退出码、通过/失败/忽略数量：
未执行测试及阻塞：
A/B 原始数据路径、样本、中位数、波动：
回收/额度/旧版本 pin 证据：
是否启用默认优化及理由：
剩余风险与后续依赖：
```

### 6.2 变更边界

- 继续遵守用户已有的固定分支、非强推、期望 SHA 和不覆盖并行修改的约束。本文不自行授权新分支、提交、合并、删除或付费运行；未获许可仅生成本地实施结果。
- 旧 Issue #2 已在此前协作中报告为删除，不能自动恢复该通道或假定 Dot 已验收。使用用户明确指定的现有协作通道；否则仅记录本地任务。
- 未经独立编译、运行和验收的修改标为 IMPLEMENTED，不标为 VERIFIED；没有新证据不编造性能结论或空提交。
- 本专项仅覆盖内存管理、所有权、回收与关联性能，不扩展为持久化恢复系统，不引入 SQL 作为语言运行时基础设施。

## 7. 最终目标

UCell 应当以明确的所有权和生命周期避免传统追踪式 GC 的全域扫描，并同时降低引用计数、分配、复制和同步成本。对于不可避免的共享数据采用受控 RC，对于不逃逸临时对象采用区域分配，对于大型对象使用有界延迟析构，对于 Actor 私有数据使用独立逻辑所有权与可验证配额。

最终验收并非宣称“没有 GC，所以一定快”，而是证明：正常程序无需全域追踪收集，内存安全契约保持成立，释放成本和尾延迟可观测、可解释，真实业务与百万 Actor 负载的内存和性能在同机 A/B 中得到验证。

> 本文件是第三份专项开发计划，当前只完成方案整理。未修改 UCell 仓库，未实施新增内存机制，也未运行新编译或性能测试。
