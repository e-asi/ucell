# UCell VM / Actor 运行时性能优化专项执行计划

> 文档版本：v1.0（2026-11-29 讨论汇总）  
> 用途：直接作为 UCell 下一阶段源码审核、开发、回归和性能验收的执行依据。  
> 审查基准：`e-asi/ucell`，`opt/actor-runtime-performance-20261129`，前次实际读取的 HEAD 为 `f2908bb8479b8610dd7dc70724324d2b767bc140`。执行时以实际 HEAD 为准。  
> 配套文档：《UCell .cer 语言扩展与编译器性能优化专项执行计划》。

---

## 0. 执行摘要

目标不是只提高某个微基准的 QPS，而是形成一个具有高吞吐、低延迟、低常驻内存、可预测调度、跨平台 I/O 和安全热更新能力的原生 Actor VM。优先级为 **正确性 > 可验证的资源边界 > 性能 > 实现复杂度**。不得通过减少实际工作量、改变消息语义、关闭检查或弱化测试来获得跑分优势。

本计划将前面讨论归纳为三大阶段：

1. **R0 正确性收口**：热更新准入、锁顺序、Control Handler 停驻、RPC 回复额度与生命周期、MPSC 发布中断、后端一致性、跨平台回归。
2. **R1 热路径优化**：建立真实基线，依次分析直接消息、RPC、状态、邮箱分配、定时器、调度、Actor 常驻内存与网络 I/O。
3. **R2 体系扩展**：大规模热更新、冷热结构与原生状态布局完善、跨平台一致性和长期稳定性，形成可重复验收的性能报告。

P0/P1/P2 表示各类别内的优先程度，不代表可以越过依赖。尤其是标为 P0 的性能项必须在正确性门禁后执行。

### 0.1 现状与证据边界

本计划来自此前已读取的仓库工程记录和重点源码，不是新的全仓运行测试。前次阅读的 [Actor 性能专项工程记录](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/docs/工程记录/Actor性能专项优化-2026-11-29.md) 包含已实施的 21 批改动。后续验收状态、分支和文件路径应重新确认。

| 分类 | 已掌握的信息 | 本计划的处理方式 |
|---|---|---|
| 已有实现 | 直接 send/request/receive、MPSC 节点池、统一邮箱 quota、Ref 分块序号、Worker 寄存器缓冲池、稠密/稀疏 Actor 目录、热状态缓存、JIT 专用消息入口、退出事件驱动回收、批量窃取等 | 保留；先验证覆盖面与实际效果，不重复造轮子 |
| 源码发现 | Gate 快路径无在途准入计数；部分阻塞准入持 Gate 后等待 Actor；直接 Ref 回复聚合字节额度未见统一；部分普通 call 持锁等待 MPSC 发布；定时器固定 tick 和 sweep limit | 分别建立定向回归或压力测试，确认可达性后修复 |
| 已知历史阻塞 | HTTP 在线热更新超时、半包连接退出回收间歇失败、Shared 历史测试与当前禁用策略冲突、Linux Native Owned 支持限制 | 按当前 SHA 重现与分类，不假定现状仍相同 |
| 历史跑分 | 旧提交曾报告百万 Actor 创建、消息吞吐、峰值 RSS；共享机器与旧构建产物均有限制 | 仅用于定位优化方向，不能作为最新版验收或性能承诺 |
| 未验证方案 | 分段队列、原生状态、分片时间轮、亲和性、渐进式更新等 | 实现前明确语义，独立 A/B；不预先承诺倍数 |

此前协作的 Issue #2 曾被报告为已删除，不能将其当作可用的任务通道或恢复已暂停的任务。若继续采用 Issue 协作，必须先由用户指定有效的新通道；本地执行也可以直接使用本文的检查点。不要自行新建 Issue、开启付费 CI 或假定 Dot 已测试。

## 1. 全局工程契约（每一批均适用）

- 保持既有 Actor 单实例串行性、消息顺序约定、按 Ref 选择性接收、取消、超时、背压、生命周期、监督、资源配额与版本隔离。
- 保持本地/远程请求的失败类型和交付契约；禁止在回退路径重新执行已发生的业务副作用。
- `Result::Err` 是正常业务返回，当前候选状态提交规则不能暗中改成回滚；新回滚机制见语言专项，必须显式设计。
- 旧执行帧和 I/O completion 持有正确 CodeImage pin，未完成的回调不得执行已释放代码。
- 保留 Windows 与 Linux 的实现差异，禁止将仅 Linux 的实验路径默认为所有平台可用。
- 维护每 VM/Actor 的消息槽、字节、等待、堆内存、fuel、deadline 和输出限制；若优化改变资源计量方式，先规定规范并经兼容性评审。
- 不重新启用已禁用的通用可变 `Shared<T>` 来绕过所有权或测试。资源共享应使用现行 table/atomic/mutex 等明确能力。
- 分支默认沿用固定优化分支；禁止修改 main、强推、覆盖并行开发或隐式合并。提交前核对 HEAD，使用安全的非强制更新/期望 SHA 机制。
- 每批提交包含实际变更、必要测试、工程记录、验证事实和遗留风险；编译、正确性、性能三类结果单独记录。
- 若无法运行 Rust/Cargo、OTP 或对应平台，不编造结果；仅写明静态审核范围、未验证事项和下一轮命令。

