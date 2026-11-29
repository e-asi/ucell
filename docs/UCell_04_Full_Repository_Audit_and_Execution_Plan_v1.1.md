# UCell 全仓架构、源码质量、安全与性能总审计报告及执行计划

> 文档版本：v1.1（执行版） · 2026-11-29
> 审查对象：私有仓库 `e-asi/ucell`
> 审查分支：`opt/actor-runtime-performance-20261129`（不是 main）
> 固定基准：`f2908bb8479b8610dd7dc70724324d2b767bc140`
> 文档性质：全仓入口普查 + 风险导向源码深审 + 总体修复与验收计划；不是全文件逐行审计完成证明。
> 执行方式：在用户授权的单一开发分支上逐项验证、修复、记录、验收；本文未改动仓库。
> 文档来源：用户提供的《全仓审计总结》（粘贴的文本 (1).txt）、此前固定 SHA 的源码审查记录、04 审计底稿及本地三份专项计划。v1.1 整理并深化执行规则，不代表本轮重新拉取了 GitHub 源码或 CI。
> 配套关系：本文件负责统一优先级、审计闭环和新增工作单；01/02/03 负责具体运行时、语言和内存专项实现。

## 快速执行指南（先读）

1. 阅读本文件第 0、1、7、8、9 节，明确当前基准、产品契约和验收规则；三份专项计划与本文件同时作为任务输入。
2. 在实际工作区核对当前优化分支、HEAD、工作树、构建工具与可用测试环境。审计证据固定在 `f2908bb8`；如果 HEAD 已前进，先比较相关差异，绝不能机械照抄旧修复。
3. 先执行 EX-01/02/03 建立基线与证据台账；随后按第 7.2 节执行可解锁的 P0 纠错任务。基线环境暂时阻塞时可做静态审计、复现设计及具有确定源码证据的小修复，但不得填写测试通过、不得开启大范围性能重构。
4. 每一项先核对已有实现，再修复或补测试；对同一问题只保留一个主任务。AUD 为发现编号，EX 为执行工作单，RV/LC/MEM 为此前实现任务编号。它们不是相互独立、可相加的缺陷数量。
5. 修复必须有实际代码和回归证据。对于尚未证实的风险，完成调查后允许登记为“不成立 / 不适用 / 已修复 / 延后接受”，但必须留下理由、代码或日志，不能直接把风险当成 Bug 改写整个子系统。
6. 每批完成后更新台账、记录完整提交 SHA 和真实测试结果。只在当前授权分支执行；Issue #2 已删除的历史状态不自动改变，不恢复旧自动任务，也不未经授权增加 CI 支出。

### 文档导航

| 查找内容 | 章节 |
| --- | --- |
| 审计范围、产品约束、当前证据 | 第 0–1 节 |
| 32 条源码发现与定位、修复、验收 | 第 2 节 |
| 56 个 crate / 53 个标准库模块的逐项覆盖矩阵 | 第 3–4 节 |
| 16 个专项执行包与工程契约 | 第 5–6 节 |
| 任务依赖、可直接执行的 30 张工作单、闭环规则 | 第 7 节 |
| 文件审计、测试矩阵、正式性能测试、发布门禁 | 第 8–9 节 |
| 统一台账模板与持续维护 | 第 10–11 节 |

## 0. 总体判断与执行摘要

UCell 已形成较完整的静态类型语言、JIT/AOT 编译、Actor VM、异步 I/O、类型化消息、热更新及分布式底座。当前真正的瓶颈已经不只是某个语法或某条消息热路径，而是**各层契约能否同时成立**。在继续扩展功能前，应优先收口编译器正确性、所有权与生命周期、资源边界、分布式传输信任、Native ABI、版本发布和工程可复现性。

建议把本文件作为总入口，配合之前三份专项计划执行。原则为：正确性与安全 > 资源有界与可预测性 > 性能 > 功能扩展。性能类 P0 不得抢在其安全前置任务之前。

### 0.1 前轮实际审查范围与本次整理限制

| 项目 | 本次实际状态 |
| --- | --- |
| 仓库目录树 | GitHub 递归树 1,896 条，返回未截断 |
| `src` Rust crate | 56 个；全部读取入口源码的关键声明、注释或接口，并建立覆盖矩阵 |
| `src` Rust 源文件 | 446 个，8,313,090 字节（含模块内测试）；未逐个文件全文或逐行审查 |
| 标准库 | 53 个 `.cer` 模块，全部列入盘点；前轮底稿记录 K=9、I=26、T=18。本次沿用该历史覆盖记录，未重新验证全部 35 个已读入口；详见第 4 节 |
| 深审 | 热更新 Gate、消息/等待、Owned/Heap、依赖、包格式、ABI/NIF、IO、部分协议和标准库重点函数；证据见各条链接 |
| CI | 前轮在该 SHA 查询的两条工作流均为 failure；全仓工作流三个 job 均失败；本次未重新查询或取得完整失败日志，不判断具体原因 |
| Issue #2 | 前轮实际查询 HTTP 410（已删除）；本次未重新查询、未写评论、未恢复协作任务 |
| 运行验证 | 未 checkout 构建、未跑测试、未做攻击复现或性能 benchmark |
| 访问限制 | 前轮底稿记录 GitHub 连接器调用限制；本次仅整理本地资料和固定 SHA 的已有证据，未继续拉取剩余模块，不能宣称全部源码审计完成 |

审查分级：**D** = 源码直接显示的问题或明确能力缺口；**R** = 有具体源码证据但可达性、影响或语义仍须验证；**O** = 性能嫌疑或优化候选；**T** = 待深入审计，不能视作已通过。D 仍不是已运行复现。优先级 P0 为阻塞正确性、安全或关键验收的任务；P1 为重要完善；P2 为可延后优化。严重度与证据等级独立：P0 风险仍须先验证；性能专项的 P0 不可越过正确性前置。所有任务起始状态为 OPEN（已有专项编号的任务由对应计划管理）。

### 0.2 主要证据与验收状态