## 2. 总体任务与依赖

| ID | 优先级 | 任务 | 前置 | 主要验收 |
|---|---|---|---|---|
| RV-00 | P0 | 锁定源码与测试基线、完善诊断 | 无 | 可重现 SHA、工具链、原始日志 |
| RV-01 | P0 | 热更新 Gate 准入屏障与锁顺序 | RV-00 | 不漏在途发布，不死锁，不越过 Prepared |
| RV-02 | P1 | HTTP Control 停驻与等待分类 | RV-01 | 可排空、正确 pin、超时可恢复 |
| RV-03 | P1 | 直接 RPC 回复额度和生命周期 | RV-00 | 槽/字节额度精确，关闭/取消无泄漏 |
| RV-04 | P1 | MPSC 关闭、断链及阻塞折叠 | RV-01 | 不长时间阻塞，FIFO 与退回语义保留 |
| RV-05 | P1 | 全引擎与跨平台正确性收口 | RV-01~04 | 现行范围完整回归及失败分类 |
| RV-06 | P0 | 正式基线与消息分阶段 profiling | RV-05 | 五次以上可对照原始结果 |
| RV-07 | P0 | 分段 MPSC、节点/缓冲池与批量发布 | RV-06 | 消息吞吐、分配与 P99 同机 A/B |
| RV-08 | P0 | 直接消息与 RPC 专用指令、零冗余转移 | RV-06、03 | 内联/回退一致、无隐藏拷贝 |
| RV-09 | P0 | Actor 原生状态与热状态回收 | RV-06、01 | 提交/回滚/版本安全、实际减少编解码 |
| RV-10 | P1 | 分片等待注册表与时间轮 | RV-06、03 | 同时到期风暴、取消、时间边界 |
| RV-11 | P1 | 自适应调度、公平性与 Worker 亲和性 | RV-06 | 公平、尾延迟、负载均衡 |
| RV-12 | P1 | Actor 冷热分离、紧凑目录与资源回收 | RV-06、09 | 活跃/空闲/曾活跃 Actor 的实测内存 |
| RV-13 | P1 | Linux/Windows 网络 I/O 优化 | RV-05、06 | 实际协议负载、背压、取消与 pin |
| RV-14 | P1 | 渐进式大规模热更新 | RV-01、02、09 | 版本隔离与迁移失败语义 |
| RV-15 | P2 | JIT 代码缓存、可观测性、长期回收 | RV-05、06 | 代码 pin、缓存上限、性能成本可控 |
| RV-16 | P0 | 完整功能与真实性能最终验收 | 全部已选任务 | 全仓/双平台、A/B、长期稳定性 |

未满足前置时可以继续做不依赖的设计、诊断和回归测试，但不得把未通过的提交当作性能基线。

---

## 3. R0 — 正确性优先修复

### RV-00：源码、复现、日志与诊断基线（P0）

**实施**：记录当前 HEAD、工作区状态、工具链、平台、构建参数、测试列表；读取当前性能专项工程记录与后端限制。针对 HTTP 热更新、RPC、邮箱和退出回收补足最小可复现信息。不要仅根据测试名称修改实现。

**诊断字段**：Actor ID/类型、当前 Handler/turn、CodeImage 版本和 release、等待类型及 ticket、业务/控制标记、是否 ready、完成事件是否已产生/已交付、邮箱槽/字节、准入阶段/在途数、调度 token、截止时间。详细诊断应按需启用，正常热路径避免昂贵锁和全域扫描；不记录凭据与业务敏感载荷。

**验收**：同一失败在指定 SHA 可定位；无法复现的间歇问题记录次数、随机种子、时序钩子和环境。历史报告不得自动认定为当前失败。

### RV-01：热更新准入屏障与锁顺序（P0）

**源码定位**：