- [基准提交](https://github.com/e-asi/ucell/commit/f2908bb8479b8610dd7dc70724324d2b767bc140)
- [优化分支](https://github.com/e-asi/ucell/tree/opt/actor-runtime-performance-20261129)
- [全仓 CI：46192019036](https://github.com/e-asi/ucell/actions/runs/46192019036) — failure；Windows/Linux Rust tests and lints、native codegen and hot upgrade 三个 job 均失败。
- [Actor smoke：46192013327](https://github.com/e-asi/ucell/actions/runs/46192013327) — failure。
- 旧提交的 smoke 通过并不能作为本 HEAD 的验收。CI 机器额度、启动失败、测试失败和编译失败必须凭真实 job/step 日志区分；不自动开启付费服务。

### 0.3 目前最值得先做的事情

1. 先恢复可重复构建和测试基线，并建立正式语言/运行时语义矩阵。
2. 修补发布准入、回收、错误处理、锁顺序以及输入预算风险；审查借用证明、Native ABI 和所有宿主能力的真实边界。
3. 完善包读取、依赖锁定、文件访问和跨节点传输安全。
4. 整理多代原型与现行执行路径，保证同一语义只有一个权威实现或共享验证器。
5. 优先依据分配次数、CPU profile 和同机 A/B 优化标准库、Actor 消息、调度、内存及编译器，而不是凭猜测改写全部子系统。
6. 等安全前置任务满足后，再逐步实施语法扩展、原生状态、渐进热更新和生态工具。

## 1. 产品契约与审计边界

- 保持 Actor 实例串行性、消息排序、背压、取消、超时、隔离和可追溯的状态提交点。
- 不重新引入通用可变 `Shared<T>` 或全 VM 追踪式 GC；引用计数、区域分配、析构仍必须满足内存安全。
- 不要求新增业务状态灾难恢复或 SQL 作为语言层分布式依赖。仓库已有 durable inbox、release journal、checkpoint 等必须先分类，不能无条件删除发布防回退和热更新必要元数据，也不能扩大为用户未要求的业务恢复体系。
- 不假设受管执行是操作系统沙箱。Native/NIF 是受信任代码，必须显式授权；第三方不可信原生扩展需进程级隔离，不能靠 Rust 或签名承诺隔离。
- 保持单文件可移植包、原生产物、热更新和稳定接口的目标。`.ucm`、`.ucp`、`.arb`、动态库和可执行文件的语义与信任边界必须分别明确。
- 兼容现有推荐 Erlang 风格语法，不随意修改 1.0 范围冻结；重大新语义通过版本化规范和明确迁移决议引入。
- 只在已授权的优化分支开展开发；不修改 main，不强推、不另建分支、不恢复已删除的 Issue。执行时先比较最新 HEAD 与本审计 SHA，已修复项转为验证任务。

## 2. 缺陷与风险清单（源码证据）

以下按主题归类。每条均给出定位、判断、修复与验收。此前 RV/LC/MEM 计划里的具体实现任务不重复创建；新增 AUD 编号是总体治理与补充发现的索引。

### 2.1 清单规模

沿用前轮底稿的 32 条带源码定位的发现/风险/候选：P0 13 条，P1 19 条；D 14 条、R 16 条、O 2 条。数量包含前三份计划中需要统筹的事项，**不是 32 个已复现 bug，也不是额外重复开发的 32 个功能**。

| 编号 | 优先级 | 证据 | 事项 | 对接 |
| --- | --- | --- | --- | --- |
| AUD-01 | P0 | D | 当前 HEAD 尚无全仓通过证据 | RV-00 / RV-05 / LC-00 / MEM-16 |
| AUD-02 | P0 | D | AST 所有权检查不是完整借用证明 | LC-02 / LC-11 / LC-20 / LC-27 / MEM-08 / MEM-09 / MEM-17 |
| AUD-03 | P0 | R | 热更新快速准入与锁顺序 | RV-01（同一实现，不重复） |
| AUD-04 | P1 | R | Control Handler 停驻与在线热更新 | RV-02 |
| AUD-05 | P1 | R | 直接 Ref 回复资源额度与通知 | RV-03 |
| AUD-06 | P1 | R | 邮箱发布中断及 Worker 公平性 | RV-04 / RV-07 / RV-11 |
| AUD-07 | P0 | D | Arena 已有基础但析构边界需补齐 | MEM-06 / MEM-07 / AUD-02 |
| AUD-08 | P0 | R | Owned 计数、句柄代次及复制 | MEM-02~05 / MEM-08 / MEM-11 |
| AUD-09 | P1 | D | Shared 旧路径与缓存生命周期 | MEM-01 / MEM-15 / RV-15 |
| AUD-10 | P0 | D | 分布式业务流量仅握手认证 | 新任务：SEC / DIST |
| AUD-11 | P0 | R | 文件根目录约束存在检查与使用窗口 | SEC / RV-13 |
| AUD-12 | P0 | D | 发布计数器文件替换有非原子回退 | REL / SEC |
| AUD-13 | P0 | R | Native 加载的校验与依赖信任 | REL / FFI / SEC |
| AUD-14 | P0 | R | NIF 全局注册表及不受限原生调用 | REL / FFI / MEM-15 |
| AUD-15 | P0 | R | ABI 输出缓冲不足时可能重复执行 | FFI / REL / RV-05 |
| AUD-16 | P0 | D | UCP 输入分配缺少前置总限额 | PKG / SEC / QA |
| AUD-17 | P1 | D | UCM 尚非真正的语义级增量编译缓存 | PKG / LC-28 |
| AUD-18 | P1 | D | 依赖锁文件没有真正约束当前获取路径 | PKG |
| AUD-19 | P1 | D | 通用打包/检查 CLI 先读取后校验 | PKG / SEC |
| AUD-20 | P1 | D | WireRegistry 无明确历史 Schema 退休机制 | REL / DIST / MEM-15 |
| AUD-21 | P1 | R | RPC 请求序号回绕与多套实现 | DIST / ARCH / RV-03 |
| AUD-22 | P1 | R | HTTP/1 与 WebSocket 解析边界和重复路径 | NET / RV-13 |
| AUD-23 | P1 | R | 文件、DNS 和 Native 阻塞任务的回收与完成 | NET / RV-13 / MEM-11 |
| AUD-24 | P1 | D | 整数序列边界溢出 | LC-10 / STD |
| AUD-25 | P1 | D | 随机区间全宽溢出、模偏差和零状态 | STD / SEC |
| AUD-26 | P1 | O | 标准库排序和去重算法复杂度 | STD / LC-11 / LC-27 |
| AUD-27 | P1 | O | 集合、队列、字符串库的重复复制 | STD / LC-04 / LC-09 / LC-11 / MEM-05 |
| AUD-28 | P1 | R | ZIP 解压累计预算和归档结构验证 | STD / SEC / QA |
| AUD-29 | P0 | R | 推导式优化必须统一可观察语义 | LC-02~04 / LC-27 / MEM-08 |
| AUD-30 | P1 | D | 测试门禁与文档覆盖不一致 | QA / ARCH / LC-00 / LC-30 |
| AUD-31 | P1 | R | 多代运行时、ABI 与持久化组件并存 | ARCH / RV / LC / MEM |
| AUD-32 | P1 | R | 资源表回调与析构重入 | MEM-11 / STD / RV-11 |

### 2.2 逐项证据、修复和验证要求

#### AUD-01 · 当前 HEAD 尚无全仓通过证据（P0 / D）

- 源码：[.github/workflows/runtime-s0.yml:10-64](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/.github/workflows/runtime-s0.yml#L10-L64)。
- 发现与影响：前轮 GitHub 查询确认该 SHA 两条工作流失败，三个全仓 job 失败。现有日志不足以归因；不能用旧 SHA、单独 smoke 或测试数量代替全仓通过。
- 实施：记录工具链、SHA、测试配置和失败原始输出；区分 runner 启动、磁盘、依赖、编译、测试和配额错误；本地或自托管先恢复可重复基线，不修改计费设置。
- 验收：Linux/Windows 同 SHA clean build、全仓测试及对应 native integration 全部可追溯；失败项目逐一分类，忽略测试必须有原因。
- 依赖/归属：RV-00 / RV-05 / LC-00 / MEM-16。

#### AUD-02 · AST 所有权检查不是完整借用证明（P0 / D）

- 源码：[src/ucellc-ownership/src/lib.rs:1-3](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucellc-ownership/src/lib.rs#L1-L3)；[src/ucellc-ownership/src/lib.rs:1066-1087](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucellc-ownership/src/lib.rs#L1066-L1087)。
- 发现与影响：模块明确标注保守 AST 检查；公开 check 直接遍历 items，impl/trait 及泛型实例化后的覆盖需核对调用链。当前不应宣传 Rust 等价证明。
- 实施：建立 typed CFG/MIR place、move-path、初始化、loan provenance、region、liveness 分析；方法和泛型实例化统一验证；保留原检查做早期诊断，MIR 验证作为代码生成门禁。
- 验收：重复移动、部分字段移动、循环/分支合流、别名、错误传播、跨 await、闭包捕获、FFI、Actor 边界负例；所有适用后端差分；优化前后不降低安全拒绝能力。
- 依赖/归属：LC-02 / LC-11 / LC-20 / LC-27 / MEM-08 / MEM-09 / MEM-17。

#### AUD-03 · 热更新快速准入与锁顺序（P0 / R）

- 源码：[src/ucell-nested-vm/src/scheduled_actor_release.rs:18-25](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-nested-vm/src/scheduled_actor_release.rs#L18-L25)；[src/ucell-nested-vm/src/scheduled_actor_release.rs:49-60](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-nested-vm/src/scheduled_actor_release.rs#L49-L60)；[src/ucell-nested-vm/src/scheduled_actor.rs:609-619](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-nested-vm/src/scheduled_actor.rs#L609-L619)。
- 发现与影响：Gate active=false 时无 guard；更新期间 causal continuation 持 Gate guard 进入 Actor 准入；存在在途生产者未被跟踪、潜在 Gate/Actor 锁反转。是否违反实际发布契约需跟踪全部提交点。
- 实施：统一准入线性化点，使用关闭标记+在途令牌，排空既有准入；建立锁顺序图，不持 Gate 锁等待执行锁；保持既有 causal drain。
- 验收：暂停生产者在读标志和发布之间；双向请求并发发布；取消、退出、commit/abort、关闭及旧/新消息顺序；Loom 或受控交错测试。
- 依赖/归属：RV-01（同一实现，不重复）。

#### AUD-04 · Control Handler 停驻与在线热更新（P1 / R）

- 源码：[src/ucell-nested-vm/src/scheduled_actor_release.rs:36-40](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-nested-vm/src/scheduled_actor_release.rs#L36-L40)；[src/ucell-nested-vm/src/scheduled_actor.rs:1449-1453](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-nested-vm/src/scheduled_actor.rs#L1449-L1453)；[src/ucell-nested-vm/src/scheduled_actor.rs:1027-1058](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-nested-vm/src/scheduled_actor.rs#L1027-L1058)。
- 发现与影响：pause 判定与 settled 判定不同；普通标准库 I/O 通过 Rpc 源注册，不能只按 WaitSource::Io 分类。旧 HTTP 超时原因不能直接归为某一行。
- 实施：用统一的可迁移等待描述和发布阶段规则；先收集等待类型、业务计数、帧指纹、代码 pin；仅在证明安全时恢复或重绑定。
- 验收：HTTP active/passive、accept/shutdown、未消费 completion、deadline/取消与热更交错；记录 drain 停滞原因；确认旧 I/O 不被重放。
- 依赖/归属：RV-02。

#### AUD-05 · 直接 Ref 回复资源额度与通知（P1 / R）

- 源码：[src/ucell-nested-vm/src/scheduled_actor.rs:1288-1328](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-nested-vm/src/scheduled_actor.rs#L1288-L1328)；[src/ucell-nested-vm/src/wait_registry.rs:81-94](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-nested-vm/src/wait_registry.rs#L81-L94)。
- 发现与影响：直接 Ref 路径限制条目数，但局部路径未见与普通 reply_budget 一致的聚合字节计量；其他调用路径可能另有预算，需端到端验证。
- 实施：统一 reply 预留、完成/迟到/取消/消费回收与会话关闭；不因额度耗尽重新执行目标业务。
- 验收：大量最大回复、取消洪峰、重复/迟到通知、超时后再 receive、Actor 退出；证明计量不漏、不重复归还。
- 依赖/归属：RV-03。

#### AUD-06 · 邮箱发布中断及 Worker 公平性（P1 / R）

- 源码：[src/ucell-nested-vm/src/mpsc_inbox.rs](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-nested-vm/src/mpsc_inbox.rs)；[src/ucell-nested-vm/src/scheduled_actor.rs:1432-1437](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-nested-vm/src/scheduled_actor.rs#L1432-L1437)；[src/ucell-scheduler/src/lib.rs:1-3](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-scheduler/src/lib.rs#L1-L3)。
- 发现与影响：正常 direct drain 已使用 pop_ready；其他准入/fold/关闭路径是否仍等待未完成的 MPSC 发布需逐条核对。Native 同步调用仍可能占用 Worker。
- 实施：保留有界 nonblocking drain；发布后调度 token 必须保证唤醒；测量长 native/析构对 Worker 的影响，隔离阻塞工作。
- 验收：暂停发布者、强制退出、工作窃取、热更并发；小消息/大消息、长任务/短任务混合 P99/P999，不丢不重。
- 依赖/归属：RV-04 / RV-07 / RV-11。

#### AUD-07 · Arena 已有基础但析构边界需补齐（P0 / D）

- 源码：[src/ucell-memory/src/lib.rs:26-32](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-memory/src/lib.rs#L26-L32)；[src/ucell-nested-vm/src/cranelift_jit/arena.rs:1-9](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-nested-vm/src/cranelift_jit/arena.rs#L1-L9)。
- 发现与影响：基础 ActorArena 已用 bumpalo::Bump，alloc<T> 没有限制需要 Drop 的 T；Bump reset 不能替代对象析构。现行 JIT Arena 是分配器选择，不是 Turn region。是否在生产执行路径使用前者需确认。
- 实施：不要重新造基础 Arena；限制 dropless 类型或建立精确析构清单、region 生命周期与逃逸检查。跨挂起/邮箱/状态/返回值的对象必须迁出或保持区域所有权。
- 验收：Arc/Vec/资源析构计数、reset 前后所有者、异常/取消、跨 Worker 与跨 await、热更新时 destructor pin；小对象和大对象压力。
- 依赖/归属：MEM-06 / MEM-07 / AUD-02。

#### AUD-08 · Owned 计数、句柄代次及复制（P0 / R）

- 源码：[src/ucellc-mir/src/heap_codec.rs:283-308](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucellc-mir/src/heap_codec.rs#L283-L308)；[src/ucellc-mir/src/heap_codec.rs:341-363](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucellc-mir/src/heap_codec.rs#L341-L363)；[src/ucellc-mir/src/heap_codec.rs:406-482](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucellc-mir/src/heap_codec.rs#L406-L482)；[src/ucellc-mir/src/heap_codec.rs:490-545](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucellc-mir/src/heap_codec.rs#L490-L545)。
- 发现与影响：全局 CellTable Mutex 内执行原子计数；代次会回绕，retain 的返回在 Clone 中未检查；创建和读取复制 Value。常规流量是否触发边界错误待证。
- 实施：先明确计数不溢出、失效句柄失败、代次退休；再 profile 分片/独占快速路径；移入或受检借用替代 clone，保持 generation/type/fencing。
- 验收：缩小计数/代次空间测试、重复释放、ABA、跨线程最后释放、深树、错误恢复；每 worker 扩展曲线与 clone 字节数。
- 依赖/归属：MEM-02~05 / MEM-08 / MEM-11。

#### AUD-09 · Shared 旧路径与缓存生命周期（P1 / D）

- 源码：[src/ucellc-async-mir/src/shared.rs:21-48](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucellc-async-mir/src/shared.rs#L21-L48)；[src/ucellc-async-mir/src/shared.rs:72-134](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucellc-async-mir/src/shared.rs#L72-L134)；[src/ucell-eval/src/shell.rs:447-468](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-eval/src/shell.rs#L447-L468)；[src/ucell-nested-vm/src/shared_session.rs:84-97](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-nested-vm/src/shared_session.rs#L84-L97)；[src/ucellc-mir/src/heap_codec.rs:248-250](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucellc-mir/src/heap_codec.rs#L248-L250)。
- 发现与影响：Shared 已禁用，但 Shell 旧追踪收集、空 Registry、相关文档仍存；类型 shape cache 为进程级 HashMap，未见淘汰机制。不能简单把兼容代码等同于运行中的全局 GC。
- 实施：核实旧符号/包兼容需求，保留禁用诊断与负例，移除不可达路径；有界/弱引用/CodeImage 生命周期统一缓存。
- 验收：所有入口及别名/impl/泛型拒绝 Shared；重复热更及 Shell 重定义后元数据趋稳，旧引用仍正确。
- 依赖/归属：MEM-01 / MEM-15 / RV-15。

#### AUD-10 · 分布式业务流量仅握手认证（P0 / D）

- 源码：[src/ucell-distributed/src/transport.rs:7-17](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-distributed/src/transport.rs#L7-L17)；[src/ucell-tls/src/lib.rs:1-10](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-tls/src/lib.rs#L1-L10)。
- 发现与影响：Cookie HMAC 证明握手时知道共享密钥；之后明文 TCP 无逐消息密码学认证。基础 TLS 配置尚未提供 client certificate。现有 HTTP/2/3 TLS 不等于分布式传输已加密。
- 实施：明确 LocalDev、受信局域网、生产模式；默认生产要求 TLS 及对端身份绑定，支持 mTLS/证书轮换、远程权限及认证失败限流。复用 rustls；不要自造密码协议。
- 验收：认证拒绝、身份与证书不匹配、证书到期、明文降级拒绝、会话替换、握手资源上限；正常集群延迟与吞吐对照。
- 依赖/归属：新任务：SEC / DIST。

#### AUD-11 · 文件根目录约束存在检查与使用窗口（P0 / R）

- 源码：[src/ucell-nested-vm/src/std_io.rs:477-521](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-nested-vm/src/std_io.rs#L477-L521)；[src/ucell-eval/src/lib.rs:1-3](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-eval/src/lib.rs#L1-L3)。
- 发现与影响：先 canonicalize、starts_with 检查，再按路径 open；若允许其他用户同时修改目录或 symlink/reparse point，检查不代表原子安全打开。现有受管预算非 OS 沙箱。
- 实施：明确受信目录前提；生产不可信文件访问采用安全目录句柄及相对打开/拒绝链接策略（按平台实现），同一文件句柄验证类型；区分读写权限、网络权限、NIF 权限。
- 验收：受控临时目录并发改名/链接、Windows reparse point、父目录替换、设备文件、挂载边界、取消；不访问测试目录外的真实数据。
- 依赖/归属：SEC / RV-13。

#### AUD-12 · 发布计数器文件替换有非原子回退（P0 / D）

- 源码：[src/ucell-eval/src/release_journal.rs:29-51](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-eval/src/release_journal.rs#L29-L51)；[src/ucell-eval/src/release_journal.rs:65-93](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-eval/src/release_journal.rs#L65-L93)；[src/ucell-counter/src/lib.rs:1-4](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-counter/src/lib.rs#L1-L4)。
- 发现与影响：rename 失败后删除旧文件再 rename；存在旧文件已删除而新文件未发布的窗口。CounterStore 缺文件时以配置 floor 初始化。现有 counter journal 明确不保证抵御整个文件系统回滚。
- 实施：使用平台匹配的原子替换，独占 writer、唯一临时文件、fsync 文件和必要目录；失败保持旧值，异常缺失 fail closed；统一现有 counter 机制，不扩大业务恢复范围。
- 验收：注入每步失败、同进程并行写、进程终止、重新打开、旧 counter 重放；Windows/Linux 验证；不承诺抵御管理者级磁盘快照回滚。
- 依赖/归属：REL / SEC。

#### AUD-13 · Native 加载的校验与依赖信任（P0 / R）

- 源码：[src/ucell-loader/src/lib.rs:42-86](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-loader/src/lib.rs#L42-L86)；[src/ucell-cache/src/lib.rs:31-45](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-cache/src/lib.rs#L31-L45)；[src/ucell-cache/src/lib.rs:61-95](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-cache/src/lib.rs#L61-L95)。
- 发现与影响：路径和内容 hash 检查后独立动态加载；caller 必须保证私有不可变缓存及依赖可信。cache open 先 canonicalize 后查 symlink，不能证明原始路径无链接；Windows ACL 和依赖加载约束需核对。
- 实施：统一可信加载入口，受保护 staging、拒绝不安全链接、校验依赖闭包、受控 DLL/SO 搜索、CodeImage pin；明确签名只证明来源。
- 验收：签名错误、包/依赖不匹配、路径变化、权限配置、跨线程卸载、异步回调仍持 pin；在受控目录内测试。
- 依赖/归属：REL / FFI / SEC。

#### AUD-14 · NIF 全局注册表及不受限原生调用（P0 / R）

- 源码：[src/ucell-nested-vm/src/nif.rs:64-100](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-nested-vm/src/nif.rs#L64-L100)；[src/ucell-nested-vm/src/nif.rs:137-169](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-nested-vm/src/nif.rs#L137-L169)。
- 发现与影响：按 module 字符串全局注册，覆盖旧 Arc 的 Drop 可能发生在写锁内；调用时 clone 最新模块，未见此入口绑定调用帧的代码版本；安全 Rust API 的 trusted native 前提需明确。NIF 内部工作无法由逻辑 fuel 强制抢占。
- 实施：将注册表按 VM/CodeImage 隔离，旧模块移出锁后析构；明确受信调用 API/权限与线程安全声明，函数符号/版本 pin；阻塞 NIF 使用独立有界池，不可信扩展进程隔离。
- 验收：同名模块多 VM、旧帧调用、卸载回调、长 NIF、返回超限、错误及 free 回调次数；恶意代码隔离测试在子进程，不能在 VM 内保证安全。
- 依赖/归属：REL / FFI / MEM-15。

#### AUD-15 · ABI 输出缓冲不足时可能重复执行（P0 / R）

- 源码：[src/ucell-native-adapter/src/lib.rs:19-67](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-native-adapter/src/lib.rs#L19-L67)；[src/ucell-native-async/src/lib.rs:122-161](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-native-async/src/lib.rs#L122-L161)。
- 发现与影响：BufferTooSmall 时重复调用原生 handle/migrate/resume，正确性依赖 guest 在容量不足时没有已提交的外部副作用或不可重放内部状态。已有 ABI 注释限制宿主效果，需证明所有生成器及第三方契约遵守。
- 实施：明确 BufferTooSmall 是纯探测/候选结果，不得提交效果；采用预计算尺寸、一次执行持有结果或 two-phase receipt；统一 budget 消耗与失败规则。
- 验收：计数型 guest、每个缓冲单独不足、容量增长上限、取消、状态和输出一致；确认外部效果仅发生一次。
- 依赖/归属：FFI / REL / RV-05。

#### AUD-16 · UCP 输入分配缺少前置总限额（P0 / D）

- 源码：[src/ucellc-project/src/bundle.rs:301-345](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucellc-project/src/bundle.rs#L301-L345)。
- 发现与影响：load_package 先 fs::read 全文件，count 直接驱动 Vec::with_capacity；未见此入口模块数/单模块/总量预算、重复模块拒绝、尾部数据或未知 flag 校验。FNV 校验不是签名。大 count 会先尝试分配再读取正文。
- 实施：bounded read + checked arithmetic + validate manifest/count/flags/duplicates/trailing；解析前资源预留；区别不可信 source package 与签名 native release，不允许仅凭校验和作为授权。
- 验收：空包、合法包、边界文件、非法计数/长度、重复模块、未知 flag、截断和尾部；以小资源上限运行，检查拒绝且无 panic/OOM。
- 依赖/归属：PKG / SEC / QA。

#### AUD-17 · UCM 尚非真正的语义级增量编译缓存（P1 / D）

- 源码：[src/ucellc-project/src/bundle.rs:93-121](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucellc-project/src/bundle.rs#L93-L121)；[src/ucellc-project/src/bundle.rs:136-177](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucellc-project/src/bundle.rs#L136-L177)。
- 发现与影响：UCM v1 写入原始源码和 FNV hash；即使命中，compile_modules 仍读源码、链接检查入口。缓存统计 compiled/cached 主要表示是否更新源码制品，不等于复用 Typed MIR 或机器码。
- 实施：明确现有缓存层级；逐步加入 compiler/target/features、依赖导出签名、语义 hash、IR 缓存及版本验证；仅在证据显示收益时引入更深缓存。
- 验收：冷/暖编译、修改私有函数、变更导出类型、宏、编译器版本、平台切换；错误不被缓存掩盖，结果一致。
- 依赖/归属：PKG / LC-28。

#### AUD-18 · 依赖锁文件没有真正约束当前获取路径（P1 / D）

- 源码：[src/ucellc-project/src/deps.rs:44-108](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucellc-project/src/deps.rs#L44-L108)；[src/ucellc-project/src/deps.rs:124-153](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucellc-project/src/deps.rs#L124-L153)。
- 发现与影响：fetch_deps 按名称去重，已有目录直接缓存，随后取 HEAD 重写锁文件；配置错误可能被忽略；fetch --all 后 checkout 旧本地 branch 不等于更新到远端。
- 实施：锁文件读取并校验源 URL/commit/内容；同名冲突显式报错；locked/offline 独立模式，更新时明确 remote ref 解析及 dirty checkout 政策；避免记录认证信息。
- 验收：离线 clean checkout、配置变更、同名不同 URL/rev、transitive 解析失败、branch 移动、无网络、脏工作树。
- 依赖/归属：PKG。

#### AUD-19 · 通用打包/检查 CLI 先读取后校验（P1 / D）

- 源码：[src/ucell-cli/src/main.rs:42-85](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-cli/src/main.rs#L42-L85)；[src/ucell-cli/src/main.rs:88-95](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-cli/src/main.rs#L88-L95)；[src/ucell-arb/src/lib.rs:49-61](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-arb/src/lib.rs#L49-L61)。
- 发现与影响：ARB 本身有 manifest/entry/总量限制与签名，但 CLI files、key_bytes、inspect 在限制前读取整个文件或树；递归目录遍历也需深度限制。
- 实施：复用 bounded reader、目录遍历计数/深度/总字节额度；先检查大小后限量读；安全处理临时签名材料，拒绝特殊文件；签名和加载使用同一验证契约。
- 验收：超限文件/目录、读取期间增长、无权限、截断、正常签名/校验；CLI 失败不遗留可误认为成功的产物。
- 依赖/归属：PKG / SEC。

#### AUD-20 · WireRegistry 无明确历史 Schema 退休机制（P1 / D）

- 源码：[src/ucell-wire/src/lib.rs:103-170](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-wire/src/lib.rs#L103-L170)；[src/ucell-code-lifetime/src/lib.rs:220-264](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-code-lifetime/src/lib.rs#L220-L264)。
- 发现与影响：WireRegistry 以 actor/version/handler 为键，注册时遍历历史目录；本模块未提供清理入口。CodeRegistry 已对未 pin 版本回收，但并不覆盖所有 schema/route metadata。
- 实施：按 actor/handler 建索引，建立兼容窗口、会话版本引用和在途消息 pin；只退休无活动依赖的旧 schema，保留明确的兼容策略。
- 验收：多版本、节点混合升级、迟到回复、重新连接、长期热更后目录容量趋稳，旧消息转换不错误。
- 依赖/归属：REL / DIST / MEM-15。

#### AUD-21 · RPC 请求序号回绕与多套实现（P1 / R）

- 源码：[src/ucell-rpc/src/lib.rs:28-59](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-rpc/src/lib.rs#L28-L59)；[src/ucell-distributed/src/rpc_credit.rs](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-distributed/src/rpc_credit.rs)；[src/ucell-nested-vm/src/wait_registry.rs](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-nested-vm/src/wait_registry.rs)。
- 发现与影响：旧 RpcTable 使用 fetch_add，理论上可回绕；其 wait 是阻塞接口。新 Actor/分布式路径有其他 Ref/credit 机制，需证明老路径不会占 Worker 或与当前 ID 契约冲突。
- 实施：用 checked sequence 与代次/会话围栏，明确旧 API 仅管理/嵌入线程可用；统一 ID、取消、迟到、回复额度和清理语义，避免重复运行时。
- 验收：缩小 ID 空间、重连、旧回复、owner exit、timeout/complete 竞争、阻塞调用限制。
- 依赖/归属：DIST / ARCH / RV-03。

#### AUD-22 · HTTP/1 与 WebSocket 解析边界和重复路径（P1 / R）

- 源码：[src/ucell-protocol/src/lib.rs:22-99](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-protocol/src/lib.rs#L22-L99)；[src/ucell-protocol/src/lib.rs:104-145](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-protocol/src/lib.rs#L104-L145)；[src/ucellc-mir/src/http.rs](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucellc-mir/src/http.rs)。
- 发现与影响：独立 HTTP 解析器与 MIR HTTP 辅助解析并存，限制/支持范围不同；chunks 不保留增量状态，若调用方对每次半包重试可能重复扫描和复制；WebSocket frame parser 不等于完整消息状态机。
- 实施：标记每个生产入口使用的 parser；统一 framing contract 与安全拒绝策略，增量解析/总输入预算；使用成熟库的现有 HTTP/2/3 实现，审核 glue/配额而非重写协议。
- 验收：分片边界、流水线、CL/TE、重复 header、chunk/trailer、慢连接、WS 分片/UTF-8/close；差分合法/非法请求矩阵。
- 依赖/归属：NET / RV-13。

#### AUD-23 · 文件、DNS 和 Native 阻塞任务的回收与完成（P1 / R）

- 源码：[src/ucell-nested-vm/src/std_io.rs:386-415](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-nested-vm/src/std_io.rs#L386-L415)；[src/ucell-effects-executor/src/lib.rs](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-effects-executor/src/lib.rs)；[src/ucell-io/src/windows_iocp.rs:1-6](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-io/src/windows_iocp.rs#L1-L6)。
- 发现与影响：文件/DNS 已隔离到 blocking pool，取消不能强行停止正在执行的 OS 调用；completed.try_send 的失败处理、任务许可和保留 reply 的容量关系需证明；IOCP 明确必须等待真实 completion 才回收。
- 实施：保留 OS completion fence，单次结果发布及有界回收；为长 DNS/磁盘任务、池耗尽和 shutdown 提供隔离、可观测性、明确超时语义。
- 验收：部分写、读阻塞、取消/关闭竞态、completion 队列拥塞、DNS 超时、IOCP CancelIoEx、EPOLLONESHOT 重臂；不泄漏 buffer/permit/pin。
- 依赖/归属：NET / RV-13 / MEM-11。

#### AUD-24 · 整数序列边界溢出（P1 / D）

- 源码：[stdlib/std/lists.cer:106-132](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/stdlib/std/lists.cer#L106-L132)。
- 发现与影响：seq/seq_step 每次 push 后无条件递增；闭区间最后一个元素接近 i64 最大/最小值时，已产生最后值仍可能触发受检加法溢出。普通 range lowering 已做最大值保护，但标准库未统一。
- 实施：明确步长零/方向不符规则；先判断下一元素是否在范围内，避免无用加法；使用统一 checked range primitive，容量计算先用宽整数并受预算约束。
- 验收：i64::MAX 单元素、i64::MIN 反向单元素、末步超出上界、空范围、步长极值；与循环/Range 规范差分。
- 依赖/归属：LC-10 / STD。

#### AUD-25 · 随机区间全宽溢出、模偏差和零状态（P1 / D）

- 源码：[stdlib/std/rand.cer:8-68](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/stdlib/std/rand.cer#L8-L68)。
- 发现与影响：uniform_range 的 (hi-lo)+1 在整个 u64 值域溢出；uniform_n、shuffle、pick 使用取模，通常不严格均匀；seed() 避免 0，但公开 State 构造约束仍需明确。非加密 PRNG 不可作为密钥来源。
- 实施：处理全宽区间与 0 状态；采用无偏 rejection sampling 或经验证的 bounded RNG；保留确定性状态传递，若算法变更影响回放则版本化。提供独立安全随机 API（OS CSPRNG）。
- 验收：最大范围、1/0、种子稳定、固定向量、分布测试、洗牌置换属性；避免把统计测试当作密码安全证明。
- 依赖/归属：STD / SEC。

#### AUD-26 · 标准库排序和去重算法复杂度（P1 / O）

- 源码：[stdlib/std/lists.cer:210-252](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/stdlib/std/lists.cer#L210-L252)；[stdlib/std/ordsets.cer:28-70](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/stdlib/std/ordsets.cer#L28-L70)。
- 发现与影响：sort 为稳定插入排序，最坏 O(n²)；uniq 对已有输出线性扫描并 clone；ordsets.from_list 每次重新插入构造，最坏 O(n²)。实际克隆成本取决于后端所有权与缓冲复用。
- 实施：小输入保留插入排序，大输入用稳定 O(n log n) 算法；Hash/Eq 可用类型用保序哈希去重；ordsets 排序后一次去重；对比较/哈希效果和 NaN 契约明确。
- 验收：随机、逆序、已排序、重复键、稳定性、拥有型元素，1e3/1e4/1e5 规模测时间与分配；相同语义前后对照。
- 依赖/归属：STD / LC-11 / LC-27。

#### AUD-27 · 集合、队列、字符串库的重复复制（P1 / O）

- 源码：[stdlib/std/maps.cer:25-44](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/stdlib/std/maps.cer#L25-L44)；[stdlib/std/queue.cer:23-63](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/stdlib/std/queue.cer#L23-L63)；[stdlib/std/string.cer:33-51](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/stdlib/std/string.cer#L33-L51)；[stdlib/std/pg.cer](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/stdlib/std/pg.cer)。
- 发现与影响：多处显式 clone 后更新；双栈队列结构合理，但转移时复制；repeat/join 逐步 concat，可能重复分配；pg 用纯 Map/Vec 不能直接宣称具有分布式 membership 语义。
- 实施：保留值语义，新增消费式/借用式接口或最后使用分析；容量预测、move 转栈、String Builder、typed iter；测量而非把所有 clone 均删掉。
- 验收：原值仍可用、别名独立性、空/大集合、Unicode、队列 FIFO、重复成员规则；同规模分配及吞吐。
- 依赖/归属：STD / LC-04 / LC-09 / LC-11 / MEM-05。

#### AUD-28 · ZIP 解压累计预算和归档结构验证（P1 / R）

- 源码：[src/ucellc-mir/src/codecs/zip.rs:150-213](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucellc-mir/src/codecs/zip.rs#L150-L213)；[src/ucellc-mir/src/codecs/zip.rs:235-259](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucellc-mir/src/codecs/zip.rs#L235-L259)；[stdlib/std/zip.cer:55-65](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/stdlib/std/zip.cer#L55-L65)。
- 发现与影响：已有 512KiB/1024 项和 CRC 检查；累计解压预算在当前 entry 解压后才检查，局部 header/central directory 一致性、重复路径和 flags 等仍应深审。extract_file 当前提取全部文件再查找。
- 实施：将剩余预算传入 inflater，验证 header 一致性及支持 flags，明确重复路径拒绝策略；选择性提取避免无关解压；不取消 CRC/限额。
- 验收：合法 Store/Deflate、多项累计超限、错误 CRC、header 冲突、截断、单文件提取；fuzz 与资源上限。
- 依赖/归属：STD / SEC / QA。

#### AUD-29 · 推导式优化必须统一可观察语义（P0 / R）

- 源码：[src/ucellc-mir/src/nested.rs:764-812](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucellc-mir/src/nested.rs#L764-L812)；[src/ucellc-mir/src/nested.rs:2306-2311](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucellc-mir/src/nested.rs#L2306-L2311)；[src/ucellc-mir/src/vector_liveness.rs](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucellc-mir/src/vector_liveness.rs)。
- 发现与影响：普通表达式降级会构造推导式结果；需针对同步/异步各入口确认。删除容器、融合循环、提前退出不能改变原先的错误顺序、资源边界、副作用、取消和恢复位置。
- 实施：先统一效果/异常/预算契约和 HIR lowering，再实施 discarded result、融合、容量预测、RC elision；各后端复用相同的优化证明。
- 验收：显式丢弃、死局部、末尾返回、Map 重复键、Binary 非法字节、跨 await、?、带副作用及可能溢出的表达式；MIR 结构与结果同时检查。
- 依赖/归属：LC-02~04 / LC-27 / MEM-08。

#### AUD-30 · 测试门禁与文档覆盖不一致（P1 / D）

- 源码：[.github/workflows/runtime-s0.yml:1-64](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/.github/workflows/runtime-s0.yml#L1-L64)；[docs/language/语法审计.md](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/docs/language/语法审计.md)；[docs/release/1.0范围冻结.md](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/docs/release/1.0范围冻结.md)。
- 发现与影响：工作流严格 Clippy 只 Windows，完整 native integration 主 job 为 Windows；全仓 Rust 单测试线程。历史语法/范围文档不能替代当下后端支持矩阵；当前已有 HTTP/2/3 模块但旧范围仍可能标为后续。
- 实施：建立自动生成的 capability matrix、全入口正负例、Linux native parity、并行/随机交错专项、fuzz/差分和文档可运行示例；不因 CI 限额降低测试。
- 验收：每个语法/API 实际后端状态可查询；CI 记录 SHA、日志、测试数量与失败项；不同模式不混淆。
- 依赖/归属：QA / ARCH / LC-00 / LC-30。

#### AUD-31 · 多代运行时、ABI 与持久化组件并存（P1 / R）

- 源码：[src/ucell-async-vm/src/lib.rs:1-3](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-async-vm/src/lib.rs#L1-L3)；[src/ucellc-native-async/src/lib.rs:1-10](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucellc-native-async/src/lib.rs#L1-L10)；[src/ucell-runtime/src/lib.rs:1-7](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-runtime/src/lib.rs#L1-L7)；[src/ucell-nested-vm/src/lib.rs:1-6](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-nested-vm/src/lib.rs#L1-L6)；[src/ucell-inbox/src/lib.rs:1-4](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-inbox/src/lib.rs#L1-L4)。
- 发现与影响：多个模块仍自称 prototype/bootstrap，与生产入口并存。注释可能过期，不能据此判断完全未使用；重复 actor、async、mailbox、wire、release、durable 实现可能带来覆盖漏洞。
- 实施：建立 Cargo feature/依赖/API/CLI 动态调用图，标记 production/compat/experimental/test-only；选择权威实现，先迁移调用与测试再删旧路径。按用户需求收敛业务持久化范围。
- 验收：生产构建及 feature 矩阵、所有公开入口、示例、旧包兼容；不删除必要的 pin、协议版本、安全测试和发布计数机制。
- 依赖/归属：ARCH / RV / LC / MEM。

#### AUD-32 · 资源表回调与析构重入（P1 / R）

- 源码：[src/ucell-table/src/lib.rs:58-99](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-table/src/lib.rs#L58-L99)；[src/ucell-table/src/lib.rs:127-142](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-table/src/lib.rs#L127-L142)；[src/ucell-nested-vm/src/concurrent/reclaim.rs:45-119](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-nested-vm/src/concurrent/reclaim.rs#L45-L119)。
- 发现与影响：表的部分释放已移出 shard 锁；with/update 仍在锁内执行用户回调，文档禁止重入和阻塞。Table reclaimer 已持额度至实际析构，不应重复开发。
- 实施：区分内部受信短回调与对外用户闭包；优先快照+CAS 或明确原子原语；析构不持业务锁，限制 callback 工作量及跨 Actor 调用；已有后台回收扩展时保留 credit。
- 验收：重入、panic、长 callback、并发 close/CAS、资源额度恢复；普通读写不被慢析构拖住。
- 依赖/归属：MEM-11 / STD / RV-11。

## 3. 全仓 56 个 crate 的审计矩阵

说明：每个 crate 的入口源码已通过连接器读取并筛查关键实现/API。**K** 表示另有关键函数或相关子模块的定向深审（本文第 2 节及先前三份计划）；**I** 表示入口级审查，仍须阅读其余实现、跨 crate 调用关系和测试。两种状态均未代表通过验收。

对所有行执行通用基线：正/负例、边界、取消/超时、资源限制、线程安全、panic/错误处理、兼容性、复杂度、源码/文档一致性、Windows/Linux 适用性。不适用项标 N/A 并说明理由。

| crate（入口链接） | .rs 数 | 覆盖 | 归属 | 深审重点 | 验收重点 |
| --- | ---: | --- | --- | --- | --- |
| [ucell-abi](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-abi/src/lib.rs) | 1 | K | REL/FFI | C ABI 布局、usize/对齐/目标平台、版本握手、指针/输出容量、unwind | Rust/C sizeof/offset 对照，错误 ABI、旧版本、空指针与可信扩展负例 |
| [ucell-allocator](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-allocator/src/lib.rs) | 1 | I | MEM | mimalloc/System 混合阈值、realloc 跨阈值、对齐及释放配对 | 阈值±1、零长度、不同对齐、跨线程释放、OOM 注入 |
| [ucell-app](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-app/src/lib.rs) | 1 | I | REL/RT | ProgramCell 状态票据、ReplayWindow 额度、状态提交/迁移、重入 | 重复 request、状态 revision、冲突、故障、升级与回执 |
| [ucell-arb](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-arb/src/lib.rs) | 1 | K | PKG/SEC | 签名域、规范编码、path/大小、重复、counter、target/ABI | 黄金包、损坏、签名拒绝、边界、Windows 设备名与路径 |
| [ucell-async-host](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-async-host/src/lib.rs) | 1 | I | ARCH/RT | 早期 async plan 驱动、timeout/exit links、清理及阻塞边界 | 旧 API 可达性、取消竞争、关闭、late completion、迁移 |
| [ucell-async-vm](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-async-vm/src/lib.rs) | 1 | I | ARCH/COMP | 早期 PlanMachine、snapshot/restore、受限数值/状态 | 与主执行路径差分；若仅兼容则明确 feature 和退役条件 |
| [ucell-cache](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-cache/src/lib.rs) | 1 | K | SEC/REL | 可信缓存目录、ACL、文件身份、临时文件、依赖 closure | 路径变化、并发 stage、版本清理、读写权限 |
| [ucell-cli](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-cli/src/main.rs) | 1 | K | PKG | 旧管理 CLI、pack/inspect、密钥读取、诊断 | 有界输入、错误输出、无凭据泄露、与主 CLI 分工 |
| [ucell-code-lifetime](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-code-lifetime/src/lib.rs) | 1 | K | REL/MEM | CodeImage pin、发布 epoch、回收、卸载重入 | 活跃帧/异步回调 pin、旧版本退休、版本上限与并发重入 |
| [ucell-coro](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-coro/src/lib.rs) | 1 | I | RT/COMP | Stackless 状态机、resume/cancel、预算、drop glue | 错误事件、双 resume、panic、旧代码保活 |
| [ucell-counter](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-counter/src/lib.rs) | 1 | K | REL/SEC | append journal、sync 失败、counter floor、单 writer | 截断/失败注入、满日志、并发打开、与 CounterStore 统一 |
| [ucell-distributed](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-distributed/src/lib.rs) | 37 | K | DIST | 握手、身份、RPC credit、session fencing、节点发现、监视、发布 | 双向认证、断网、重连、拥塞、重复/迟到、混合版本、权限 |
| [ucell-effects-executor](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-effects-executor/src/lib.rs) | 1 | K | NET/RT | 有界 offload、单 receiver 锁、shutdown/join、panic | 队列满、阻塞任务、关闭、取消、吞吐与公平 |
| [ucell-eval](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-eval/src/lib.rs) | 94 | K | COMP/REL/TOOLS | CLI/Shell/项目/native/resident 多入口、发布 journal、诊断与能力权限 | 同源码多入口、禁用 Shared、包/部署、跨平台、状态热更 |
| [ucell-inbox](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-inbox/src/lib.rs) | 5 | I | ARCH/REL | durable inbox 日志、owner fencing、轮转、重放范围 | 先确认必要性；保留部分的崩溃边界、磁盘限额、重放禁止 |
| [ucell-io](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-io/src/lib.rs) | 4 | K | NET/FFI | OpToken、completion 与 buffer pin、Windows IOCP/AcceptEx | cancel/close 与 completion 交错、句柄重用、部分 I/O |
| [ucell-lifecycle](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-lifecycle/src/lib.rs) | 2 | I | REL/FFI | ImagePin 原因、资源析构、计数/回收 | pin 创建失败、drop、回调寿命、统计一致 |
| [ucell-loader](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-loader/src/lib.rs) | 1 | K | SEC/REL | 动态加载、ABI、路径/依赖、trusted native | 见 AUD-13，旧帧/依赖卸载矩阵 |
| [ucell-mailbox](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-mailbox/src/lib.rs) | 3 | K | RT | 全局/per-tag FIFO、索引、领取事务、Ref 语义 | 随机模型对照、关闭/迁移、容量、取消、20k 不相关积压 |
| [ucell-memory](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-memory/src/lib.rs) | 1 | K | MEM | ActorArena、SharedBytes、BufferPool、析构与缓存 | dropless/Drop、零拷贝、借用越界、缓存预算、跨线程 |
| [ucell-native-adapter](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-native-adapter/src/lib.rs) | 1 | K | FFI | 同步 guest output retry 与状态/回复编解码 | BufferTooSmall、错误返回、效果只执行一次 |
| [ucell-native-async](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-native-async/src/lib.rs) | 1 | K | FFI/COMP | native resume ABI、输出 resize、Frame/Effect/Reply | 五种事件、重复恢复、retry 不重复效果、限额 |
| [ucell-nested-vm](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-nested-vm/src/lib.rs) | 105 | K | RT/COMP/MEM/NET | 生产 Actor、JIT、直接消息、等待、状态、NIF、协议 | 前三专项全部正确性与性能门禁；进一步逐文件审查 |
| [ucell-net](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-net/src/lib.rs) | 25 | K | NET | mio、epoll、IOCP、socket ownership、read/write reactor | 真实 active/ passive 路径、半包、关闭、吞吐、限额 |
| [ucell-noded](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-noded/src/main.rs) | 1 | I | DIST/TOOLS | 节点发现 daemon 配置、绑定、生命周期 | 默认 loopback、远程只读权限、关停/端口回收 |
| [ucell-protocol](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-protocol/src/lib.rs) | 1 | K | NET | HTTP/WS framing、增量性、重复 parser | 非法/合法协议差分、分片、限制与复杂度 |
| [ucell-release](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-release/src/lib.rs) | 11 | I | REL/ARCH | 签名 native 发布、router、effect/async admission、durable 分支 | prepare/commit/abort/release、资源预留、旧镜像、范围取舍 |
| [ucell-rpc](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-rpc/src/lib.rs) | 1 | K | DIST/ARCH | 旧阻塞相关表、ID、超时完成竞态 | 序号耗尽、Worker 禁止阻塞、cancel/late completion |
| [ucell-runtime](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-runtime/src/lib.rs) | 1 | I | RT/ARCH | S0 Actor/VM、token、监督/退出、shutdown、基础 scheduler API | 可达路径、Actor identity、关闭、监视、压力、锁顺序 |
| [ucell-scheduler](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-scheduler/src/lib.rs) | 1 | K | RT | M:N、work stealing、单消费、shutdown、budget | 公平性、park/wakeup、队列上限、长 native、混合负载 |
| [ucell-schema](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-schema/src/lib.rs) | 5 | I | REL/COMP | canonical schema、默认值、类型、递归预算、迁移 patch | golden bytes、跨平台、非法字段、未知版本、decode limits |
| [ucell-store](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-store/src/lib.rs) | 1 | I | ARCH/REL | snapshot 文件大小、完整性、路径、恢复范围 | bounded read、截断、原子性；确认是否保留 |
| [ucell-supervisor](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-supervisor/src/lib.rs) | 1 | I | RT/OTP | one_for_one/all/rest、重启窗口、child 退出与替换 | 重启风暴、旧 ref、失败工厂、stop/drain、顺序 |
| [ucell-table](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-table/src/lib.rs) | 2 | K | STD/MEM | 分片表、键/值析构、容量、CAS、用户回调 | 并发容量、重入、clear 语义、版本比较、析构 |
| [ucell-timer](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-timer/src/lib.rs) | 1 | I | RT | 旧 timer service、deadline、取消、pin、单线程 callbacks | 高并发到期、重入/阻塞、shutdown、ID exhausted |
| [ucell-tls](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-tls/src/lib.rs) | 1 | K | NET/SEC | rustls 配置、证书、ALPN、握手限额、client cert | 过期/错误主机名、握手超时、mTLS、证书轮换 |
| [ucell-upgrade](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-upgrade/src/lib.rs) | 3 | I | REL | 协调状态机、shadow state、live release、版本回滚 | 锁序、并发撤销、失败原子性、跨 VM 版本 |
| [ucell-value-audit](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-value-audit/src/lib.rs) | 1 | I | MEM/QA | 审计 staticlib allocator、原生 leak 统计 | 工具本身开销、alloc/dealloc/realloc、DLL 卸载 |
| [ucell-value-runtime](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-value-runtime/src/lib.rs) | 5 | K | MEM/FFI | same-image ABI、malloc/free、meter、native heap/node cache | OOM、错误清理、不同 allocator、跨 DLL、配额 |
| [ucell-wire](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucell-wire/src/lib.rs) | 2 | K | DIST/REL | typed envelope、schema registry、wire adapter、checksum | 格式、非法长度、版本矩阵、在途保留、退休 |
| [ucellc-actor](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucellc-actor/src/lib.rs) | 10 | I | COMP/REL | Actor 生成、handler ID、local request/receive/select、native guest | 消息类型、版本 ID、热更、不同执行模式、拒绝不支持项 |
| [ucellc-async-llvm](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucellc-async-llvm/src/lib.rs) | 1 | I | COMP | scalar async lowering、frame layout、状态 dispatch | LLVM IR verifier、错误恢复、与 Typed MIR 差分 |
| [ucellc-async-mir](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucellc-async-mir/src/lib.rs) | 18 | K | COMP/MEM | effects、control/liveness、callable、Shared 拒绝、续延 | 跨 await 活跃值、取消、?、source/region 指纹、非法 IR |
| [ucellc-cli](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucellc-cli/src/lib.rs) | 3 | I | COMP/PKG | 共享编译入口、native linker、目标配置与错误诊断 | 不同 target/flags、工具链缺失、输出安全、退出码 |
| [ucellc-compat](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucellc-compat/src/lib.rs) | 1 | I | REL/COMP | 加法 schema 兼容、状态/handler 演进 | 改名/增删/重排/类型/默认值、显式迁移 |
| [ucellc-continuation](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucellc-continuation/src/lib.rs) | 1 | I | COMP | 早期 frame lowering、fingerprint、验证器 | 无悬空槽、边/类型、await ordinal、旧版本兼容 |
| [ucellc-effects](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucellc-effects/src/lib.rs) | 1 | I | COMP/SEC | purity、suspend、migration effect 及调用传递 | 泛型/闭包/递归效果、假纯函数、宿主原语、拒绝未声明效果 |
| [ucellc-hir](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucellc-hir/src/lib.rs) | 2 | K | COMP | 类型推导、聚合、标准库、后端 profile 差异 | 全语法正负例、泛型、错误位置、effect/ownership 交叉 |
| [ucellc-lexer](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucellc-lexer/src/lib.rs) | 1 | K | COMP | UTF-8 span、数值、转义、注释、输入资源 | 任意 UTF8/非法字节入口、极端嵌套、诊断与 fuzz |
| [ucellc-llvm](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucellc-llvm/src/lib.rs) | 7 | I | COMP/FFI | scalar/tagged/nested/async LLVM、checked arithmetic、ABI | IR verify、优化级别差分、fuel、浮点与溢出、native cleanup |
| [ucellc-mir](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucellc-mir/src/lib.rs) | 33 | K | COMP/MEM/STD | Typed MIR、SSA、monomorphize、heap/codec、集合与数值 | 验证器、优化前后语义、资源、fuzz、跨后端 |
| [ucellc-native-async](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucellc-native-async/src/lib.rs) | 5 | I | COMP/REL | bootstrap/LLVM/direct native 产物、链接与 Frame ABI | 真实机器码路径证明、回归、禁止 fallback 静默改变语义 |
| [ucellc-ownership](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucellc-ownership/src/lib.rs) | 1 | K | COMP/MEM | AST 所有权、借用、move path、泛型及逃逸 | AUD-02；typed MIR 所有权验证与负例 |
| [ucellc-packager](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucellc-packager/src/lib.rs) | 1 | K | PKG/SEC | native artifacts、metadata 验证、签名、输入上限 | 同一编译输出、错误 schema、签名 key 不入包、再验证 |
| [ucellc-parser](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucellc-parser/src/lib.rs) | 25 | K | COMP | Pratt、模式、宏、糖、语法兼容、错误定位 | LC-01 等；语法 fuzz、嵌套上限、宏 hygiene、兼容 |
| [ucellc-project](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/src/ucellc-project/src/lib.rs) | 7 | K | PKG/COMP | 多模块链接、deps、UCM/UCP、可见性、shell | AUD-16~18、循环/冲突、锁定、增量、跨平台 |

矩阵共 56 个 crate、446 个 Rust 文件；K=32，I=24。K/I 是定向审查深度，不是文件覆盖百分比，不应从该数字推导已审查多少行代码。

## 4. 标准库全模块盘点与专项验收

这里按前轮真实 `stdlib/std` 目录盘点逐个列出 53 个模块。以下 K/I/T 是既有底稿的覆盖标记，本次没有重新拉取源码；标准库 AUD-24~27 等结论执行前尤其要逐行核实原链接及当前实现。**K** 为关键实现/函数已审；**I** 为读取入口/API 摘要；**T** 为已盘点模块名及 README 说明但本轮未单独读取完整入口。连接器达到调用上限后未将 T 项冒充已审。所有模块都须补齐复杂度、类型约束、资源、文档示例、错误返回和适用后端测试。

| 模块 | 覆盖 | 待审与验收重点 |
| --- | --- | --- |
| [application](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/stdlib/std/application.cer) | I | 启动、停机、配置和生命周期契约 |
| [atomic](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/stdlib/std/atomic.cer) | I | SeqCst、溢出、句柄类型、关闭/退出回收 |
| [base64](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/stdlib/std/base64.cer) | I | URL/普通、padding、非法输入与预算 |
| [bigint](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/stdlib/std/bigint.cer) | I | 数位表示、正规化、符号、除零、复杂度；考虑 limb 实现 |
| [binary](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/stdlib/std/binary.cer) | I | 切片、COW、查找/替换、分段拼接、字节限制 |
| [calendar](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/stdlib/std/calendar.cer) | I | 闰年、负时间戳、极值、时区和 RFC3339 契约 |
| [config](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/stdlib/std/config.cer) | I | 递归 merge、类型错误、重复 key 与资源上限 |
| [crypto](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/stdlib/std/crypto.cer) | I | 算法白名单、认证失败、nonce 管理、KDF 限额、安全 RNG |
| [debug](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/stdlib/std/debug.cer) | I | stacktrace/await 链、源码映射、隐私和限额 |
| [decimal](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/stdlib/std/decimal.cer) | I | scale、舍入、除法、负零、最大位数与复杂度 |
| [distributed](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/stdlib/std/distributed.cer) | I | 节点视图一致性、权限、重连状态 |
| [dns](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/stdlib/std/dns.cer) | I | 解析超时、缓存、TTL、地址策略和池隔离 |
| [filename](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/stdlib/std/filename.cer) | I | Unix/Windows 路径差异、UNC、盘符；非安全沙箱 |
| [fs](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/stdlib/std/fs.cer) | I | 权限、根目录、超时、部分写和原子写区别 |
| [gen_server](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/stdlib/std/gen_server.cer) | I | CallError、timeout/cancel、handler 结果与 Ref 生命周期 |
| [hex](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/stdlib/std/hex.cer) | I | 大小写、奇数长度、非法字符、低分配 |
| [http](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/stdlib/std/http.cer) | I | 解析/序列化一致性、限额与歧义拒绝 |
| [http1](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/stdlib/std/http1.cer) | I | 半包/流水线、keep-alive、发送/接收预算 |
| [http2](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/stdlib/std/http2.cer) | K | 实际 h2 后端，流控、ALPN、stream/connection quotas、关闭 |
| [http3](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/stdlib/std/http3.cer) | K | 实际 h3/quinn 后端，QUIC 配额、握手、流和端点寿命 |
| [io](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/stdlib/std/io.cer) | I | 输出一致性、输出限制、日志交错 |
| [json](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/stdlib/std/json.cer) | I | 重复键、数值精度、Unicode、深度、流式及内存 |
| [list](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/stdlib/std/list.cer) | I | 链表递归 Heap、尾部借用、深树回收 |
| [lists](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/stdlib/std/lists.cer) | K | seq 溢出、插入排序、uniq、克隆及线性复杂度 |
| [logger](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/stdlib/std/logger.cer) | I | 日志过滤、格式化、隐私、异步有界输出 |
| [maps](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/stdlib/std/maps.cer) | K | 值语义、clone、键约束、迭代顺序、批量更新 |
| [math](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/stdlib/std/math.cer) | T | 整数最小值 abs、溢出、浮点 NaN、gcd/lcm/pow |
| [mutex](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/stdlib/std/mutex.cer) | T | 回合所有权、取消、超时、重入、关闭、死锁 |
| [option](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/stdlib/std/option.cer) | T | 空值分支、惰性 fallback、所有权 |
| [ordsets](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/stdlib/std/ordsets.cer) | K | 排序/去重、O(n²) 构造、比较约束 |
| [pg](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/stdlib/std/pg.cer) | I | 成员唯一性、退出清理；与真实节点 group API 区分 |
| [proplists](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/stdlib/std/proplists.cer) | T | 重复 key 的 first/all 语义、查找/构造复杂度 |
| [queue](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/stdlib/std/queue.cer) | K | 双栈、move 转移、摊还复杂度及拥有型元素 |
| [rand](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/stdlib/std/rand.cer) | K | 全宽区间、模偏差、种子、可复现性与 CSPRNG 区分 |
| [re](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/stdlib/std/re.cer) | T | 正则编译/匹配上限、Unicode、替换、空匹配 |
| [result](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/stdlib/std/result.cer) | T | 错误类型、传播、资源清理、分支惰性 |
| [set](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/stdlib/std/set.cer) | I | Map 键约束、insert/remove 值语义 |
| [sets](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/stdlib/std/sets.cer) | I | 哈希、保序、集合代数、clone 与大小选择 |
| [stack](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/stdlib/std/stack.cer) | T | push/pop、空栈、move 和容量 |
| [string](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/stdlib/std/string.cer) | K | UTF8 单位、repeat/join Builder、切片/容量 |
| [supervisor](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/stdlib/std/supervisor.cer) | T | 重启策略、强制/优雅退出、旧身份与熔断 |
| [table](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/stdlib/std/table.cer) | T | typed handle、字节额度、CAS、快照、回收 |
| [tcp](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/stdlib/std/tcp.cer) | T | 控制权、帧/主动收包、半关闭、发送背压 |
| [term](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/stdlib/std/term.cer) | T | UCT 规范、原子白名单、深度/大小与跨版本 |
| [test](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/stdlib/std/test.cer) | T | 断言、失败位置、参数化、property 与并发测试 |
| [time](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/stdlib/std/time.cer) | T | monotonic vs wall、精度、溢出、平台一致性 |
| [timer](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/stdlib/std/timer.cer) | T | 单位、deadline、负/超限、取消和到期精度 |
| [tls](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/stdlib/std/tls.cer) | T | 验证、CA、证书、握手及关闭 |
| [tree](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/stdlib/std/tree.cer) | I | 递归堆、clone、深树、复杂度 |
| [uri_string](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/stdlib/std/uri_string.cer) | T | percent 编码、解析/重组、IPv6/空组件与 Unicode |
| [ws](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/stdlib/std/ws.cer) | T | 分片、mask、UTF8、握手、close/ping/pong |
| [zip](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/stdlib/std/zip.cer) | K | 累计解压预算、归档结构、单文件选择性提取 |
| [zlib](https://github.com/e-asi/ucell/blob/f2908bb8479b8610dd7dc70724324d2b767bc140/stdlib/std/zlib.cer) | T | 输出/ratio/CPU 限额、截断、校验、流式压缩 |

标准库覆盖统计：K=9，I=26，T=18。已有的 53 个模块不等于已通过全部功能和性能测试。

## 5. 统一的专项执行包（总计划）

在三份既有计划基础上新增跨领域执行包。先为所有包建立可追溯入口、任务依赖、已实现/兼容/试验/待实现状态表；涉及多包的功能只允许一个实现负责人和一套回归。每一项按“调查 → 最小修复 → 证明 → 优化 → 验收”完成，不允许以增加 TODO 替代功能实现。

### GATE · 基线与范围冻结（P0）

- 关联发现：AUD-01,30。
- 工作内容：固定 HEAD、Cargo.lock、Rust/LLVM/Clang/OS；确认主 CLI 与实际后端。收集所有失败与跳过项。建立 CI/本地验收分类、合法授权的 runner、资源预算。
- 完成标准：可重复构建、支持矩阵、失败原始日志、审计台账；未通过不进入全面性能改造。

### COMP · 编译器语义与安全证明（P0）

- 关联发现：AUD-02,15,29,30。
- 工作内容：建立规范化 HIR/typed MIR、类型/作用域/trait/泛型/borrow/effect 验证；统一 checked arithmetic、NaN、转换、求值顺序、模式、错误传播。分析从 AST 到各后端的每个 lowering；非法 IR 拒绝；逐步完成 LC-00/01/02/20/27。
- 完成标准：每项语法有正负例、优化前后差分和所有适用后端；无静默 fallback；MIR 验证、跨挂起借用、native budget 通过。

### RT · Actor 并发、生命周期与调度（P0）

- 关联发现：AUD-03~06,21,23,32。
- 工作内容：建立 VM/Actor admission、mailbox、schedule token、wait、exit、close 的状态机及锁顺序。把 Gate、直接 RPC、timer、停止、监督/重启整合到 RV 计划。
- 完成标准：无双执行、丢消息、丢唤醒、死锁、额度泄漏；确定性交错 + 压测 + 正常/失败/取消/超时/热更交叉。

### SEC · 可信执行与资源安全（P0）

- 关联发现：AUD-10~14,16,19,25,28。
- 工作内容：威胁模型按本地可信源码、远程输入、第三方 source 包、签名 release、Native/NIF、嵌入宿主区分；I/O capability 最小授权；输入/输出/CPU/内存/句柄/网络/编译资源限额；密钥管理、安全依赖扫描和日志脱敏。
- 完成标准：明确 trust boundary；资源超限 fail closed；不可信 native 子进程隔离；输入解析 fuzz、路径/权限测试、无隐式联网或执行外部插件。

### REL · 发布、ABI 与热更新（P0）

- 关联发现：AUD-03,04,12~15,20。
- 工作内容：固定导出 identity、handler/type/schema IDs，原生 ABI version/target/layout，旧代码与旧 schema pin；原子发布和回退；相同 schema 代码替换与状态迁移分离；明确 draining/prepared/commit/release 和跨 VM 失败语义。
- 完成标准：热更期间 in-flight 消息、I/O、旧闭包、NIF、旧回执及 ABI 版本正确；失败不部分发布；重复发布的计数器安全；无永久旧版本泄漏。

### FFI · 原生互操作与阻塞隔离（P0）

- 关联发现：AUD-13~15。
- 工作内容：受信任 NIF 与 C ABI 约束明确；pin、所有权、符号、线程、panic、错误、输出 buffer 和 allocator 配对；同步快调用/阻塞 offload 分离；unsafe 入口明确 safety contract。
- 完成标准：C/Rust 双向 golden fixture、Windows/Linux DLL/SO、尺寸和对齐、取消、重复 free、旧版本、并行、异常、长任务测试。

### DIST · 节点通信、分布式 Actor 与 OTP（P0）

- 关联发现：AUD-10,20,21。
- 工作内容：复用已有发现、monitor/link、credit、session epoch、RPC 目录，完善 TLS/mTLS、节点身份、会话更新、版本协商、错误分类与背压。明确发送/准入/执行/提交/回执状态；不要求业务 exactly-once，不自动重放。
- 完成标准：2/3 节点、跨主机、断线/网络分区/重连、混合版本、半开连接、拥塞、权限拒绝、节点重启；监视事件和资源恢复按契约。

### NET · 跨平台 I/O 与生产协议（P1）

- 关联发现：AUD-11,22,23。
- 工作内容：定位标准库、mio、epoll/IOCP、Tokio h2/h3 的真实路由。先解决生命周期再做吞吐；复用成熟协议实现，集中 HTTP/WS/QUIC 边界/流资源/超时策略；后续支持 UDP、IoData/vectored I/O、合理的 DNS/cache。
- 完成标准：协议互操作、非法输入、TLS、半包/粘包/半关闭、极端慢客户端、取消/关闭/热更；worker 不被阻塞；同机与独立机吞吐延迟数据。

### STD · 标准库完整性、正确性和复杂度（P1）

- 关联发现：AUD-24~28,32。
- 工作内容：逐模块签名、文档、类型能力、输入/输出边界和算法审查；先修 seq/rand 及明确错误，再优化 sort/uniq/ordsets/queue/string；借用、迭代、builder、原地操作与 LC/MEM 共用。
- 完成标准：53 个模块支持矩阵及可运行文档；边界/属性/差分；规模曲线和分配计数；明确 CSPRNG、时间/Unicode/数值等语义。

### PKG · 项目、依赖和制品信任（P0）

- 关联发现：AUD-16~19。
- 工作内容：UCP/ARB/UCM 类型和信任区分、有界 reader、原子输出、锁文件语义、跨平台路径、可复现构建、缓存 key、包依赖解析。默认不因 check 自动拉未知依赖或执行未经授权的构建代码。
- 完成标准：clean/locked/offline/rebuild、版本冲突、包损坏、依赖变更、跨平台；产物 hash 与构建 metadata 可追溯。

### ARCH · 架构收敛、遗留路径及维护性（P1）

- 关联发现：AUD-07,09,21,30,31。
- 工作内容：56 crate 责任/依赖图、主入口/feature/动态路径/公开 API 归属；文档过期与真实实现分开，减少重复 VM/actor/async/协议；按需保留兼容入口，归档不需要的业务 durable 功能，保留发布安全元数据。
- 完成标准：无悬空入口、公共语义统一；feature 各自可构建；同一测试覆盖旧/新兼容路径；删减有明确引用及迁移证据。

### TOOLS · 开发者工具与可观测性（P1）

- 关联发现：AUD-01,17,30。
- 工作内容：先审核已存在 CLI/doc/debug/diagnostics，再补 fmt/lint/LSP/test/bench/profile/inspect/upgrade-check/explain-opt；建立 Observer 只读接口及按权限采样，默认低成本。
- 完成标准：可定位源码、模块、actor、等待、锁、版本及内存；诊断不持全局业务锁，不泄露内容/密钥；工具支持 Shell/项目。

### MEM · 无 GC 所有权及内存管理（P0）

- 关联发现：AUD-02,07~09,14,20,32。
- 工作内容：执行 MEM-01~18，基于真实 Arena/BufferPool/COW/last-use，先生命周期证明和配额，再分片、分配、Move、RC elision、延迟析构、内存诊断。
- 完成标准：高水位回归、长稳、百万 Actor、热更缓存、跨线程释放、失败/取消；逻辑/实际/保留/RSS 区分。

### LANG · 表达能力与编译器性能（P1）

- 关联发现：AUD-02,29。
- 工作内容：执行 LC-00~30；保持主语法和版本兼容，先修现有问题、统一效果、推导式结果消除，再推进模式、类型推导、Actor protocol、Builder、IoData 等。
- 完成标准：不改变原有表达式副作用、错误和预算；每个特性具备规范、IR、后端、文档与回归；重大变更按 edition。

### PERF · 正式性能优化与验收（P0）

- 关联发现：AUD-05~09,26,27,29。
- 工作内容：执行 RV-06~16 及对应 LC/MEM 优化；先定位热点再单项 A/B，消息、调度、状态、内存、网络、编译速度均覆盖，避免只优化 /hello 或单一标量场景。
- 完成标准：同机同负载同 worker/配置至少五轮、相同有效工作、CPU cycles/分配/延迟/RSS，报告统计分布，不能拿 CI 共享机器跑分作为正式结论。

### QA · 跨平台自动化、fuzz 与生产验收（P0）

- 关联发现：AUD-01,02,16,22,28~30。
- 工作内容：建立测试分类、属性/差分、结构化交错、Native 子进程隔离、故障注入、协议互操作、长稳、版本兼容、可复现 artifacts。所有缺陷先最小回归再修复。
- 完成标准：Linux/Windows 当前 SHA 完整报告；支持范围全部绿色，已知缺口显式记录且未虚称支持；安全/正确性通过后才给性能结论。

## 6. 需要主动补齐的工程能力与技术取舍

### 6.1 编译器与运行时应共同建立的契约

| 契约 | 权威内容 | 不可接受的行为 |
| --- | --- | --- |
| 求值/错误 | 左右求值顺序、短路、数值类型、溢出、匹配失败、? 与业务 Err | 优化器删除潜在错误或改变有副作用操作顺序 |
| 资源效果 | pure/nosuspend/host effect/可重试/不可重试、fuel、内存、输出 | 通过 Native/库调用绕过 quota；宣称取消可以停止任意 OS/FFI 调用 |
| Actor | identity、serial turn、state commit、send/request/receive、timeout | 同 Actor 业务 handler 并行写状态；超时自动重做业务 |
| 所有权 | move/copy/borrow/clone、region、pin、跨 Actor/await | Arena 逃逸、旧引用未保活、跨 allocator free |
| 热更 | export/handler ID、schema/ABI、旧帧、migration、rollback | 全局热更时混合版本、已提交 I/O 被假装回滚 |
| 网络 | admission、frame/byte credit、认证、序列与会话 | checksum 被当成密码学认证，已送达被当成已执行 |
| 制品 | compiler/target/features/schema/签名/依赖锁 | 把源代码缓存冒充机器码缓存，未校验制品视为授权 |

### 6.2 执行引擎能力矩阵（实施时自动生成）

按特性记录 `parse / type-check / ownership / lowering / VM / Shell / JIT / resume-JIT / AOT / native async / upgrade / cross-node`。每格只允许：supported+tests、rejected+diagnostic、unsupported、N/A。不能仅 parser 通过便宣传支持。

重点特性：全部整数宽度、f32/f64、Unicode、Binary/BitString、Option/Result、模式与守卫、闭包/泛型、尾递归、推导式、所有权、隐式挂起、Actor 状态、typed Ref、协议、FFI、异常/取消、热更、资源句柄。历史语法审计不等于当前 SHA 的数据。

### 6.3 标准库路线

- 核心集合：明确 `Vec/List/Map/Set/Queue` 的值语义和复杂度；选择稳定排序、迭代器、builder、原地更新、COW 或 Move，不将隐式深拷贝藏在便捷接口中。
- 数值：受检整数、饱和/环绕显式 API，浮点 NaN/Inf、Decimal 精确性、BigInt 位数与计算配额；对算法升级做差分与基准。
- 二进制/文本：统一索引单位，checked length、流式处理、分段发送、零拷贝切片及大底层缓冲引用保留策略。
- 网络/资源：类型化句柄，owner/关闭/转移明确，结构化错误；保留通用库现有 TLS/HTTP2/3/WS，审查后补缺，不以协议自研数量为目标。
- 安全库：OS CSPRNG、密码学 API 使用成熟实现；确定性游戏 RNG 与安全随机明确隔离；不要自己设计加密算法。
- 工程库：日志、监控、配置、测试、时间/路径一致性、编码、环境变量。数据库驱动属于库生态，不引入到语言层调度/分布式核心。

### 6.4 热更新与单文件产物路线

| 产物 | 现阶段应明确的职责 |
| --- | --- |
| `.cer` | 源码和语言契约 |
| `.ucm` | 当前 source artifact cache；未来可增加验证过的 IR/cache 版本 |
| `.ucp` | 可移植单文件源码/中间表示包；载入时完整校验，明确是否需要签名策略 |
| `.arb` | 签名 release bundle，native/metadata/schema/资源受签名保护 |
| `.exe` / ELF | 原生 AOT 独立可执行，明确能否在线加载模块、如何进入 VM |
| `.dll` / `.so` | 受信任 Native/NIF，限定目标/ABI、完整依赖与代码生命周期 |

用户目标是单文件编译/打包及热更新，不应将当前封装源文件的包直接称为原生单文件机器码。应根据真实实现和验收明确每种产品形态，不必所有模式都有同一套动态加载方案。

### 6.5 架构收敛决策表

| 类别 | 推荐取舍 | 前置证据 |
| --- | --- | --- |
| S0/早期 async/guest prototype | 确认生产可达性；若只用于兼容，标记 feature/退役期限 | Cargo deps、CLI routing、integration tests |
| durable inbox/store/checkpoint | 用户不要求完整业务恢复；不继续扩张；可隔离或移除真正无必要的功能 | 区分业务恢复和 release 安全；不得删现有必要依赖 |
| Shared GC | 不再支持任意可变共享；清理遗留路径 | 所有入口禁用负例、包兼容验证 |
| JIT/LLVM/Native | 保留适合实际产品的后端；共用 typed contracts/validators | 可运行能力矩阵及差分 |
| HTTP2/3 | 复用已有 h2/h3/quinn，重点审查配额与适配，不自造协议 | 实际 host driver 路由与协议测试 |
| 原生扩展 | Trusted fast NIF 与阻塞隔离、非信任插件分开 | 明确 ABI/权限及子进程隔离 |
| 调试与观测 | 采样、分片、权限限制；默认低开销 | 对照开启/关闭开销及数据泄漏检查 |

## 7. 总体执行依赖与前三份专项计划衔接

以下顺序是建议的实施决策，不意味着用户已批准额外功能或重写。任务必须以新 HEAD 复核后再改，避免多个专项反复修改同一机制。

| 阶段 | 主任务 | 解锁条件 |
| --- | --- | --- |
| A0 | GATE/QA：构建、失败复现、任务/入口盘点 | 固定 SHA、证据与可重复测试命令 |
| A1 | COMP/RT/SEC/REL/FFI/PKG：先修正确性与安全 | 基线和最小回归；类型、锁、生命周期与输入预算明确 |
| A2 | MEM/NET/DIST：资源、通信、原生边界和内存 | 对应安全前置通过；完整状态机和配额 |
| A3 | PERF + STD：有证据的性能热点 | 同机基线；每批独立 A/B；正确性持续通过 |
| A4 | LANG/TOOLS/ARCH：语法、生态与结构收敛 | 语义/效果/所有权验证可靠，API/版本策略明确 |
| A5 | QA：生产验收、长稳、跨节点/跨平台 | 所有发布阻塞项关闭、无未说明的测试失败 |

### 7.1 原三份计划任务依赖

| 总计划任务 | 原计划对应 | 执行约束 |
| --- | --- | --- |
| Gate / 正确性 | RV-00~05、LC-00~02、MEM-02/17 | 优先前置，合并回归 |
| 运行时性能 | RV-06~16 | 先 profile，再选择证据最强热点 |
| 集合/推导式优化 | LC-03/04/10/11/17/18/27、MEM-05/08/09 | 统一优化器与资源效果契约 |
| 类型/Actor 语法 | LC-05~16、LC-19~25 | 不破坏接口 ID、状态/Ref/资源生命周期 |
| 数据布局 | LC-26/27、RV-09/12、MEM-04/06/07/10 | 先所有权和 ABI；逻辑布局与物理布局分离 |
| 内存回收 | MEM-01~18、RV-07/09/12/15 | 已有 ActorArena/Table reclaimer/池先复用 |
| 网络 | RV-13、LC-12/24、MEM-05/13 | 同一 I/O owner/credit/取消契约 |
| 热更新 | RV-01/02/14/15、LC-13/15/20、MEM-15 | 发布安全、旧代码 pin、schema 历史窗口 |
| 工具与验收 | RV-16、LC-28/30、MEM-16/18 | QA 统一收口；不重复统计任务为完成数 |

配套文件：

- `UCell_01_Runtime_Performance_Execution_Plan.md`（RV-00~16）
- `UCell_02_Language_Compiler_Execution_Plan.md`（LC-00~30）
- `UCell_03_No_GC_Memory_Management_Execution_Plan.md`（MEM-01~18）

原三份合计 66 项任务，本报告不应被简单相加计算成若干个互不相干的开发任务。AUD 条目是证据与修复索引；执行包是责任与验收组织层。


### 7.2 整改工作单（EX-01~30）

本表把 AUD 发现、各专项执行包及原三份计划组织成 30 个可分批完成的工作单。每行必须产出证据，不是只有“检查一下”的空任务。`前置` 指该任务的**实现或正式验收门禁**；源码调查、最小复现和设计可并行准备。跨模块影响较大时拆成小提交，但台账仍使用对应 EX 主编号。初始状态一律 OPEN；执行者依据新 HEAD 更新。

| 工作单 / 阶段 | 归属与原任务 | 前置 | 实施内容与必须产出 | 关闭条件 |
| --- | --- | --- | --- | --- |
| EX-01 · A0 / P0 基线固定 | GATE、AUD-01、RV-00、LC-00、MEM-16 | 无 | 导出真实 HEAD、Cargo metadata、features、工具链、CLI 路由；收集当前测试失败与忽略清单；记录可重复命令和输出目录 | 有可复核的 SHA/环境/测试结果；环境阻塞明确标 BLOCKED，不虚报通过 |
| EX-02 · A0 / P0 文件级审计台账 | ARCH/QA、全部 AUD | EX-01 的源码基准 | 将第 3、4 节矩阵扩展到每个文件、公开接口、unsafe/FFI 边界和跨 crate 路径；登记未审项目、证据、负责方 | 实际 HEAD 的目录清单与台账覆盖一致；不把 K/I/T 计为已验证 |
| EX-03 · A0 / P0 语义与产品能力矩阵 | COMP、AUD-02/29/30、LC-00/02 | EX-01 的基准 | 确认语法、类型、效果、错误、fuel、状态提交、各执行后端支持范围；建立负例诊断与后端差分 oracle；区分独立 AOT 与受管 VM | 逐项明确语义、支持/拒绝/N/A 和证据；后续新增特性必须登记 |
| EX-04 · A1 / P0 UCP/ARB/CLI 输入预算 | PKG/SEC、AUD-16/19 | EX-01 | 先修 `load_package` 的文件、count、分配、长度、重复项、flags、尾部边界；复用 bounded reader 至签名 CLI、cache、snapshot 等实际入口；检查路径/临时制品 | 合法包仍可加载；非法、截断、超限包可控拒绝；不泄漏内存、不启动代码；每入口负例 |
| EX-05 · A1 / P0 发布防回退和文件原子性 | REL/SEC、AUD-12 | EX-01 | 统一 counter floor 与 release journal 的 writer/锁/原子替换契约；区分首次初始化和异常缺失；验证失败不破坏旧发布记录 | Windows/Linux 每个写入步骤故障注入；旧值保留、防重放；不扩张业务持久化 |
| EX-06 · A1 / P0 安全所有权基础 | COMP、AUD-02、LC-02/11/20/27、MEM-17 | EX-03 | 建立 typed place、move path、loan/region/liveness、CFG merge、跨 await 验证；保留 AST 早期诊断；覆盖泛型、trait、impl、闭包及 Actor | 合法例与非法借用负例、跨引擎差分；未证实的场景 fail closed；不把完整 Rust 借用系统作为默认承诺 |
| EX-07 · A1 / P0 热更新准入和锁顺序 | RT/REL、AUD-03/04、RV-01/02 | EX-01、EX-03 | 先复现 Gate 与生产者交错、锁顺序、Control wait；明确线性化点和阶段；修复准入、drain/park/commit/abort 及取消 | 可控交错、活跃 HTTP、双向请求、迟到 completion；无死锁、双执行或混合发布 |
| EX-08 · A1 / P0 Ref 与请求生命周期 | RT/DIST、AUD-05/21、RV-03 | EX-03 | 统一 direct/普通/remote 回复的槽位及字节计量、迟到/取消/timeout、Ref generation、发布和释放；分类旧阻塞 RPC 路径 | 槽位/字节回到基线，旧会话消息拒绝，目标业务不被重放；选择接收顺序保持 |
| EX-09 · A1 / P0 调度与 Actor 退出正确性 | RT、AUD-06/23/32、RV-04/05/11/12 | EX-03 | 画出 spawn/send/schedule/park/wakeup/close/retire 状态机和锁图；核查 MPSC 发布间隙、监督退出、资源回调/析构、ID 与通知 | 暂停生产者、并发 stop、panic、取消、工作窃取、邮箱背压；token 无丢失/双派发 |
| EX-10 · A1 / P0 文件和宿主权限 | SEC/NET、AUD-11/23、RV-13 | EX-03 | 明确 `allow-io`、文件根、网络、进程、NIF 权限边界；不可信目录采用平台安全打开；核查符号链接/reparse point、文件类型、写入取消语义 | 权限矩阵及受控临时目录故障测试；拒绝越界访问；没有把逻辑限制宣传为 OS 沙箱 |
| EX-11 · A1 / P0 Native 加载和信任边界 | SEC/FFI/REL、AUD-13 | EX-04、EX-05 | 统一 staging/验证/加载/依赖身份；Windows ACL 和 DLL 搜索、Linux SO 依赖、安全临时文件；区分受信制品与不可信插件 | 受信库正常，错误签名、错误 target/ABI、依赖错配拒绝；旧映像 pin 不提前解除 |
| EX-12 · A1 / P0 ABI/NIF 安全闭环 | FFI/REL、AUD-14/15、MEM-15 | EX-03、EX-11 | 按 VM/代码版本绑定 NIF，锁外卸载；输出 buffer 重试契约、一次业务执行、FFI allocator/free、线程、panic、指针寿命、阻塞隔离 | C/Rust fixture、重复 free/容量/取消、旧帧同名 NIF、阻塞任务隔离；按平台记录 sanitizer 覆盖 |
| EX-13 · A1 / P0 内存计数与 Arena 析构安全 | MEM、AUD-07/08/09、MEM-01/02/17 | EX-03；新借用/region 能力依赖 EX-06 | 修复可证实的计数/代次边界；明确 `ActorArena` drop 合同、OwnedHandle 失败、共享缓存与 Shared 禁用验证；不提前引入 unsafe 快路径 | 计数/代次缩小空间测试、深树析构、循环引用约束、失败及取消后资源归零 |
| EX-14 · A1 / P0 分布式认证与授权 | SEC/DIST、AUD-10 | EX-03 | 定义本地开发/生产 transport profile；复用 rustls 完成身份绑定、TLS/mTLS、版本握手、密钥轮换和授权；测量握手及数据面开销 | 未授权、身份不匹配、过期证书、降级、超限均拒绝；生产节点业务流量有完整性和机密性 |
| EX-15 · A2 / P1 可复现依赖与包工程 | PKG、AUD-17/18/19、LC-28 | EX-04 | 解析并强制 lock SHA/source、依赖冲突、dirty checkout、offline/locked、显式 update；定义 UCM/UCP/ARB 缓存及产物语义，避免隐式执行未经授权依赖 | 干净目录和离线重建使用同一输入；锁不被静默改写；变更宏/ABI/工具链正确失效 |
| EX-16 · A2 / P0 版本与 Schema 退休 | REL/DIST/MEM、AUD-20、RV-14/15、MEM-15 | EX-05/07/11/12 | 统一 CodeImage、type/handler/schema identity、旧帧、旧闭包、回调、网络 session 及 codec pin；定义兼容窗口与缓存预算 | 混合版本、在途 RPC、旧帧、迁移拒绝、多轮热更；可解释每个 pin，退休后资源趋稳 |
| EX-17 · A2 / P0 分布式故障语义 | DIST/RT、AUD-08/10/20/21、EX-08 | EX-08/14/16 | 审查所有 node/rpc/credit/reconnect/monitor/link/discovery/group 路径；区分送达、准入、执行、提交、回执；有界重连、慢 peer 与广播，禁止盲目重放 | 双/三节点、断网/重连/分区/半开、重启、旧 epoch、拥塞、混合版本；记录错误类型和资源余额 |
| EX-18 · A2 / P0 I/O 生命周期与阻塞隔离 | NET/RT、AUD-23、RV-13 | EX-09/10/12 | 核查 IOCP/epoll/mio/Tokio 实际后端及完成/取消围栏；DNS/文件池/长 Native 工作、buffer pin、完成队列额度和 shutdown | 部分读写、cancel/complete、半关闭、慢 I/O、队列满、池耗尽和旧代码仍 pin；调度 Worker 不等待 OS |
| EX-19 · A2 / P1 网络协议生产化 | NET、AUD-22、RV-13、LC-12/24 | EX-18、EX-03 | 对 HTTP1/2/3、TLS、WS、TCP/UDP、DNS、RPC 逐协议列支持矩阵；统一增量 framing、大小/流/连接额度、超时和错误；复用 h2/h3/quinn 等已存在实现 | 正常互操作、碎片边界、非法头/帧、流控、关闭、慢客户端、资源边界；无未授权跨协议降级 |
| EX-20 · A2 / P1 标准库正确性收口 | STD、AUD-24/25/28/32 | EX-03、EX-02 | 复核 `seq/seq_step`、随机、ZIP、共享表具体证据；53 模块逐函数边界/签名/文档；统一数值/Unicode/时间/错误/资源约束 | 所有支持 API 有正负例及属性测试；旧底稿未证实项明确结论；不暗改 PRNG 回放或 wire 格式 |
| EX-21 · A2 / P1 运行时架构收敛 | ARCH、AUD-31、MEM-01 | EX-02/03 | 按真实可达性分类 S0、早期 continuation、Guest、当前 VM、durable 及 Shared 路径；共享权威实现/验证器，先迁移再清理；保留发布安全及兼容测试 | 生产/兼容/试验/测试依赖图；每个删除有调用与功能证据；feature matrix 通过 |
| EX-22 · A3 / P0 正式基线及热点定位 | PERF、RV-06、MEM-16 | EX-01/03；对应负载正确性通过 | 记录 Actor/消息/RPC/调度/内存/网络/编译/热更基线；针对热点分解到源码阶段；建立相同输入与结果校验 | 同机同配置至少五轮，原始结果、CPU/分配/尾延迟/RSS 齐全；CI smoke 不算正式跑分 |
| EX-23 · A3 / P0 Actor 与内存性能 | RV-07~12、MEM-03~14/17、AUD-05~09/32 | EX-06/07/08/09/13/22 | 依据实际热点按单项实施：对象表分片、消息移动、MPSC、状态布局、region、RC elision、异步析构、时间轮/调度/冷结构；保留安全前置 | 每项有优化前后相同正确性、资源预算及同机 A/B；负优化撤回，不因微基准牺牲尾延迟 |
| EX-24 · A3 / P0 高层表达式与 MIR 优化 | LC-01~04/10/11/27、MEM-08/09、AUD-29 | EX-03/06/22 | 先修区间求值、插值、子句等已有问题；实施推导式 discard/fusion、容量预测、SSA 优化，定义异常、fuel 和分配预算契约 | MIR 无未用容器构造、有效表达式不重放、错误/副作用/取消一致；不同后端 A/B 和差分 |
| EX-25 · A3 / P1 标准库与网络性能 | STD/NET、AUD-26/27、LC-09/12/17、RV-13 | EX-18/19/20/22/24 对应子项 | 分析 sort/uniq/queue/string/Map/codec 等复杂度与 clone；按证据复用内存、Builder、Iterator、IoData/分段发送、协议吞吐；不自研已有成熟算法 | 规模阶梯、真实业务输出、分配字节、吞吐/CPU/尾延迟，保序/稳定性及错误一致 |
| EX-26 · A4 / P1 语言能力扩展 | LANG、LC-05~26/29 | EX-03/06；每特性对应资源/ABI 前置 | 按原 LC 任务完成模式、推导、maybe/is/in、类型、函数、Actor 协议/状态机、资源、编译期、Stream、布局等；先规范并解决语法冲突 | 一项一规格、一套跨后端回归；显式兼容迁移；不把目标语法文档写成已支持 |
| EX-27 · A4 / P1 热更新规模与原生状态 | REL/PERF、RV-09/14/15、MEM-07/15 | EX-07/16/22/23 对应子项 | 分离代码入口替换与状态迁移；安全点/批次迁移、状态布局、旧映像回收；控制峰值内存和服务停顿 | 同 schema、变 schema、旧等待、回滚失败、百万 Actor 批次及多节点；不破坏既有原子发布契约 |
| EX-28 · A4 / P1 开发工具与可观测性 | TOOLS、LC-28、RV-15、MEM-16 | EX-01/03 | 先核对已有命令；补 fmt/lint/LSP/debug/doc/test/bench/profile/explain-opt；建立安全只读 Observer/inspect、等待图和内存/版本统计 | 工具适用于真实工程；默认低开销，权限/限额/脱敏；观测开启与关闭 A/B |
| EX-29 · 全阶段 / P0 持续测试与供应链门禁 | QA/SEC、AUD-01/30、LC-30 | EX-01/03 | 持续运行单元、差分、fuzz、Loom/故障注入、Native fixture、跨平台、依赖扫描/SBOM；记录 toolchain/feature matrix；修补现有 CI 缺口 | 变更对应回归真实通过；可复现失败输入，测试数量与忽略项可追溯；不能通过关闭检查实现绿色 |
| EX-30 · A5 / P0 综合生产验收 | QA/PERF、RV-16、LC-30、MEM-18 | 所有发布范围阻塞项及适用 EX | 用当前同一 SHA 进行 Linux/Windows 构建、真实业务、多节点、跨版本、百万 Actor、内存冷热回收、长稳与安全测试；更新发布范围与使用文档 | 第 9 节全部发布门禁通过；未通过/未支持范围明确，不宣称全部验收完成 |

**解释**：EX-17 所列 AUD-08 只用于跨节点拥有型载荷的安全边界，不另建 Owned 实现；EX-29 从 A0 开始贯穿所有阶段，而不是等到最后才测试。EX-26 只覆盖前面已讨论的语法扩展计划，若 1.0 范围仍冻结，则在适合版本中逐项安排，不擅自扩大 1.0。EX-27 只有在全组原子发布、回滚与旧帧 pin 契约确定后才能改变规模化迁移策略。

### 7.3 首批实施队列与依赖处理

优先处理有明确源码证据且修改边界较小的问题，而不是首先重写 VM：

| 队列 | 优先执行 | 原因 |
| --- | --- | --- |
| Q0：并行准备 | EX-01/02/03/29 | 建立基线、覆盖、语言契约和真实验证通道；其余小修复不必等待全仓测试基线完全绿色，但必须有独立回归 |
| Q1：可证实小修复 | AUD-12/16/18/19，EX-04/05/15 对应子项 | 发布元数据、包/依赖输入边界可用临时目录和最小 fixture 隔离验证；优先不依赖大规模架构改造 |
| Q2：关键并发与内存边界 | EX-06/07/08/09/13 | 解决所有权、准入、Ref、退出等前置；原计划安全任务共用实现 |
| Q3：信任与版本边界 | EX-10/11/12/14/16/17/18 | 明确宿主、原生、分布式及旧版本的权限和生命周期 |
| Q4：功能与性能深化 | EX-19~28 依赖就绪的子项 | 先正确再测量；语言设计可提前写规范，真正的优化依赖所有权/效果与基线 |
| Q5：综合验收 | EX-30 | 仅当发布范围已满足全部门禁才关闭 |

遇到依赖尚不满足的工作单时，选择同阶段其他已就绪任务；不因某项 Windows/Linux 测试环境缺失阻塞全部静态审计。没有证据的性能重构留在 OPEN 或 BLOCKED，不能自动变成“完成”。

### 7.4 跨专项接口冲突处理规则

| 交叉问题 | 唯一主实现与决策方式 |
| --- | --- |
| 所有权、Arena、RC Elision 与借用语法 | EX-06 的 Typed MIR 证明是共同基础；LC 定义语义，MEM 负责分配和回收，RV 只消费统一运行时契约 |
| 热更新准入与代码/Schema 缓存 | EX-07 负责准入及迁移阶段，EX-16 负责版本引用和退休；EX-27 不可建立第二套并行发布协议 |
| ActorRef、类型化 Ref、协议与 RPC | EX-08/17 负责生命周期/远程交付；LC-13/15/21 负责表面语法与类型，必须沿用统一 ID/credit/取消语义 |
| IOData、Binary、网络缓冲及关闭 | EX-18 负责 completion/owner，LC-12 负责类型和接口，MEM-05/13 负责安全移动或复用，不复制一套 I/O 驱动 |
| 标准库性能与推导式优化 | EX-24 负责优化证明，EX-25 负责算法/API/基准；无法证明的 fusion 不应替换可观察语义 |
| 运行时统计与开发工具 | MEM-16、RV-15、EX-28 使用同一统计口径；区分逻辑内存、实际分配、缓存与 RSS，避免重复统计共享对象 |
| 测试框架与持续验收 | EX-29 提供公共测试工具和证据格式；RV-16、LC-30、MEM-18 汇入 EX-30，不重复判定同一个提交 |

### 7.5 每次交付的操作规程

以下为建议的执行流程，不是本轮已经执行的命令。执行者可以在具备授权的本地工作区使用 Git 与 Cargo；如果只拥有网页连接器，则先进行静态审计，交由具有实际环境的一方验证。无需为了执行本计划恢复已删除的 Issue。

```sh
git status --short --branch
git rev-parse HEAD
git branch --show-current
git diff --stat f2908bb8479b8610dd7dc70724324d2b767bc140..HEAD
cargo metadata --locked --format-version 1
rustc -Vv
cargo -V
```

确认分支、HEAD、工具链与工作树；仅在具备正确权限且不会覆盖未提交变更时进入开发。若基准提交在当前工作区不可用，先获取授权分支历史再比较，不能假设旧行号仍有效。不要自动执行强制切换、重置或删除分支。

1. 从 EX 队列选择已满足前置的工作单，核查关联 AUD 与 RV/LC/MEM 是否已有改动、回归和待验收 SHA。
2. 按实际调用路径验证证据，保存最小复现、逻辑不变量或不成立证明；优先修复可独立验证的问题，避免大规模无关重构。
3. 编写或更新回归，运行适用的 `cargo test -p <crate> --locked <filter>` 或真实存在的集成命令；需要跨平台/工具链时标明尚未覆盖项。`<crate>` 和 `<filter>` 是占位符，不可直接复制为实际包名。
4. 核查资源上限、取消/失败路径、热更新/兼容性、输出及有效业务结果。优化任务额外保存 A/B 原始数据，基准受环境阻塞时仅记录优化候选。
5. 提交前核对最新 HEAD 与工作树，保留别人的修改，使用非强制更新。更新唯一台账，记录源码 diff、完整 SHA、实际通过与未运行测试。
6. 达到本项关闭标准后选择下一项。未经验证的已提交代码标 COMMITTED，不标 VALIDATED；审计尚未发现问题不代表已证明安全。若需要新增外部权限、付费 CI、数据恢复产品范围或不兼容语法变更，应由用户决定。

## 8. 全仓审计与测试实施方法

### 8.1 按文件完成审计的门禁

1. 固定 HEAD 并导出目录、Cargo metadata/feature 依赖、实际 CLI 入口。
2. 对每个 Rust 文件登记：路径、模块、生产/兼容/测试用途、检查者、重点函数、依赖、风险、状态与证据。标准库逐函数登记同样信息。
3. 先检查边界函数（不可信输入、unsafe、锁、析构、spawn、ffi、I/O、decode、compile、publish），再检查普通实现和测试；搜索只是导航，不代替控制流分析。
4. 每个发现先做最小复现或严格源码证明；先对照最新 HEAD，已修复则登记测试，不重复提交。
5. 优先排查 `unsafe` 的不变量、`unwrap/expect` 在外部输入下的可达性、整数和容量运算、锁下回调/析构、递归、未封顶队列、未配对 permit；这些写法本身不自动是 bug。
6. 分层审计公共契约与跨模块交互，不能只对每个 crate 独立检查：Actor→Scheduler→Mailbox→Wait→I/O→CodeImage；source→parser→HIR→MIR→JIT/AOT；package→verify→cache→loader→release；remote→auth→credit→dispatch→reply。
7. 每批改动编译并跑相应定向回归（若用户暂缓全面测试则明确未验证，不标 done）；提交前校验 HEAD；不得将多个无关改动塞进一次性能测量。
8. 收口时所有文件有可复核的审计状态，所有阻塞缺陷有回归证据；未审、未运行、风险接受必须分别标记。当前文档只完成入口矩阵与重点发现，并不满足逐文件关闭条件。

### 8.2 建议测试层级

| 层级 | 测试内容 | 验收证据 |
| --- | --- | --- |
| T0 | lexer/parser/typecheck/ownership/MIR verifier 单元与负例 | 源码、错误代码、准确位置 |
| T1 | 语法、数值、集合、闭包、异步的差分 | VM/Shell/JIT/AOT 对适用样例同值同错误/副作用 |
| T2 | 状态机/并发交错 | schedule token、close/exit/timeout、发布/领取、锁顺序 |
| T3 | Native ABI、FFI、指针与分配 | C/Rust fixture、进程隔离、Miri/ASan/TSan 等按可用平台验证 |
| T4 | 解析与安全 fuzz | 包、wire/schema、HTTP/WS、codec、lexer/parser、非法 IR、限额 |
| T5 | OS I/O/网络 | epoll、IOCP、mio、TLS、h2/h3、DNS、TCP/WS，真实 socket 行为 |
| T6 | 分布式和热更 | 多节点、混合版本、断线、权限、迟到回复、旧版本 pin |
| T7 | 性能基准 | 同机至少 5 次、交替顺序、正确结果、原始数据 |
| T8 | 长稳与发布 | 数小时及过夜负载、重复热更、缓存回收、干净安装/卸载 |

Miri/ASan/TSan/Loom 等有各自覆盖边界，不保证可以直接运行 JIT 或 OS FFI。先用它们验证可建模的 Rust 组件，再配真实集成测试。不要为了通过工具测试把生产 unsafe 路径全部换成不同实现。

### 8.3 当前 CI 的使用原则

现有 `runtime-s0.yml` 与 `actor-runtime-perf-smoke.yml` 是基础。补 Linux native parity、分层小任务、strict lint、可追溯 artifact、失败日志、适用 feature matrix；保持所有实际断言，不以降低测试覆盖减少磁盘占用。依据 Cargo.lock 固定版本，工具链与目标版本也应记录。自托管 runner/增加预算需用户明确授权，私有源码不得传到未经授权的外部服务。

可用现有已读取工作流命令作为起点（不是本轮已执行的命令）：

```sh
cargo build --locked -p ucell-value-audit
cargo test --workspace --all-features --locked --no-fail-fast -- --test-threads=1
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
```

再针对当前仓库实际存在的 native Windows/Linux scripts 分别运行。并发专项应另行并行和随机交错，不认为 `--test-threads=1` 已经验证并发安全。清理前核对各测试是否覆盖真实生产入口。

### 8.4 性能与内存统一测量规范

| 类别 | 最低测量内容 |
| --- | --- |
| Actor | spawn/stop、idle RSS、send、request/receive、tag/Ref、不同 payload、跨 worker |
| 调度 | worker 扩展、run queue、steal、park/wakeup、短长任务混合与 P99/P999 |
| 内存 | live objects、分配次数/字节、峰值、allocator reserved、池保留、pending reclaim、RSS |
| 编译器 | check/compile/JIT 首次与暖运行、IR 数量、code size、优化时间、增量缓存命中真实收益 |
| 标准库 | 集合尺寸阶梯、正/逆/随机、拥有型数据、算法复杂度、错误/边界一致性 |
| 网络 | 小请求、大请求、长连接、多路、TLS、跨进程/跨机器、拥塞及限额 |
| 热更新 | 准入停顿、drain 时间、峰值内存、旧 code/schema 生命周期、版本混合期间有效请求 |

使用同一机器、系统、编译配置、worker/连接数、payload、预算及业务验证；A/B 至少五次重复，报告中位数和范围、尾延迟、CPU 和内存；尽量交替运行控制温度和背景负载。性能改动必须保持实际有效工作量，不修改计时边界、资源限制、语义或测试强度来获得收益。不预先承诺相对 Erlang 的固定倍数。


### 8.5 不可遗漏的跨子系统组合测试

单模块测试全部通过也不代表系统级契约成立。以下为应补充的组合用例，均以测试环境构造可控事件；已有用例优先复用、扩展断言。矩阵必须记录实际 SHA、配置、预期线性化点、可观察副作用和资源余额。

| 编号 | 组合路径 | 核心断言 | 主工作单 |
| --- | --- | --- | --- |
| X-01 | Actor send + mailbox publish + close + hot upgrade | 已准入消息的处置符合契约；不跨越错误发布边界，不丢唤醒、不双执行 | EX-07/09 |
| X-02 | request + timeout + late completion + cancel + owner exit | timeout 与取消的语义分别明确；回复不投递至失效 owner；额度归还一次 | EX-08 |
| X-03 | 正常 Handler 与 parked Control + I/O completion + upgrade | 未迁移帧保留正确版本；drain 不自锁，不重放已经完成的 I/O | EX-07/18/27 |
| X-04 | Arena/Owned/Frozen + await + Actor state + message transfer | 无悬空借用、逃逸失效或重复析构；资源所有权归属一致 | EX-06/13/23 |
| X-05 | FFI/NIF + native buffer resize + panic/error + code unload | 未提交计算可安全重试，外部效果不重复；匹配 allocator 与 pin 保留 | EX-11/12/16 |
| X-06 | package verify + staging + dependency validation + load + publish | 错误制品或未授权依赖不会执行；发布失败不破坏当前版本和 floor | EX-04/05/11/15 |
| X-07 | 两节点握手 + 流控 + session replacement + 迟到回复 | 节点身份/版本/credit 正确；旧会话与新会话相互隔离，背压有界 | EX-14/17 |
| X-08 | 多节点滚动升级 + 旧消息/旧 Schema + 监视与重连 | 版本匹配正确；未知版本显式失败；没有自动重做已提交业务 | EX-16/17/27 |
| X-09 | 推导式 + 所有权 + `?` + I/O 挂起 + 优化 | discard/fusion 不改变副作用、错误顺序或恢复进度；无无用结果容器 | EX-06/24 |
| X-10 | HTTP/WS/h2/h3 + 慢端 + 取消/关闭 + owner exit | 帧/流/连接额度有界，关闭后回收实际资源；短请求不被无限拖延 | EX-18/19/25 |
| X-11 | 大对象/表/邮箱退出 + 后台回收 + 低内存 + 热更 | 逻辑退役与实际释放分开计量；在途资源不提前归还；旧代码不提前卸载 | EX-13/16/23 |
| X-12 | Shell/VM/JIT/AOT + 同一语法/API + 模块缓存 | 支持入口语义一致；不支持入口显式拒绝；缓存不得掩盖新的错误 | EX-03/15/24/29 |
| X-13 | Supervisor + child 重启 + 名称注册 + monitor/link | 子实例代次正确；旧引用不会误投新实例；退出通知及资源清理符合策略 | EX-09/17 |
| X-14 | 并发编译/包输出 + 依赖更新 + 同名模块 | 锁文件与产物一致，不静默读取脏 cache；失败不会发布部分制品 | EX-15 |
| X-15 | Observer/统计 + 大规模 Actor + 热更新/压力 | 观测有界、只读权限、不持全局业务锁；统计可解释且未泄露私有数据 | EX-28/30 |

### 8.6 结果验收不得混淆的三个边界

- **逻辑契约与物理执行成本**：优化前后同一业务输入应得到相同结果和规定的错误/副作用。是否允许消除不产生可观察结果的临时内存额度、fuel 计量差异，必须先在 EX-03 明确规则，不能为跑分静默修改配额。记录旧行为、规范及迁移。
- **正常关闭与故障安全**：超时、取消、Actor 退出不等于撤销已经提交的远程业务或外部 I/O；已提交副作用按契约报告。完成事件及资源回收仍必须正确。不要求新增完整业务灾难恢复系统。
- **受管执行与受信 Native**：受管逻辑预算不是 OS 安全隔离。可信 NIF 可使用原生能力；若产品需要运行不可信 native，必须有独立进程及 OS 权限/资源限制，不能将签名、Rust 或燃料检查当作强隔离。

## 9. 最终交付与生产发布门禁

| 门禁 | 要求 |
| --- | --- |
| G1 审计覆盖 | 56 crate、446 Rust 文件、53 标准库模块（按执行时实际 HEAD 更新）均有完整记录；发布范围内无未审项，N/A/范围外项有可核查依据 |
| G2 正确性 | 支持范围内所有编译/运行测试通过；不支持项有明确诊断，无 silent wrong code |
| G3 内存 | ownership/RC/arena/allocator/cleanup 安全，关闭/取消/热更不泄漏；配额有界 |
| G4 并发 | 受控交错和压力通过，不丢唤醒、不重复执行、不破坏消息顺序 |
| G5 安全 | trust boundary、认证/权限、Native 加载、包解析、文件约束、资源预算清晰并测试 |
| G6 热更新 | 旧帧 pin、状态迁移、原子发布、失败处理、schema 生命周期与跨节点兼容有证据 |
| G7 工程 | locked/offline 构建策略、产物规范、跨平台运行、错误诊断和版本清晰 |
| G8 性能 | 同机基线和优化报告，明确目标负载下吞吐、延迟、内存、CPU 的实际变化 |
| G9 生产长稳 | 百万 Actor 和真实网络/业务混合负载的长稳、冷却回收、多轮热更，无未解释增长 |

**当前结论：尚无证据证明通过上述全仓发布门禁。** 本次文档整理未运行测试，也没有重新查询当前 CI；前轮固定 SHA 的失败状态缺少完整日志，不能断言具体失败原因。不能签发“生产级无缺陷”“全源码审核通过”或“性能领先”的结论。

## 10. 开发执行记录模板

建议在仓库工程记录中维护一份统一台账（实际是否写入由用户授权），原计划的 RV/LC/MEM 编号保持不变。可将以下两种模板直接作为审计工作记录。

```text
任务 ID / 主工作单 EX / 来源 AUD / RV / LC / MEM：
负责人 / 分支：
审查 SHA / 最新 HEAD：
状态：OPEN | VERIFIED | FIXING | COMMITTED | VALIDATED | BLOCKED | N/A
源码位置 / 可复现输入：
问题类型：D / R / O / T
实际原因 / 语义影响：
修复方案 / 兼容性取舍 / 前置任务：
提交完整 SHA：
实际运行测试（OS/CPU/编译器/配置/命令/数量/失败/忽略）：
性能 A/B 原始结果及统计：
未验证内容 / 阻塞：
下一项 / 验收条件：
```

- VERIFIED 只代表缺陷或风险已得到适当证据，不能直接视为已修复。
- COMMITTED 只代表提交已产生，不代表验证通过；VALIDATED 需要对应实际 SHA 的证据。
- BLOCKED 必须标原因、影响范围和恢复条件。
- 审核先前任务需检查新 HEAD 和已有回执/commit；无新结果不重复写 Issue 或提交。

### 10.1 文件级审计台账模板

```text
路径 / crate 或标准库模块：
固定审查 SHA / 当前验证 SHA：
入口可达性：PRODUCTION | COMPAT | EXPERIMENTAL | TEST | UNKNOWN
审查深度：INVENTORY | ENTRY | TARGETED | FULL_FILE | CROSS_COMPONENT
审查重点：正确性 / 性能 / 安全 / 并发 / 内存 / ABI / 兼容 / 测试 / 文档
公开入口、unsafe、锁、资源所有者、状态提交点：
覆盖的 feature / OS / 后端：
发现 ID / 源码链接 / 回归测试：
尚未审查内容与理由：
结论：待审 | 已审无发现 | 有发现待处置 | 已修复待验 | 已验收 | N/A
```

“已审无发现”仅表示在所声明范围内未发现问题，不能代替完整正确性证明；同文件发生影响安全边界的修改时重新打开对应审计条目。文件数量、crate 数量、标准库数量、功能支持情况均以执行时 HEAD 重算。

### 10.2 发布与性能证据归档

建议每个实际验收提交归档一份机器可读 manifest 和原始日志。至少包含 SHA、分支、工具链、target/features、操作系统、CPU、内存、运行命令、测试成功/失败/忽略/未执行数量、基准输入及结果校验、分配/延迟/吞吐原始数据、已知限制。不得把不同 SHA 的通过数拼接成一份最新全仓结果。记录文件可由用户或授权开发流程放入工程记录，不需要额外外部服务。

## 11. 最终结论

UCell 接下来的任务不应只是把三份专项计划堆上去。先把语言、编译器、Actor VM、无 GC 内存管理、系统 I/O、分布式、ABI、发布、包管理、标准库和工具链放进同一个工程契约体系，才能防止各个局部优化相互破坏。

前轮审计完成全仓目录及 56 个 crate 入口普查，并进行了多个高风险路径定向审查。本版将用户提供的总结和既有审计底稿统一为可执行总纲：32 条发现索引、16 个专项执行包、30 张执行工作单、56 个 crate 与 53 个标准库模块覆盖矩阵，以及 15 类跨子系统组合测试。其余未审文件必须按 EX-02 深入核查，所有发现依据实际 HEAD 复核后再修复。

本文件是阶段性审计报告和后续执行计划，并非全仓逐行审计或生产级验收证明。本次仅在本地生成修订版 Markdown，未重新拉取仓库、未编译运行、未修改 GitHub 仓库、CI 配置、Issue 或之前三份文档。