- [scheduled_actor_release.rs:18-25](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-nested-vm/src/scheduled_actor_release.rs#L18-L25)：`Gate::admit` 非 active 时直接返回 `Ok(None)`。
- [scheduled_actor_release.rs:50-60](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-nested-vm/src/scheduled_actor_release.rs#L50-L60)：发布开始设置 Gate active/pause。
- [scheduled_actor.rs:128-173](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-nested-vm/src/scheduled_actor.rs#L128-L173)、[661-706](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-nested-vm/src/scheduled_actor.rs#L661-L706)：普通请求/直接 send/调度令牌。

**风险**：快速准入读取 active=false 后，生产者仍可能停在发布之前。更新线程无法只靠此标志证明所有旧准入已经完成。Draining 中普通准入可能持 Gate 锁等待执行锁，而 Actor 执行中反向获取 Gate，存在 ABBA 条件。以上是源码风险，具体可达交错需用回归证实。

**实施方案**：

1. 设计 Gate 原子状态机：Open / Draining / Preparing / Prepared / Committed / Released，以及外部准入与因果 continuation 的资格；不直接用一个 bool 表示全部状态。
2. 使用 RAII admission guard 记录获准且尚未完成发布的操作；计数与阶段转换必须具有同一线性化协议，例如打包原子状态+计数，或 epoch/分片计数+严格握手。不能用两个互不协调的 load/store。
3. Open 快路径不持有全局 Mutex；Draining 阶段拒绝新外部请求，保留已准入因果工作；准备前关闭 continuation 准入，并有界等待所有已获准发布完成。
4. 不持有 Gate、Owner 全局锁等待 Actor 执行锁。若需管理锁，按固定锁序并使用 try_lock/可重试协议。核对 inline call、直接 request、取消、spawn/startup、远程 ingress、shell 更新等入口是否绕过屏障。
5. Prepare 与 Commit 重检成员身份、队列、epoch、代码 pin 和 revision；失败时恢复原准入状态并重新调度需要恢复的任务。保留已有明确的 Prepared/Committed ticket 语义，不擅自改变 host 丢弃 ticket 的契约。
6. 性能关注：避免每条消息都争用一个热点全局计数器；先做正确实现，再按 Worker/epoch 分片 A/B。

**回归**：生产者获准后暂停 → 开始 drain → 检查无法提前提交 → 恢复生产者；双向 Actor 请求与发布并发；Prepared 时迟到提交被拒绝；取消/关闭/过期 guard 必须归还；多 VM 锁序；旧 CodeImage 仍可安全完成已获准操作。使用可控 barrier 而非不稳定 sleep 复现；如可行对最小原子协议使用 Loom 或等价模型验证。

### RV-02：HTTP 在线热更新停驻语义（P1）

**源码定位**：[scheduled_actor.rs:1449-1452](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-nested-vm/src/scheduled_actor.rs#L1449-L1452) 的 pause 条件与 [scheduled_actor_release.rs:36-40](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-nested-vm/src/scheduled_actor_release.rs#L36-L40) 的 settled 条件不完全一致。另 [register 1027-1059](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-nested-vm/src/scheduled_actor.rs#L1027-L1059) 表明普通标准 I/O 可经 `WaitSource::Rpc` 注册，因此仅判断 `WaitSource::Io` 不足以覆盖真实 I/O 语义。

**实施**：引入可观测的逻辑等待类别（业务 I/O、可安全停驻控制等待、定时器、Ref、其他 effect），区分物理传输 source 与逻辑 effect；统一暂停、settled、rebind 和完成消费资格。允许需要结束的 I/O 完成在正确 pin 下继续推进；仅经过可安全 rebind 校验的 stateless 控制等待可保持停驻。明确旧等待 ready 但未消费、取消胜出、超时、Prepared 后新通知、Abort/Release 的重新唤醒。保持当前不安全迁移拒绝机制。

**验收**：HTTP idle accept、活跃请求、半包连接、TLS/普通连接（已有支持范围）、控制等待与业务请求混合、完成发生于 drain/prepare/commit 各窗口、超时后继续旧版服务，且未重复请求或丢失资源。历史 `DeadlineExceeded` 和 `Draining` 要求附实际 wait/IO/business 计数定位，不能直接认定为唯一根因。

### RV-03：直接 RPC 回复额度与取消清理（P1）

**源码定位**：[scheduled_actor.rs:360-380](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-nested-vm/src/scheduled_actor.rs#L360-L380)、[1288-1328](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-nested-vm/src/scheduled_actor.rs#L1288-L1328)；普通 [WaitRegistry](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-nested-vm/src/wait_registry.rs) 已有 reply_budget。直接 Ref 路径有 4096 项数量上限，但此路径未见与所有普通回复统一的字节预留。

**实施**：

- 核对直接完成槽、DirectRefBox、普通 RefMailbox、WaitRegistry 和远程回包的额度与生命周期。设计一致的单回复及域/Actor 聚合额度；配置允许的差异要公开。优先在请求准入前预留，避免目标业务成功后无法交付结果。
- 回复槽的 pending、ready、claimed、consumed/cancelled 使用 RAII 票据；真实逻辑 payload 成本准确计算，避免双重计量。预留策略不能让无关请求被永久饿死。
- 立即完成的 Ref 和移入 HashMap 的旧槽遵循相同规则；关闭清除时明确哪些尚未完成的目标请求应取消并唤醒，避免仅 drop entry 导致挂起资源长时间保留。
- 区分 receive 等待超时和请求取消：现行 receive 超时允许迟到回复，不能自动取消或删除；用户显式取消时才按语义清理。
- 保持 Ref 选择性接收、FIFO、schema 校验和迟到回复边界。错误回复也需要计量。

**验收**：大小回复混合、极限配额、4096 个请求、立即/排队/Driver 回退、取消与回包竞争、乱序、超时后再次 receive、目标关闭、调用方退出、热更新；断言额度回到初始值、无双回包、无泄漏、未接受的请求不执行副作用。

### RV-04：邮箱发布中断、关闭与锁持有时间（P1）

**源码定位**：[mpsc_inbox.rs:178-247](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-nested-vm/src/mpsc_inbox.rs#L178-L247)、[scheduled_actor.rs:620-639](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-nested-vm/src/scheduled_actor.rs#L620-L639)、[1421-1437](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-nested-vm/src/scheduled_actor.rs#L1421-L1437)。

**风险**：MPSC head 已交换而前驱 next 尚未发布时，`pop()` 会 spin/yield；普通 call 持执行锁折叠固定前缀仍可能等待被抢占的生产者。关闭时已获准但尚未链接的节点可能延后回收。不能因为正常调度使用 `pop_ready` 就认为所有路径非阻塞。

**实施**：

- 为普通 call 与直接 send 设计统一的可排序准入序号或可重试合并，未完成前驱发布时不持执行锁长时间等待。必要时将请求放入同一准入流或显式 Busy 回退，保留原参数和 quota。
- 关闭与在途生产者采用明确的 seal/retire 握手；成功接收、拒绝、丢弃和最终析构都只释放一次。
- 断链时避免重复空调度形成忙循环；在生产者发布完成后可靠唤醒；调度 token 双重检查必须维持先前已修复的内存序。
- 不改变现有单生产者/全局顺序契约；优先保留已有经过验证的链表实现，分段队列独立在 RV-07 评估。

**验收**：交换 head 后暂停、多个生产者交错、直接/普通 call 混合顺序、close 与 publish 竞争、取消和背压、共享池/线程退出时内存回收。压力测试与必要的 Miri/模型测试单列，不能代替平台运行验收。

### RV-05：全引擎和跨平台正确性收口（P1）

- 用当前 SHA 重跑 Workspace、VM、Scheduler、Mailbox、Network、Eval、Native/CLI/Actor 集成测试及相关 JIT/LLVM 回归。
- 保持 MIR、Cranelift JIT、可恢复 JIT、LLVM AOT 在布尔输出、算术溢出、类型、fuel、取消、错误传播、所有权和 stdout 捕获等方面的统一语义（独立无计量模式必须显式标注，不拿来与受管配额语义混比）。
- Linux Native Owned：核对现有限制；补实现或明确为尚未支持，不能把平台限制误报为已通过。
- Shared<T>：确认当前拒绝测试和历史失败的具体来源，迁移旧业务用例到现行资源模型，保持原业务断言；不得跳过原回归或为通过测试恢复已禁用功能。
- 半包连接：覆盖主动 stop、RST/FIN、部分发送/读取、取消与 kernel completion 竞态、连接与 pin 回收。
- CI 免费额度或 runner 异常只说明环境阻塞，不属于代码测试通过/失败的证据；不未经用户授权触发收费工作流。

**门禁**：当前范围的正确性全部通过；如果明确尚不支持的能力仍有负例，记录产品契约、拒绝原因和原测试迁移方式，不能把未处理的失败简单移出统计。

---

## 4. R1 — 性能基线、消息与状态热路径

### RV-06：正式性能基线与分阶段 profiling（P0）

**先做对照，不先猜瓶颈。** 旧跑分只提示内部消息吞吐可能是主要短板。当前代码已经有不少优化，收益必须测量。

建议将性能场景拆为：

| 场景 | 隔离变量 / 计数要求 |
|---|---|
| Actor 创建/销毁 | idle、active、曾 active 后 idle；真实创建数、退休数、退出通知 |
| 单生产者消息 | 固定目标、多个目标、小标量与大 payload |
| 多生产者消息 | 1→1、N→1、N→N、同/跨 Worker，邮箱满与空 |
| RPC | eager leaf、callback、Driver、Ref receive、乱序、超时、远程 |
| 状态 | 无状态、小标量、大 Map/Vec、只读/更新，快照和迁移 |
| 定时器 | 稀疏、集中到期、取消风暴、重复注册 |
| 调度 | 短任务与长任务混合、负载不均、空闲唤醒 |
| 网络 | TCP、HTTP、WS 等现有协议，连接数、payload、keepalive、TLS 分组 |
| 热更新 | 只换代码、增加/修改状态、活跃连接、规模与故障 |

分阶段采样：Handler 路由、Actor 目录 lookup、quota reserve/drop、MPSC alloc/publish/pop、调度 enqueue/wake、Frame 建立/复用、JIT callback、fuel、状态编解码、Ref 注册与回包、锁等待、跨线程释放。通过采样与计数定位主因，关闭 instrumentation 的正式 A/B 也要执行。

同机 A/B 采用独立构建目录、独立进程、相同 worker、输入与版本固定；基线与候选交替执行至少五次，防止共享机器、温度、编译缓存和频率波动误导。详见第 8 节。

### RV-07：MPSC 分段化、分配器与批量发布（P0）

**已有基础**：惰性 stub、TLS 节点池、共享有界回收池、非阻塞 pop_ready、固定快照折叠。当前单消息仍有节点分配/复用、head RMW、next 发布、quota 与调度原子操作。

| 方案 | 优势 | 代价 / 风险 | 建议 |
|---|---|---|---|
| 保留逐节点 MPSC + 改进池 | 改动小、易回退 | 多次原子与节点局部性差 | 首先测量 |
| 分段/块式 MPSC | 连续槽、摊薄分配和元数据 | 空段保留、发布洞、ABA、回收复杂 | 作为受控实验 |
| 有界环形缓冲 | 连续布局、固定容量 | 百万 idle Actor 的预分配浪费，满额与无界语义不同 | 仅对适合的高活跃类型 |
| 同 Worker 批次/局部 staging | 降低跨线程争用 | 不能越过其他生产者、不能隐式重入 | 后续按实测决定 |

**实施**：先分析当前节点大小、CachePadded 布局、分配次数、共享池查找；按类型/尺寸分池，保持严格总内存上限。实验分段式邮箱时惰性分配块，小型 DirectArgs 内联，按可证明的有序发布协议批量入队；禁止让一个大 producer batch 饥饿其他 Actor。共享回收/跨线程释放只缓存已无活值的存储；使用合适的安全 reclamation，避免悬挂指针。批量归还槽/字节必须符合精确背压契约，不能凭空增加可用额度。

**验收**：不同 payload 和生产者数的吞吐、P99、CPU、alloc bytes/op 与 RSS；无界与有界、空闲 Actor、close/断链、背压及 FIFO 全套回归。候选没有明显收益或恶化尾延迟时保留原路径。

### RV-08：直接消息与 RPC 热路径（P0）

**已有基础**：DirectArgs Empty/One/Many、直接 send/request/receive、JIT 专用回调、按签名密集 Handler 查找、Ref 分块 ID 和同步回复临时槽。

**实施顺序**：

1. 从 profiling 验证解析 ActorRef、callee 路由查找、Arc 增减、quota、Ref 哈希、Frame reset/构建各占比；检查同 worker 与跨 worker 的差异。
2. 对 JIT 已知的 Actor 类型和 Handler ID 生成不可变专用调用 metadata；避免每次解析字符串或构造临时 Record。路由缓存必须绑定 CodeImage/catalog generation，校验目标 VM、actor_type、关闭状态；稳定标识不可被旧缓存误用。
3. 同 worker 快速发送仍经过目标 Actor 邮箱与调度串行规则；eager RPC 仅针对已证明无重入、无挂起/副作用风险且满足额度的目标，禁止任意跨 Actor 内联。
4. 扩展最后使用/所有权转移，避免 payload Vec 中转和重复 clone；一旦走回退路径应保留参数、Ref 与已发生的效果。小回复内联槽跨切片时按需分配。
5. 选择性 Ref 保持直接索引，不遍历无关消息；完善多 Ref 选择与生命周期，不以更快为由改写到达顺序。
6. 检查高频共享 fuel 原子操作，允许经证明的批量精确计量或纯段一次计量；禁止重新引入导致兄弟请求误拒绝、退款倒退的投机租约。

**验收**：0/1/多参数、小/大对象、不同 VM/版本、同步完成与让出/挂起、同 worker/跨 worker、取消、超时、quota、拒绝、双向请求、热更新期间旧 pin、异常输出。A/B 对比每条路径并确认结果数/状态一致。

### RV-09：Actor 原生状态布局与热状态缓存（P0）

**现状**：[async_actor.rs:174-271](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-nested-vm/src/async_actor.rs#L174-L271) 的 HotState 仍使用 `Vec<Value>` 与原始 WireValue 快照；当前优化已经减少重复编解码，但通用表示、分配及 commit 仍有成本。eager 完成路径可保留 hot_state/cached_burst，曾活跃后长期空闲 Actor 的额外缓存需要单独测量。

**推荐设计**：

- Phase A：先增加缓存驻留计数、过期/预算，Worker 级有界缓存，空闲 Actor 可回收 Frame/HotState；保持原快照 API 和提交点。不能持有跨版本无效 frame 或 JIT 证明。
- Phase B：编译期生成 StateLayout（字段稳定身份、类型、对齐、offset、版本）；先选择小型 Copy 标量/固定布局，JIT 直接读写候选状态。复杂 Owned、动态集合先保留通用路径。
- Phase C：独占所有权时复用原生存储；需要回滚时采用候选缓冲或 dirty-field 日志，确保失败前已提交状态不变；不能把“原地写”直接等同于“可回滚”。
- Phase D：通过快照/远程/迁移时的 portable 编解码桥保持格式与类型检查；不能用机器地址或 layout offset 当持久字段 ID。版本切换重新校验布局与执行帧缓存。

**验收**：标量状态只读/更新、混合字段、运行时故障和取消回滚、业务 Err 正常提交、输出/回复可观察顺序、快照、迁移、代码更新后旧/new frame、百万曾活跃 Actor idle 回收。测状态提交次数、编解码 bytes/op、alloc、RSS、吞吐和 P99。

### RV-10：等待注册表、分片定时器和时间轮（P1）

**现状**：[wait_timer.rs](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-nested-vm/src/wait_timer.rs)、[wait_registry.rs:107-137](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-nested-vm/src/wait_registry.rs#L107-L137)、[436-473](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-nested-vm/src/wait_registry.rs#L436-L473)。默认 5ms tick，服务启动时每次 sweep limit=256；理论约 51,200 个堆条目/秒（不计执行成本），不是实际测得的等待完成吞吐。失效 heap 条目也消耗 sweep 预算。

**方案**：先实现自适应有界 drain、按下一个到期点休眠、及时清理 stale entries；随后对比二叉堆分片与分层时间轮。推荐在百万等待场景下试验 Worker/VM 分片、近时限细粒度轮、远时限粗粒度轮及 overflow heap。注册/取消均使用 ticket generation，确保每个事件只交付一次。不要因分片或时间轮改变同一时刻 deadline 优先、late completion 以及 `after 0` 的规则。

**验收**：10K/100K/1M 同时到期、长短定时混合、取消后旧 ticket 不命中新请求、RPC/IO/deadline 竞争、时间轮边界与回绕；统计实际 deadline lateness 的 P50/P95/P99/max、CPU、堆槽、内存和公平性。空闲时无无意义高频唤醒。

### RV-11：Scheduler 公平性、自适应时间片和亲和性（P1）

**现状**：[ucell-scheduler/src/lib.rs](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-scheduler/src/lib.rs) 已有 M:N、本地 FIFO、Injector、批量窃取、idle 位图和 10ms park 超时保护；Actor burst 已按 backlog 选 1/4 slice，并有 512 turn 上限。不能把这些当作尚未实现。

**实施**：

- 保留 reduction/fuel 的语义和硬上限，在调度层依据实测运行时间选择 quantum/burst；不把 wall clock 替代语言计量。
- 对 Actor 引入软 Worker 亲和性（不是永久绑核），优先使用 warm cache 与本地内存，过载时允许窃取；避免一热 Actor 长期霸占 Worker。
- 对外部 Injector 分片、idle 唤醒及 donor 选择逐项实验；验证无 lost wake、无 shutdown admission 漏洞，10ms 超时不应成为正常唤醒延迟。
- native 长阻塞操作放入受限阻塞池或经可暂停安全点执行；不可将同一个 Actor 的 Handler 随意迁到并发线程写 state。保留取消、quota、CodeImage pin、结果序列化和线程安全契约。
- 监控每 Worker runnable、迁移、steal success/retry、实际 slice 时间与排队时长，默认低成本。

**验收**：单 worker hot task + 新入队任务、短/长任务混合、极端负载不均、跨 worker 取消、停机竞争；不仅测最大吞吐，还测 P99/max、最大服务间隔、公平性和 CPU 占用。所有参数先单独 A/B，再确定默认值。

### RV-12：Actor 常驻结构、目录和资源回收（P1）

**现状**：[ScheduledActor 结构](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-nested-vm/src/scheduled_actor.rs#L454-L470) 含多个 Arc/Weak/Mutex、直接邮箱与管理信息；[actor_directory.rs](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-nested-vm/src/actor_directory.rs) 已有 64 shard、稀疏/稠密 64 槽页和升降级机制；并发资源已做 owner 反向索引，退出已按事件驱动回收。

**实施**：

1. 记录 `size_of`、对齐、真实堆分配和 RSS/私有内存；分 idle、active、曾 active、不同 mailbox capacity。
2. 将大多 Actor 不使用的 RPC 表、监视/链接、退出信息、调试、I/O、迁移上下文按需分配或 VM 共享；保持热字段在少量 cache line 内，避免伪共享。不要只用字段字节相减预测 RSS。
3. 目录优先优化实测 lookup 和页浪费，不复用旧 Actor ID 或削弱类型/代次校验；减少重复 owner/目录查找，析构继续在锁外进行。
4. 优化退出事件队列、有界批量资源回收、跨线程释放、Frame buffer pool；空闲时及时归还大型缓冲。记录 reclaimer backlog、保留额度及回收尾延迟。
5. 若实测分配器竞争突出，比较现有 allocator、线程本地/分级 slab 或适配 mimalloc 的方案；不要重复实现已有效的分配缓存。

**验收**：10K/100K/1M 创建、逐步激活、回到 idle、退休一半、全部清理、重复创建和稀疏 ID；核对 live 数、资源句柄、RSS/working set（注明定义）、高水位、回收 P99。示例：每 Actor 节省 128 B，百万实例理论约 122 MiB；这是结构节省估算，不是 RSS 保证。

### RV-13：网络 I/O 与跨平台（P1）

- 延续 Linux epoll、Windows IOCP/AcceptEx 现有实现，核对 reactor、accept、read/write、连接关闭及 native pin 路径。
- 分析每连接缓冲分配、拷贝、跨线程通知、全局队列锁、write 队列计数。当前 Linux 已做剩余字节 O(1) 计数、直接读入目标 Vec、EINTR 重试有界，先回归后优化。
- 配合语言专项的 IoData/Binary 切片，设计 scatter/gather（Linux writev/sendmsg，Windows WSASend）及部分写游标；TLS/特殊后端按需有界合并。异步 I/O buffer pin 与完成释放严格配对。
- 通过连接亲和性、分片 reactor、合并通知与事件批次减少争用；不得忽略慢连接和写背压，不能用更大的无界缓冲换吞吐。
- HTTP/WS/其他已有协议测试中覆盖半包、多包、keepalive、并发、请求/连接限额、恶意帧长度与解析校验。协议防护不能在基准模式关闭。

**验收**：Linux/Windows 分别运行同负载（本机与跨机器单列）、短/长连接、慢读/慢写、TLS 单列、大小包、关闭与热更新；报告吞吐、P99/P999、连接内存、CPU、syscall/请求、拷贝字节和资源回收。

---

## 5. R2 — 热更新、JIT 生命周期与系统收口

### RV-14：百万 Actor 渐进式热更新（P1）

**现状**：[scheduled_actor_release.rs:86-156](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-nested-vm/src/scheduled_actor_release.rs#L86-L156) 协调 prepare 收集 Actor、try_lock 执行锁、准备 replacement，并设有 8 MiB 累计替换数据限制。大规模有状态组可能遇到停顿、容量和迁移开销，不能直接解除上限。

设计两类显式发布模式：

| 模式 | 设计 |
|---|---|
| 兼容代码更新 | 稳定函数/Handler identity，原子发布新版入口表，新调用使用新版，旧执行帧持旧 image；兼容性验证后不必重建所有状态 |
| 状态结构更新 | 按 Actor 安全点分批迁移，每个实例有版本、迁移状态和候选校验；无法同时迁移时明确新旧共存与路由约束 |

渐进更新并不等同于现有全组原子更新。必须保留现有强一致模式，另行定义逐 Actor 或分批模式的可见性、失败回滚和提交边界。不要承诺跨批已经产生的外部效果可以撤回。旧版本数量、内存、等待、pin 和迁移并发有上限，支持阻塞/拒绝不安全更新。尊重项目目标：不引入 SQL 或数据库来替代语言 VM 的热更新，也不额外开发用户未要求的崩溃恢复体系。

**验收**：代码-only、字段增改、不同旧版本迁移、空闲/繁忙/等待 Actor、百万规模、迁移失败、取消、迟到消息、并行发布、旧版本卸载；记录服务中断窗口、各阶段耗时、P99、并存内存和旧版本回收时刻。

### RV-15：JIT 缓存与可观测性（P2）

保持已经修复的 Program 镜像隔离；缓存键覆盖实际源码/IR、编译选项、target/ABI、链接库版本、代码映像和计量模式。区分进程内镜像缓存与磁盘缓存；有界淘汰，先确认无执行帧/回调/IO pin 才卸载。LLVM/Cranelift 共用语义契约；在支持的平台复测跨 Program 同名函数、重复加载/卸载和失败缓存不污染其他程序。

建议可选 profiler/诊断：Actor 数量与状态分布、每 Worker 队列/窃取、邮箱消息和字节高水位、RPC retained bytes、等待到期延迟、Frame alloc/reuse、native code bytes、资源退休 backlog、版本 pin、CPU/RSS。支持抽样、聚合、低成本默认路径。优化日志不可输出私有消息内容和凭据。

### RV-16：最终回归、长稳和性能验收（P0）

先小规模功能，再压力测试，再正式 benchmark。全仓当前范围正确性通过后执行完整 A/B。至少覆盖 Linux/Windows、单 worker 和多 worker、10K/100K/1M Actor、长时间创建/退出/网络/定时器/热更新混合负载。对旧代码 image、待处理 Ref、等待注册、资源额度、连接和分配器高水位的回归必须可解释。

性能不达到预期并不代表应该削弱正确性；回退无效优化、记录负结果，保留通过验证的独立改动。

---

## 6. 推荐实施批次（延续前 21 批的编号仅作参考）

| 批次 | 任务 | 产出 |
|---|---|---|
| 22 | RV-00/01 | Gate 设计、并发回归、准入与锁序修复 |
| 23 | RV-02 | HTTP 控制等待/发布诊断及定向修复 |
| 24 | RV-03/04 | RPC quota、发布断链、关闭取消回归 |
| 25 | RV-05 | 全引擎和 Linux/Windows 正确性收口 |
| 26 | RV-06 | 可重复基线、profiling、热点归因 |
| 27 | RV-07 | MPSC 节点池/分段队列消融 |
| 28 | RV-08 | JIT 直接消息/RPC 进一步优化 |
| 29 | RV-09 | 热状态回收与原生布局分期 |
| 30 | RV-10 | 分片等待/时间轮及集中到期压力 |
| 31 | RV-11 | 自适应调度、亲和性与公平性 |
| 32 | RV-12 | 常驻内存、目录、资源回收 |
| 33 | RV-13 | 网络 I/O 优化与双平台验证 |
| 34 | RV-14/15 | 大规模渐进发布、代码缓存和可观测性 |
| 35 | RV-16 | 完整最终验收及负优化回退 |

批次可以按实际依赖拆分或调整，但要在工程记录说明原因；不得将多个未经验证的独立优化堆积到无法归因的提交中。

## 7. 代码入口索引（基于前次读取的 SHA）

| 方向 | 文件 |
|---|---|
| Actor 调度、Ref 与直接消息 | `src/ucell-nested-vm/src/scheduled_actor.rs` |
| 热更新发布和迁移 | `scheduled_actor_release.rs`、`scheduled_actor_upgrade.rs`、`async_actor_upgrade.rs` |
| 状态、FastBurst、quota | `async_actor.rs`、`owned_async.rs` |
| 邮箱与队列 | `mpsc_inbox.rs`、`actor_inbox.rs`、`src/ucell-mailbox/src/lib.rs` |
| Actor 目录、生命周期 | `actor_directory.rs`、`actor_lifecycle.rs` |
| 等待与时钟 | `wait_registry.rs`、`wait_timer.rs` |
| 调度 | `src/ucell-scheduler/src/lib.rs` |
| JIT | `cranelift_jit.rs`、`resumable_jit.rs`、`resumable_jit/scalar.rs` 等 |
| 并发资源 | `concurrent.rs`、`concurrent/mutex.rs`、`concurrent/reclaim.rs` |
| 本地 Actor driver | `local_actor.rs` |
| 网络 | `src/ucell-net/src/linux_*.rs`、`iocp_*.rs`、`read_reactor.rs`、`write_reactor.rs` 等 |
| I/O 绑定 | `std_io.rs`、`std_io/protocols/*` |

未展开的相对文件均以 `src/ucell-nested-vm/src/` 为根；执行时以实际仓库树为准。源码链接和行号是审查基准的定位依据，不代表后续 HEAD 的同一行仍相同。

## 8. 验收方法与结果报告

### 8.1 正确性门禁

首先核对本地工具链和 README / workflow 的真实命令。以下是执行骨架，不是宣称已经执行的命令：

```sh
git rev-parse HEAD
git status --short
rustc -Vv
cargo -V
cargo check --workspace --all-targets --locked
cargo test -p ucell-nested-vm --locked
cargo test -p ucell-scheduler --locked
cargo test -p ucell-mailbox --locked
cargo test -p ucell-net --locked
# 依据当前 feature 矩阵及平台运行 Eval、Native、CLI 与全仓测试。
# 从实际 Cargo.toml/CI 确认 p0_p2_bench / p1_bench 的构建和参数。
```

命令以仓库当前 feature、平台及包名为准；保留失败原始 stdout/stderr，不为了资源问题减少测试断言。并发关键测试重复运行，例如 20 次，并加可控交错测试，重复通过不等于证明无竞态。

### 8.2 正式性能 A/B

| 约束 | 要求 |
|---|---|
| 版本 | 完整 baseline SHA 和 candidate SHA，独立 target dir 和产物 SHA |
| 环境 | 同机、OS、CPU、内存、allocator、Rust/LLVM/OTP、编译 profile、worker、亲和性、负载相同 |
| 重复 | 预热后至少 5 次独立进程运行，交替 A/B；记录每次原始值、median 和波动 |
| 对照 | UCell 新旧版优先；Erlang 同语义工作量单列，注明 OTP、scheduler 和任务完成口径 |
| 吞吐 | 只计算完成并验证的真实工作，不只计算 enqueue；明确是否含创建、回收和 setup |
| 延迟 | 真正单请求 RTT/queue latency 分布与聚合 wall/ops 分开，不混称 P99 |
| 内存 | Linux RSS/PSS（若采集）、Windows Working Set/Private Bytes 分别注明；不能用 Erlang memory(total) 直接对比 RSS |
| 资源 | 记录 alloc count/bytes、CPU time、每条消息成本、quota、队列高水位和释放结束时间 |
| CI | 共享机器只作正确性 smoke 与趋势；正式性能在受控同机运行 |

建议结果字段：`case, sha, artifact_sha, platform, cpu, worker_count, actors, messages, payload_bytes, iteration, elapsed_ns, completed, correctness, rss_peak_bytes, cpu_ns, alloc_count, alloc_bytes, p50_ns, p95_ns, p99_ns, p999_ns, queue_peak, notes`。没有测量的字段留空并说明原因，不填推测值。

### 8.3 性能目标与决策规则

- 第一目标：显著减少内部消息路径的分配、拷贝和共享原子竞争；旧对照显示该方向值得优先排查，但不以历史比例承诺新版本提升。
- 第二目标：在不增加 idle 常驻成本的情况下改善活跃 Actor 的状态处理、RPC 和调度；大规模运行及回收尾延迟单独考核。
- 第三目标：百万 Actor 集中到期、网络慢客户端、跨版本发布等压力下保持可预测性。
- 每项优化预先声明主指标及允许的次指标回归范围（由项目实际基线/需求确定）。性能变化小于测量噪声时视为未证实，重复测量或回退；不要为了跨过固定阈值修改工作量。

## 9. 每批工程记录模板

```text
任务 ID / 优先级：
基线完整 SHA：
问题与源码位置：
证据：静态确认 / 风险待复现 / 已实际复现 / 已通过 A/B
设计及取舍：
修改文件：
不变的语义、资源边界和版本契约：
新增/修改测试（原断言如何保留）：
实际编译/运行命令和结果：
性能原始数据及对照（未测则写明）：
未验证平台、后端和边界：
新提交完整 SHA（无修改则留空）：
剩余风险 / 后续验收要求：
```

验收状态使用 `[ ] 未开始`、`[~] 已修改待验收`、`[x] 已验收`、`[!] 阻塞`，不能把已提交等同于通过。若使用协作 Issue，按评论 ID、updated_at、测试 SHA 和开发方回执去重，仅处理实质新增结果；Issue 不存在或关闭时不得重复写入。

---

## 10. 最终交付清单

- [ ] 基线与实际 HEAD、构建配置和原始测试记录。
- [ ] 热更新屏障、等待停驻、RPC 额度与关闭竞争回归。
- [ ] 全仓正确性以及当前支持矩阵的 Linux/Windows 复验。
- [ ] 消息队列、直接调用、原生状态、时间轮、调度、目录和网络的逐项对照及取舍记录。
- [ ] 真实吞吐、RTT/排队延迟、CPU、内存、分配和长期回收报告。
- [ ] 百万 Actor 容量及集中唤醒、热更新及旧版本释放压力测试。
- [ ] 可选诊断工具、配置及用户文档更新。
- [ ] 所有已选优化的最终 SHA、未实现/不支持项和回退说明。

本计划不保证特定性能倍数，不声明上述新增设计已经实现；其价值在于让每一项源码修改都有明确语义、证据和验收路径。
