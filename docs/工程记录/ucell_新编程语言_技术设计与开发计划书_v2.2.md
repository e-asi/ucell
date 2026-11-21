# ucell：原生高并发、容错、单文件发布与安全热更新编程语言——技术设计与开发计划书

> **F5 最低闭环（2026-11-17）**：部署预检查、前后端节点诊断、本地控制与排空、发现撤销及资源释放已接通；受管/原生固定服务的连接/登记恢复和正常/超时停机通过。[证据/边界](1.0收口-F5-部署与节点排错-2026-11-17.md)。冻结范围不变，下一阶段为 F6 集中验收，性能/全量/Linux/跨机验证仍按安排后置，完整 1.0 未宣称验收完成。

> **F5 进展（2026-11-17）**：已补业务 print 实时转出与失败回合定位：有界事件队列、稳定回合 ID、清理前同步/隐式挂起栈、MIR/checkpoint 位置及实际执行版本；不重复扣输出额度，不滞留代码模块。[证据与边界](1.0收口-F5-实时日志与失败回合-2026-11-17.md)。受管/原生服务故障与签名升级组合通过定向检查。冻结范围不变，F5 部署/节点排错复核与 F6 验收继续推进，完整 1.0 未完成。

> **F4/F5 进展（2026-11-17）**：原生节点、同源码 HTTP 远程 Records、有限远程预算/取消/monitor/重连，以及原生签名导出目录切换已接通；F5 首批实时等待栈、资源与代码版本诊断通过受管/原生与更新组合。[F4 证据](1.0收口-F4-原生节点集成-2026-11-17.md)、[F5 证据与剩余项](1.0收口-F5-实时服务诊断-2026-11-17.md)。按冻结清单继续补持续应用日志和失败回合定位，不扩展语法/发布平台；F6 验收仍后置，完整 1.0 未完成。

> **F3 本地更新（2026-11-17）**：同一 HTTP 服务的签名业务/状态在线更新与本地原生常驻 :upgrade 已接通；相同无状态控制计划保留等待并重绑原生模块，变动控制计划需排空重启。[证据/边界](1.0收口-F3-本地HTTP与原生在线更新-2026-11-17.md)。没有扩展语法、发布平台或 HTTP 管理协议；下一主线 F4 原生节点，F5/F6 仍待，完整 1.0 未完成。

> **F2 组合收口（2026-11-17）**：监督上下文/初始化私有预算、退出 I/O 确认、请求级监督清理、终态票据回收与固定 HTTP Worker 故障恢复已补。[证据与限制](1.0收口-F2-监督重启与升级资源-2026-11-17.md)。后续推进 F3 的长驻 HTTP 与原生常驻更新，不再扩语法；局部可排空组切换不能替代整服务在线升级。完整 1.0 未完成，集中验收仍后置。

> **F2 进展（2026-11-17）**：冻结范围内已补服务控制/独立请求预算、排队期限及同组子调用/socket/Ref/Shared 根清理；同一 HTTP 服务受管/原生 TCP/TLS 和超过 30 秒空闲接入通过有限验证。[实现与剩余缺口](1.0收口-F2-服务预算与生命周期-2026-11-17.md)。监督/重启/升级组合、持续日志、原生热更新和节点后端仍待补。下文 F2 整体预算阻塞以本批状态为准，其余冻结范围不变，完整 1.0 未完成。

> **1.0 范围冻结（2026-11-16）**：后续执行以 [F1–F6 固定收口清单](../release/1.0范围冻结.md) 为准。停止语法扩展，围绕同一 HTTP/JSON 记录服务补生命周期、更新、分布式和排错缺口。原型/单项检查不替代服务交付，dyn/GAT/原生 Shell 等旧待办后置。本批 F1 的期限、分帧、正文停机和记录状态已通过局部验证；F2 请求预算隔离、F3 原生常驻更新、F4 原生节点组合仍为阻塞项。完整 1.0 未完成；性能基准/全量/Linux 集中验收按既定安排后置。

> **版本**：v2.2（第四轮修订，2026-10-29）  
> **v2.2 变更**：语言与后缀定名 **ucell** / `.cer`（`ucellc` 编译器、`ucell.toml` 清单、`ucell-*` crate）；容器保持语言中立的 `.arb`；签名域去掉语言前缀改为 `ARB-v1-*`。命名沿革与 `.cer` 的冲突缓解措施见 `docs/NAMING.md` 与 **§25**。  
> **v2.1 变更（已并入正文）**：① 新增实施次序（Runtime 优先，§0.2.1）；② 挂起期可用性、旧版回收上限、迁移 deadline、`kill` 语义等 P0 缺口补齐为正式条款；③ 排期改为阶段门禁口径。  
> **状态**：统一技术开发基线；**不是**已发布语言或正式冻结的二进制标准  
> **目标平台**：Windows x86-64、Linux x86-64，后续 Linux AArch64  
> **核心路线**：静态类型 Actor 语言 → 共享 HIR/Typed MIR → LLVM AOT 或动态执行 → Rust Runtime；原生发布采用单文件 `.arb` → 版本化原生代码装载 → Actor 静默点状态迁移。动态执行列入 1.0，见 §15.3.1（2026-11-12 新增计划及首批源码，尚未运行验收）。
> **适用场景**：游戏/SLG 长连接、HTTP/WS 网关、即时通信、可热升级服务和分布式 Actor 应用  
> **阅读顺序**：0 决策摘要 → 4/5 语言与编译器 → 6/7/8/9 Runtime → 10/11 单文件与热更新 → 12～17 运维/质量 → 18/19 开发排程与任务 → 23 资料。

**文档约束**：文内“示例”和“草案”代表拟议 API 或实现方向，不代表已有产品。带有 **必须/禁止** 的规则是当前架构候选的不变量；字节级格式、ABI 和语法仍必须由 RFC + golden tests 冻结。二轮审核内容已并入所属章节，不再使用“后续章节覆盖前文”的含糊优先级。

---

## 0. 决策摘要（Executive Decision）

### 0.1 一句话方案

开发一门**以 Actor 为语言级原语**的静态类型语言，编译成原生机器码，运行于跨平台轻量 Actor Runtime；构建时将**整个应用的代码、类型/状态元数据、资源和升级脚本封装成一个 `.arb` 文件**。运行期间装载新版本文件，预验证并准备新代码；新 Actor 使用新版本，现存 Actor 在**消息边界等安全点**原子迁移状态与版本；旧代码经引用/纪元确认无引用后回收。

### 0.2 推荐技术选型（初始 ADR）

| 子系统 | 首选方案 | 暂不采用 / 后续可选 | 核心原因 |
|---|---|---|---|
| 语言范式 | 强静态类型、类型推导、代数数据类型、模式匹配、Actor、显式效果 | 完全动态类型 | 明确内存布局、可优化、利于跨版本兼容检查 |
| 并发 | M:N 工作窃取调度；Actor 同时最多一个消息处理器 | 每 Actor 一个 OS 线程 | 大量连接/业务 Actor 的可扩展性 |
| 执行模型 | **栈无关（stackless）可挂起 Actor handler** + 编译器状态机；CPU 让出必须降级成显式续体/状态机，非单纯轮询预算 | 第一版即做可迁移独立原生栈 | 降低保存栈、迁移、GC 与热更新复杂度 |
| 内存 M0 | 线性/仿射所有权 + 局部借用 + 共享只读引用计数 + 临时 Arena | 一开始实现完整移动式 GC | 先保证跨 Actor 内存安全和稳定原生 ABI |
| 内存 M1 | 可选 Actor 局部追踪 GC（研究性） | 全进程 Stop-the-world GC | 更好支持动态对象，保留局部故障隔离 |
| 编译器 | 前端自研 + HIR/MIR + LLVM AOT | 自写机器码后端 | 缩短开发周期，便于 x86-64 / AArch64 |
| 1.0 动态执行（新增计划） | 同一前端与 Typed MIR 的解释执行后端，run/eval/stdin/Shell | JIT 与热点优化后续可选 | AI 一次提交源码取得结果，动态模式无需外部 clang；保留静态类型/所有权规则 |
| Runtime 实现 | Rust 为主，限定 `unsafe` 边界 | 全 C++ 或所有组件都用新语言自举 | 安全、工具链和跨平台生态 |
| Windows I/O | IOCP / Overlapped Socket | 将 socket 直接映射为线程 | 大量连接的完成式事件机制 |
| Linux I/O | epoll 基线；io_uring 条件启用 | 强制只支持 io_uring | 内核/部署环境差异与兼容性 |
| 应用交付 | 单个 `.arb` 容器文件 | 一个巨大的不可分割机器码镜像 | 单文件发布、内部仍可增量重用 |
| 初版代码加载 | `.arb` 内含按平台构建的版本化 `.dll` / `.so`，安全落盘缓存后系统加载 | 第一阶段自行实现完整 PE/ELF 内存装载器 | 尽快验证真正的热更新语义 |
| 后续代码加载 | 独立目标对象/模块 + LLVM ORC/JITLink 或受控原生装载器 | 直接随意改写运行中机器码 | 支持细粒度重用、重定位、可控卸载 |
| 热更新 | 代码版本快照 + Actor 边界升级 + 状态迁移 + Epoch 回收 | 随时替换任意执行栈/地址 | 正确性、性能与可审计性平衡 |
| 分布式 | Actor ID / Location / Generation + 可选目录共识 | 假设透明网络和 exactly-once | 诚实表达网络故障与一致性 |
| 配置/赛季 | 版本化配置 + 功能能力集 + 数据/schema 兼容性 | 每个赛季长期维护独立分支 | 适用于 SLG 多赛季并行运行 |

### 0.2.1 实施次序与产品边界（ADR-013，v2.1 新增）

**结论：Runtime、装载器与升级语义是产品主线，语言编译器是体验层。** 本方案的全部差异化能力——单文件交付、版本化 CodeImage、静默点状态迁移、旧代码生命周期管理——都落在 Runtime/Loader 一侧；新语言带来的是开发体验与 ABI 可控性，而不是任何新的系统能力。因此不允许“编译器进度”成为热更新语义的验收前提。

| 阶段 | 内容 | 依赖新语言 | 目的 |
|---|---|---|---|
| **S0 Runtime Spike** | Rust 实现 Actor/Scheduler/Bounded MPSC + 版本化 `.so/.dll` 装载 + canonical 状态迁移；业务逻辑直接用 Rust 写 | 否 | 4～6 周内证明“活 Actor 在线迁移、长连接不断、无 UAF” |
| **S1 Host ABI 与包格式** | `runtime_abi_v1`、`.arb` 容器与签名、`ucell-schema` | 部分 | 让编译器成为可替换前端 |
| **S2 最小语言前端** | 无 borrow checker、无泛型、无闭包逃逸的 Actor 子集（§21 R-06） | 是 | 提供业务侧开发体验 |
| **S3 语言完整化** | 所有权/效果/泛型/LSP/调试体验 | 是 | 长期演进，不设日历承诺 |

**推论（必须接受）**：

1. `ucellc` 的交付节奏与 Runtime 验收解耦；S0 未通过时**不得**用“语言写得更完整”作为替代证据。
2. 若 S0 失败，说明问题在系统语义（旧代码生命周期、状态迁移、可回收性）而不在语法，正确动作是缩小范围或回退到 §21.1 的 Runtime 化路线。
3. `runtime_abi_v1`、`.arb` 容器、Schema 规范必须由 S1 独立冻结，不能依赖编译器内部实现细节。

### 0.3 需要始终成立的九项系统不变量

1. **同一个 Actor 的可变业务状态**在任意时刻只能由一个逻辑 handler 独占访问；任何 `await` 均不得隐式引入并发重入。挂起 handler 未完成时不得直接迁移其帧布局；详见第 5.6、6.8 章。
2. 一个已投递并得到成功确认的本地消息，其归属和顺序必须有明确语义；过载不允许无边界内存增长。
3. **代码版本引用必须覆盖“取得入口地址 → 最后一次可能执行旧代码”全程**，包括旧版 continuation、drop glue、闭包、回调、timer、资源析构等；不能刚切换地址就卸载旧 DLL/SO。
4. Actor 状态迁移要么提交完整的新状态及版本，要么继续使用旧状态；不能出现混合布局。
5. 同一个 `.arb` 构建产物必须可验证、可重现；运行时禁止把未验证的包内容当成可信代码。
6. 操作系统 I/O 请求使用的缓冲区和句柄在完成/取消被确认前，不能被释放或移动。
7. 跨节点消息默认**不承诺 exactly-once**；重试、幂等、持久化必须显式约定。
8. 单文件是**交付原子性**而不是“所有 Actor 在同一纳秒完成升级”；全局强一致升级需要额外协议。
9. **静默不等于不可用**（v2.1 新增）：Actor 因 `await` 挂起时，不得因此丧失全部业务处理能力、不得使邮箱无界增长、不得被无限期钉在旧版本，也不得无法被监督者收敛。该语义必须在 M1 门禁前冻结（§6.11、§6.8.1、§6.6）。

### 0.4 成功与失败的判定

技术原型成功必须同时满足：能编译运行指定语法；可多核调度 Actor；监控与监督树有效；TCP 长连接可运行；加载新 `.arb` 不重启 Runtime 并保持连接；状态兼容性校验与回退路径可测；升级、调用和卸载不存在已知 UAF/悬空代码指针；有重复可运行的 benchmark。仅运行 Hello World / 单次函数指针替换，不算热更新系统成功。

---

### 0.5 最终决策表：哪些冻结、哪些需要实验

| 决策号 | 结论 | 状态 | 更改条件 |
|---|---|---|---|
| ADR-001 | 项目发布物为单个 `.arb`；Runtime 保持独立，后期提供嵌入式单文件 launcher | 已选定 | 对产品部署有实际需求时 |
| ADR-002 | 静态强类型、默认不可变、Actor 状态独占；`await` 不重入 | 已选定 | 新增显式重入模式必须单独 RFC |
| ADR-003 | 原生 AOT + LLVM；跨版本边界通过稳定 Host ABI | 已选定 | LLVM 后端基准明显不满足需求 |
| ADR-004 | M0 内存使用 move/borrow + Arena + 不可变共享数据；不引入移动 GC | 已选定 | M1/M2 客观 benchmark 与 root-map 证明 |
| ADR-005 | CPU 让出只对经编译器 lowering 的 `may_suspend` 调用链保证 | 已选定 | Stackful POC 的性能/安全证据 |
| ADR-006 | 以 Actor 消息处理结束为**升级静默点**；等待中 Future 不自动迁移 | 已选定 | 另立 continuation 跨版本迁移 RFC |
| ADR-007 | V1 生成状态快照、V2 构造新状态，提交前保留 V1；不互相解引用裸状态指针 | 已选定 | 经验证的稳定布局快速路径可作为优化 |
| ADR-008 | Windows IOCP；Linux epoll 为基线，io_uring 可选且可回退 | 已选定 | 以实际安全/性能验收变更 |
| ADR-009 | 单个平台一个 ARB、版本化 `.dll/.so`、严格签名与缓存校验 | 已选定 | 模块化装载器成熟后再细粒度增量映射 |
| ADR-010 | 多版本 CodeImage 共存，无法证明安全则不卸载；绝不强制 UAF | 已选定 | 不能由性能理由覆盖 |
| ADR-011 | 单节点 MVP；分布式与持久 Actor 单独 Gate，不承诺 exactly-once | 已选定 | 语义演进需新增明确协议 |
| ADR-012 | 原生 FFI 和不可信插件默认不享受 Actor 级崩溃隔离承诺 | 已选定 | 通过沙箱/独立进程提升隔离 |
| ADR-013 | **实施次序**：Runtime/Loader/Upgrade 为 P0 主线，语言为体验层；S0 用 Rust 直写业务验证热更新（§0.2.1） | 已选定 | 任何“语言先行”提案须新 ADR 覆盖 |
| ADR-014 | **挂起期可用性**必须在 M1 门禁前冻结：候选方案为“受限并发派发 + 字段级借用限制”（§6.11）；v0.1 临时按排队语义实现并显式标注缺口 | 待证据 | 原型数据支持后升级为已选定 |
| ADR-015 | **命名与后缀**：语言 ucell；源码 `.cer`；应用包 `.arb`（Application Release Bundle，语言中立）；编译器 `ucellc`；清单 `ucell.toml` | 已选定 | 商标/注册表/扩展名检索冲突则整体重命名 |
| ADR-016 | **容器定位**：`.arb` 是交付机制而非核心创新；字节级规范延后至 Loader 语义稳定后冻结（§10.1） | 已选定 | 无 |
| ADR-017 | **回收上限**：稳态最多 2 个 release 共存，第 3 个仅限 canary 窗口；跨独立 CodeImage 的共享内存 `Shared<T>` ABI 限制 POD（§4.6、§11.7）；2026-11-16 本地 cell 接口按 §4.6 实现范围更新 | 已选定 | 回收能力经实测证明可放宽 |
| ADR-018 | **终止语义**：`Exit(killed)` 为协作式，不能中断不让出的代码；兜底手段是 Worker 隔离与进程重启（§6.6、§6.10） | 已选定 | 内核级抢占或 fiber 落地 |
| ADR-019 | **迁移时限**：迁移必须有 deadline 与强制策略；“永不卸载”只允许作为有上限的降级，不允许无限积累驻留版本（§6.8.1、§11.7） | 已选定 | 无 |
| ADR-020 | **生态来源**：能力层（TLS/HTTP/DB/编解码/加密）优先 Rust 实现 + 稳定 ABI 桥接（S-A），仅核心语义库用 ucell 自写（§13.5） | 已选定 | 自举成熟后逐项下沉 |
| ADR-021 | **排障为 P0**：逻辑 continuation 栈重建、崩溃归因、升级滞留原因必须作为 M2 交付物与门禁项（§15.3、§16.5 G9） | 已选定 | 无 |

**“最终版”的含义**：本文是已完成三轮架构评审的**开发设计基线**，不是标准化后永不修订的语言规范，也不是已通过运行测试的技术实现。真正的 API/二进制规范，以仓库内对应 RFC 的可执行测试为冻结条件。

### 0.6 术语规范

- **Application Release**：一个不可变发布快照，具有 `ReleaseId`、配置资源及兼容声明。
- **CodeImage**：OS 加载器映射的一个原生代码镜像及其 unwind/TLS/构造器等附属生命周期。
- **ActorGeneration**：Actor ID 重用时用于防 ABA 的实例代数；不同于代码版本号。
- **Upgrade Boundary / Quiescent**：Actor 没有运行/挂起的 handler，准备派发下条消息之前的升级边界。
- **Yield Boundary**：编译器可以保存 continuation 并将 CPU 返回 Worker 的调度边界；不等于 Upgrade Boundary。
- **Runtime Handle**：宿主拥有的不可伪造 `{slot, generation}` 句柄，不允许跨进程发送真实指针。
- **Wire Schema**：网络/跨版本消息的编码契约；**State Schema**：持久/迁移状态的编码契约；**Native Layout**：本机执行期内部布局，三者不可混用。
- **Commit Point**：某个操作可观察地不可逆转的线性化点，需逐条 API/事务定义。

## 1. 目标、边界与用户场景

### 1.1 产品目标

- **高并发**：适应 10 万～百万级多数空闲或低活动量 Actor；高活动量吞吐以实测资源为界，不宣称百万个 CPU 密集 Actor 同时运行。
- **低延迟**：网络、Mailbox、Timer 和 Actor 唤醒可测量；提供 p50/p95/p99/p99.9 指标。
- **高性能**：原生无装箱数值、紧凑数据布局、批量收发、低复制 Buffer；对通用 CPU 计算争取接近成熟 AOT 原生语言。
- **弹性故障隔离**：业务 panic/错误优先终止受影响 Actor，并由 Supervisor 恢复；内存破坏、越界 native FFI 和 Runtime bug 不承诺隔离。
- **真正在线升级**：不重启服务进程，不强制断开正常保留的长连接；新老业务代码可共存，多阶段迁移，支持受控回退。
- **单文件项目发布**：编译完整项目为 `.arb`，其内部可按平台和模块索引；支持代码/配置/资源版本化。
- **易用性**：强类型推导、模式匹配、Actor 接口生成、`async/await`、错误传播、测试与性能分析工具。
- **跨平台**：首先 Windows x86-64、Linux x86-64；Linux aarch64 为随后目标；macOS 本地开发支持可延后。

### 1.2 首批应用场景及特殊要求

| 场景 | 最关键需求 | 建议实现 |
|---|---|---|
| SLG 玩家/城池/军团服务 | 长生命周期状态、赛季差异、代码/配置更新 | Actor + 升级迁移 + 能力开关 + 版本快照 |
| HTTP/1.1、HTTP/2、WebSocket 服务器 | 高频短报文、背压、多核 I/O | Reactor/Completion Shards + 协议库 + Buffer 所有权 |
| 即时通讯、群聊 | 会话 Gateway、群成员路由、跨节点消息 | Directory + Topic/Group service + 分片广播 |
| 智能体工作流/调度 | 任务可取消、超时、故障恢复、执行追踪 | Structured Concurrency + Supervisor + Persistent Job |
| 配置/静态资源密集应用 | 升级时保持代码与资源一致 | `.arb` Bundle Snapshot + 资源版本句柄 |

### 1.3 明确的非目标（首版）

- 不能保证所有场景都比 Erlang、Go、Rust 快。
- 不追求一开始就拥有 Erlang/OTP 的全部库、调试器或二十多年稳定性。
- 不支持**任意指令时刻**迁移原生栈帧；升级优先发生在安全点。
- 不将不同主机的调用当成可靠本地函数调用；跨网络必须暴露失败。
- 不直接替换运行中的 `ucell` Runtime 内核本身；核心 Runtime 升级需要滚动重启、热接管或特殊机制。
- 不默认提供通用实时 GC、硬实时延迟保证、完整 C/C++ ABI 跨版本兼容。
- 不把不可信第三方 `.arb` 直接加载到高权限 Runtime；签名校验只能证实来源，不能提供进程内安全隔离。
- **不以“替代 Erlang/Go/Rust 生态”为验收目标**（v2.1 新增）：首版衡量标准是“自有业务能否安全上线并热更新”，不是语言通用性；标准库与工具链按业务缺口逐项补齐，不做全量对齐承诺（§0.2.1、§13.5）。

---

## 2. 现有语言与技术方案对比

### 2.1 总体对比（定性，不能代替基准测试）

| 技术 | 强项 | 局限 / 与目标的差异 | 取舍 |
|---|---|---|---|
| Erlang/OTP (BEAM) | 抢占调度、Actor 隔离、Supervisor、热代码替换、分布式工具 | 原生数据计算、某些高频结构处理成本；模块 current/old 版本上限 | 学习并发/容错语义，但不克隆 BEAM |
| Elixir / Gleam | 在 BEAM 上提升语言体验和类型能力 | 仍依赖 BEAM Runtime 性能模型 | 学习语法、模式匹配与抽象 |
| Rust + Tokio | 高效原生执行、可靠所有权、异步生态 | Actor 与热更新不是语言/Runtime 的统一语义 | Runtime 底座优先 Rust |
| Go | 简明 goroutine、GC、网络库 | 运行时原生热替换不属于标准模型 | 学习工程体验，不采用全局 GC 为唯一方案 |
| Java / JVM | JIT、丰富 GC、动态类加载、优秀工具 | 代码升级受类加载/状态兼容边界约束；进程隔离非默认 | 参考 safepoint、JIT、诊断和版本加载 |
| .NET / C# | 高效 JIT/AOT、async、热重载工具 | 程序级长期运行状态迁移仍需额外设计 | 参考工具链和异步模型 |
| C/C++ + 动态库 | 原生性能、成熟 OS ABI | 手动管理资源，跨版本指针、栈帧安全困难 | 只把动态库当装载手段 |
| Pony / Orleans / Akka | Actor 或分布式 Actor 工程经验 | 热更新与本方案的强单文件原生版本语义不同 | 参考类型/Actor 设计和目录服务 |
| WASM 组件模型 | 沙箱、可移植性、明确模块边界 | Host 绑定、Actor 调度/热更新由外层负责；性能和设备 I/O 取舍 | 未来可作为不可信插件执行层 |

### 2.2 核心争议：全新语言、扩展 Erlang 还是只做 Runtime？

- **改造 Erlang/BEAM**：最易复用 OTP 生态，但要改变 GC、原生栈、类型及全新热更新语义，改动范围极大。
- **为 Rust 建 Actor Framework**：最短时间做出高性能 Actor 原型，但很难让语言编译器严格控制 safepoint、消息 ABI 与可升级函数入口。
- **全新语言 + 新 Runtime（推荐）**：开发成本最高，但可把类型/所有权/消息/升级纳入同一 ABI 协议；采用“先 Runtime 与最小前端，后成熟语言”路线降低风险。

### 2.3 三条原则

1. **语义优先于性能**：先定义 Actor 消息、取消、升级的可观察行为，后优化机器码。
2. **编译期解决类型与布局，运行时解决时间与并发**：避免运行时为每次内部字段访问做通用动态检查。
3. **热更新边界是明确的抽象成本**：编译器不应在可能跨版本的边界非法内联；边界内部则尽可能直接调用。

---

## 3. 总体系统架构与模块边界

```text
                       ucell Source / Project
                                  │
                          ucell compiler
       Lexer → Parser → AST → HIR/type/effects → MIR → LLVM IR
                                  │
             Windows PE/COFF / Linux ELF native objects
                                  │
                         Bundle Builder
                                  │
                        game-server.arb
                                  │
                                  ▼
┌────────────────────────────── ucell Runtime ──────────────────────────────┐
│ Bundle Loader  ── Version Registry ── Upgrade Coordinator ── Reclaimer  │
│      │                │                  │                   │          │
│  Runtime ABI       Actor Class       Migration Engine      Epoch/Refs    │
│      │                │                  │                   │          │
│ Scheduler (N workers) ─── Mailboxes / RPC / Timers ─── Supervision      │
│      │                        │                                         │
│ OS I/O Adapter ── Buffer Manager ── TCP/TLS/HTTP/WS Libraries            │
│      │                        │                                         │
│ Metrics / Tracing / Profiler / Debugger / Crash Reporter                  │
└──────┼────────────────────────┼─────────────────────────────────────────┘
       ▼                        ▼
  IOCP / epoll              Distributed Actor Protocol
  / io_uring                Directory / Membership / TLS
```

### 3.1 项目物理拆分

- `ucellc`：编译器（Lexer/Parser/HIR/MIR/Codegen）。
- `ucell-build`：依赖解析、增量编译、单文件打包、签名、SBOM。
- `ucell-runtime`：Actor、Scheduler、Mailbox、Timer、资源管理。
- `ucell-loader`：`.arb` 容器解析、签名验证、原生镜像加载、版本注册。
- `ucell-upgrade`：Prepare/Activate/Migrate/Commit/Rollback/GC。
- `ucell-net`：Windows/Linux I/O 适配、Buffer、TLS、网络协议库。
- `ucell-dist`：节点协议、Directory、Generation、防旧主写入。
- `ucell-stdlib`：基础类型、集合、时间、网络、文件、日志、序列化、并发。
- `ucell-tools`：CLI、调试、Profiling、Benchmark、LSP、formatter。

### 3.2 稳定边界

**`runtime_abi_v1`** 由固定 C 兼容 ABI（`extern "C"`）或等价稳定调用约定定义。业务代码只通过稳定 Runtime API/句柄操作 Actor、I/O 和分配器。内部 Rust 类型、`Vec`、trait object、编译器私有结构和非 `repr(C)` 枚举不得直接跨 ABI 暴露。

```c
/* 示意 ABI，不是最终头文件 */
typedef struct UcellRuntime UcellRuntime;
typedef struct UcellActor UcellActor;
typedef struct UcellBuffer UcellBuffer;

typedef struct {
    unsigned int abi_version;
    unsigned int struct_size;
    unsigned long long flags;
    void* reserved[4];
} UcellModuleApi;

typedef int (*UcellActorHandler)(
    UcellRuntime* runtime,
    UcellActor* actor,
    const void* message,
    unsigned long long message_len
);
```

所有裸指针在 ABI 层都有明确拥有者、有效期、线程约束与释放函数；异步调用不得依赖栈上临时对象。接口演进使用 `abi_version`、`struct_size`、能力掩码和尾部扩展，不直接以 C++ name mangling 充当跨版本契约。

---

## 4. 语言规范（建议 v0.1）

> 本章示例为**目标语法草案**，不是已经存在的可运行代码。正式实现须在 RFC 中冻结词法、优先级、消息顺序和异常行为。

### 4.1 语法风格与设计取舍

| 维度 | 选型 | 理由 |
|---|---|---|
| 花括号语法 | `fn` / `struct` / `enum` / `actor` / `match` | 对 Rust/Go/TS 开发者较易上手 |
| 默认不可变 | `let`，显式 `var`/`mut` | 并发安全、可优化 |
| 赋值 | `=`，表达式 `if` / `match` | 简单，模式匹配自然 |
| 类型推断 | 局部变量推断、函数公开接口强制标注 | 稳定 ABI 和错误清晰 |
| null | 不提供隐式 null；使用 `Option<T>` | 避免悬空语义 |
| 错误 | `Result<T,E>` + `?`；Actor 退出为系统事件 | 正常错误与异常故障分离 |
| 大整数/浮点 | `i8..i64/u8..u64`、`f32/f64`、可选 `BigInt` | 对性能关键布局透明 |
| 文本 | UTF-8 `String`，`Bytes` 与文本分离 | 规范化网络与数据结构 |
| 泛型 | 单态化优先，开放 trait/interface 需设计 ABI | 性能，防二进制兼容陷阱 |
| 动态值 | `Dynamic` 显式装箱/反射，运行时类型 ID | 兼容配置/JSON，但不牺牲常规路径 |

### 4.2 基础表达式示例

```rust
module game.math;

pub fn add(a: i64, b: i64) -> i64 {
    a + b
}

pub enum LoginResult {
    Ok(PlayerId),
    Banned { until: Timestamp },
    Error(String)
}

pub fn describe(v: LoginResult) -> String {
    match v {
        Ok(id)          => format("player={}", id),
        Banned { until } => format("banned until {}", until),
        Error(reason)   => reason
    }
}
```

**语义要求**：匹配必须穷尽（除非明确 `_`）；默认检查整数溢出并可用显式 wrapping/saturating API；浮点遵循选定的 IEEE 754 约定，默认不允许不透明 fast-math 破坏确定性游戏计算；平台固定字节序序列化，不直接发送内存中的原生 struct。

### 4.3 Actor 为一等类型，状态不直接共享

```rust
pub actor Player(id: PlayerId) {
    state {
        level: u32 = 1,
        gold: i64 = 0,
        inventory: Vec<Item> = []
    }

    on AddGold(amount: i64) -> Result<i64, PlayerError> {
        ensure(amount >= 0, PlayerError.InvalidAmount)?;
        state.gold += amount;
        Ok(state.gold)
    }

    on GetGold -> i64 {
        state.gold
    }

    on LevelUp {
        state.level += 1;
    }
}

pub async fn main() -> Result<(), Error> {
    let player = spawn Player(PlayerId(10001));
    player.send LevelUp?;                      // 有界投递，可能返回满/已关闭
    let gold = player.call AddGold(100).await?;
    print(gold);
    Ok(())
}
```

**最重要的语义决定**：一个 Actor 默认对自己状态的 handler **不重入**；`await` 只挂起当前 Actor handler，不自动让另一条普通状态消息进入同一 Actor，除非使用专门的 `reentrant`、`detach` 或 `spawn_task` API，并通过类型系统限制其访问共享状态。此规则防止 `await` 中途被其他 handler 篡改状态；代价是慢 RPC 会串行阻塞该 Actor 的后续业务消息，且可能造成 A→B→A、自调用及锁定式升级阻塞。必须提供超时、等待链诊断、有限并发的无状态子任务；详见第 6.8 章。

> **v2.1 修订提示（ADR-014）**：本节是全文**唯一的可用性级语义风险**，不是单纯的实现细节。与 Erlang 不同，本设计在挂起期间既不处理其他业务消息、也不释放状态独占权，因此“一次慢下游调用”会同时导致：邮箱堆积直至 `reject`、Actor 被钉在旧版本、监督者无法收敛（§6.6）。此项必须在 M1 门禁前用原型数据决定取舍，候选方案见 **§6.11**；在此之前不得在任何对外材料中宣称“获得 Erlang 级可用性”。

### 4.4 有界消息、请求/回复与取消

```rust
let p = spawn Player(id) with {
    mailbox: bounded(4096),
    overflow: reject,
    priority: normal,
};

let result = p.call AddGold(50)
    .timeout(250.millis())
    .await?;

scope {
    let a = spawn_task service_a.call Query(id);
    let b = spawn_task service_b.call Query(id);
    let pair = await join(a, b)?;
    // 退出 scope 时取消仍活动的子任务并等待清理
}
```

- `send` 只保证本地消息进入已接受队列，不保证已处理；提供 `try_send`、`send_async` 以实现显式背压。
- `call` 生成 RequestId，回复走关联完成槽；超时不会自动保证接收端业务取消。取消是**请求**，需接收端检查安全点或实现幂等操作。
- `scope` 是结构化并发域；退出时优先取消并等待子任务结束，异常必须可观察。

### 4.5 模式接收、Timer 与故障

```rust
receive {
    Message::Ping(ref_id) => sender.reply(ref_id, Pong),
    Message::Stop         => stop(normal),
    after 5.seconds()     => timeout_cleanup()
}

supervisor GameSup {
    strategy: one_for_one;
    restart: { max: 10, within: 60.seconds() };
    children: [PlayerPool, GuildService, NetworkGateway];
}
```

`receive` 在同一 Actor 的消息队列中执行；消息筛选仍遵守规范化顺序语义。对反复扫描旧消息的场景增加编译期 tag 索引和 receive marker 优化，但**不承诺任意模式的 O(1) 查找**。

**v2.1 补充规范（此前未定义，必须冻结）**：

1. **handler 内 `receive` 的作用域**：`receive` 只能消费①由本 handler 建立的 pending completion，或②显式声明在 `select` 集合中的事件；**不得**在 handler 执行中途消费其他发送者排队的业务消息。否则该消息会在 V1 handler 内被处理，与 §4.3 的状态独占语义、§6.8.3 的版本绑定点直接冲突。
2. **跨版本可见性**：若实现允许 `receive` 取业务消息（ADR-014 方案落地后），该消息必须携带其被受理时的 `WireSchemaVersion`，并按 §7.7.3 走适配链，禁止把旧版本入队的 payload 直接交给当前版本 handler 解释。
3. **公平性**：`receive` 的扫描必须受预算约束，不允许一个 handler 通过模式扫描永久占用 Worker。

### 4.6 类型与所有权（MVP）

- `T`：Actor 私有拥有的值；跨 Actor 传输默认转移（move）或经类型允许的序列化复制。
- `&T`：短期不可变借用，默认不能穿越 `await`、`send`、Actor 迁移、外部 FFI。
- `&mut T`：独占可变借用，同一时间仅一个；静态范围优先，避免首版复杂 Rust 式生命周期语法。
> **2026-11-16 本地语言实现范围更新**：源码 Shared<T> 当前是可变 cell Actor 能力，支持 Owned、具体 Fn 与嵌套能力；通过 request/receive 操作和类型化根图回收，见[泛型 Shared 载荷](../language/泛型Shared载荷.md)。下面的只读/POD 条款保留为跨独立 CodeImage 的共享内存 ABI 约束，不描述当前本地 cell 接口；本批没有开放该 ABI 或宣称跨版本 Shared 兼容。

- `Shared<T>`：只允许 `T: Immutable + Send + Sync`，引用计数的只读对象，可跨 Actor 引用。
  - **v2.1 硬规则（ADR-017）**：`Shared<T>` 的 `T` 必须是 **POD 型数据**——不得内含闭包、trait object/vtable、自定义 drop glue、函数指针或任何指向某个 `CodeImage` 的引用。理由：任一长期驻留的 `Shared<T>` 只要含旧版代码引用，就会把整个旧 `CodeImage` 钉住，使“旧版本可回收”在真实负载下退化为“永不回收”。该规则必须由编译器强制，而不是文档建议。
- `Bytes`：小报文内联或拷贝，大报文为共享只读 Buffer；`OwnedBytes` 允许零复制转移。
- `Resource<T>`：运行时资源句柄（socket、文件、timer、native handle），不可任意复制，Drop 规则明确。
- 默认不允许含循环拥有边的对象图；循环结构应使用 Actor ID、弱引用或后续 GC 区域。

**取舍**：M0 采取所有权 + Arena + 共享只读，而不是一开始承诺完整移动 GC。这样能更快完成正确可审计的跨线程/热更新原型；M1 是否引入 Actor 局部 GC 需根据对象密集型 workload 决定。

### 4.7 `upgrade` 语法与状态演进

```rust
@state_version(2)
pub actor Player(id: PlayerId) {
    state { level: u32 = 1, gold: i64 = 0, energy: u32 = 100 }

    upgrade from 1 to 2 (old: PlayerStateV1) -> Result<State, UpgradeError> {
        State {
            level: old.level,
            gold: old.gold,
            energy: 100
        }
    }
}
```

迁移函数在首版必须是**可验证的纯函数或受限效果函数**：不允许直接产生外部网络调用和不可逆副作用，申请资源有预算；跨服务/数据库升级必须由专门发布步骤协调。升级代码与旧 Actor 数据布局的映射通过 TypeId、SchemaId、字段默认值和显式迁移定义完成，不依赖字段名猜测。

### 4.8 多赛季/多版本配置（SLG）

```rust
pub enum Season { S1, S2, S3 }

pub fn features(season: Season) -> FeatureSet {
    match season {
        S1 => FeatureSet { hero_awaken: false, cross_server: false },
        S2 => FeatureSet { hero_awaken: true,  cross_server: false },
        S3 => FeatureSet { hero_awaken: true,  cross_server: true  }
    }
}
```

推荐**主干一套可兼容代码 + Season/FeatureSet 显式能力配置 + 版本化数据表**，而不是把 S3 全部无条件回灌成 S1 行为。代码发布版本（BuildVersion）、赛季规则版本（RulesetVersion）、消息/数据 Schema 版本（SchemaVersion）分别建模，允许同一运行时上不同赛季房间绑定各自版本化规则资源。

---

### 4.9 必须冻结的语言语义细节

早期草案 已列基本类型，但还不足以写出稳定编译器，必须按独立 RFC 定义：

| 主题 | 需要冻结的具体规则 |
|---|---|
| 名称/作用域 | 文件/module/package/import 解析、遮蔽、重载、泛型 monomorphization 去重 |
| 表达式求值 | 参数求值顺序、短路求值、析构顺序、异常退出与 RAII 清理 |
| 整数 | 有符号溢出语义（debug/release 是否一致）、除零、位移越界、整数转换 |
| 浮点 | NaN/-0、比较、序列化、是否允许 fast-math、跨平台计算可重复性 |
| 字符串 | UTF-8 `String` 的切片是否按字节、grapheme API、错误 UTF-8 转换规则 |
| 容器 | `Map` 哈希随机种子、遍历顺序是否稳定、迭代期间修改行为 |
| 泛型 | Trait/Interface 解析、约束求解、循环泛型、Object Safety/动态 dispatch |
| 闭包 | 捕获 move/borrow、跨 Actor Send、跨升级保存的 closure version |
| 任务 | `async` vs `fn`、取消传播、Drop safety、`scope` 退出失败策略 |
| ABI | C int 与固定宽度、对齐、call conv、packed layout、PDB/DWARF 与版本 ID |
| 模式匹配 | guard 求值、副作用约束、穷尽判断、receive 选择性扫描与公平性 |
| 可见性与稳定性 | `pub` ABI、experimental 标记、弃用窗口、语义版本边界 |
| 时钟与定时器 | monotonic clock 用于 timeout，wall clock 用于业务时间；时间跳变与定时器顺序 |
| 资源 | Drop 阶段可否 I/O、是否容许 await、持锁时取消/升级如何受限 |
| 分配失败 | OOM 是否返回错误、终止 Actor 或进程，以及紧急保留内存策略 |
| 序列化 | 规范化数字/字符串/字段 ID、未知字段保留或丢弃、最大嵌套深度 |

建议 `language-spec.md` 以 **规范规则 + 正例 + 反例 + 必过用例** 的形式管理。避免只依据“长得像 Rust”的示例决定语义。

---

### 4.10 最小语言核心语义规范（RFC-0001 的冻结草案）

首版不把所有高级特性同时做完。为阻止“示例能跑、同样源码不同优化级语义不同”，以下规则建议作为编译器实现的初始规范：

| 项目 | 明确规范（v0.1 草案） | 编译器验证 |
|---|---|---|
| 语句与表达式 | 左到右求值；`&&`/`||` 短路；同一作用域资源逆构造顺序 Drop | `eval_order_*` golden |
| `iN/uN` | Release/Debug 一致：默认检查溢出并产生受控 trap；需要 wrapping 时显式调用 | 正负边界、除零、移位越界 |
| 浮点 | IEEE 754，默认禁 fast-math；NaN 比较与 -0 格式化规则明确；不承诺不同 CPU 的超越函数逐位一致 | x64 双平台数值比对 |
| 模式 | `match` 必须穷尽；带副作用 guard 在 v0.1 禁止 | 反例编译失败 |
| `String` | UTF-8；索引/切片按字节且强制边界合法；字符与字素群另有 API | 非法 UTF-8/组合字符 |
| Map | 遍历顺序未指定；逻辑签名/持久化序列化必须显式排序 | 固定 seed 与不同 seed 对照 |
| `async` | Future 非重入、不自动 detached；取消仅在可控点被观察；会运行一次且仅一次 cleanup | drop/cancel 竞态 |
| `panic` | 编译器可控的 trap 走 `ActorFailure`；未定义 native 行为导致进程级故障 | trap 注入测试 |
| `Drop` | 同步、不可抛出未处理异常，不允许 `await`；异步关闭由显式 `close().await` 承担 | side-effect & unwind tests |
| 包/公共接口 | 公开函数签名显式标注；参数名不是 wire 身份；跨模块版本入口受 ABI 约束 | ABI diff checker |

**类型系统 M0 实现路径**：先采用 HM 风格的局部推导 + 单态化泛型 + 明确的 `Send/Immutable/SuspendSafe` traits（并限制高阶 trait 复杂性），再在 MIR 上开展 move/borrow/效果检测。不要把“借鉴 Rust”理解为直接复用 `rustc` 类型检查器，首版边界可通过保守拒绝而非默认允许 unsafe 情况来实现。

**禁止隐式借用穿越升级或 async**：`&T` 若指向 Actor 私有数据或代码版本拥有的内存，不得在 `await` 的 live-set 中存在。`Shared<T>` 若包含旧版 vtable/drop glue 必须持有其 CodeImage guard；不得把 `Shared<T>` 简单解释为与所有版本完全兼容。

**编译器错误目录（必须至少 1 条回归用例/错误）**：`UseAfterMove`, `AliasMutable`, `BorrowAcrossSuspend`, `NotSend`, `UnsafeFFIRequired`, `NonExhaustiveMatch`, `UnboundedMailboxWithoutCapability`, `UpgradeHasExternalEffect`, `SchemaAdapterMissing`, `NonYieldingCallInPreemptibleHandler`。

## 5. 编译器与原生执行方案

### 5.1 编译流水线

```text
source -> token -> CST/AST -> name resolution -> HIR
       -> type/effect/ownership checking -> monomorphization
       -> ucell MIR (control flow, actor suspend, safepoints)
       -> LLVM IR -> target object (.o/.obj) -> linkable modules
       -> .arb packager
```

| 阶段 | 关键实现 | 必要测试 |
|---|---|---|
| Lexer/Parser | UTF-8 词法、Pratt 表达式/递归下降、错误恢复 | fuzz、坏输入、优先级、增量解析 |
| 名称/模块解析 | 包、module、visibility、依赖图、循环诊断 | 模块遮蔽、重复符号、循环依赖 |
| TypeChecker | Hindley-Milner 式局部推断 + 显式公共签名、泛型约束 | 类型错误 golden tests、模式穷尽性 |
| EffectChecker | `async`、`io`、`unsafe`、`upgrade_pure` 约束 | 错误效果跨越、不可逆迁移拒绝 |
| OwnershipChecker | move/borrow、跨 await 引用禁用、跨 Actor Send 检查 | use-after-move 编译拒绝、别名测试 |
| MIR | CFG、Phi、异常退出、状态机挂起、safe-point 插入 | CFG 验证、编译器差分测试 |
| LLVM lowering | 聚合布局、调用约定、调试符号、异常元信息 | objdump 检查、ASAN/UBSAN、DWARF/PDB |
| Linker/Packager | per-target code image、index、manifest、hash、signature | 容器 round-trip、字节级确定性 |

### 5.2 LLVM vs Cranelift vs 自研后端

| 方案 | 优点 | 成本 | 初步决定 |
|---|---|---|---|
| LLVM AOT | 优化成熟、平台/调试工具丰富、支持相关 GC statepoint 基础设施 | 构建/集成复杂，C++ API 及版本升级成本 | **首选** |
| Cranelift | 编译快、Rust 生态集成容易 | 目标优化和特定调试/重定位能力需逐项验证 | 可做快速编译后端对照 |
| 自写 x86/AArch64 | 最高控制力 | 调用约定、优化、调试和代码装载工作量极大 | 不用于 MVP |
| WASM 作为主执行格式 | 可移植、安全边界明显 | 需要宿主和 Actor Runtime 适配，性能与系统 I/O 约束 | 插件方向，非核心执行格式 |

### 5.3 Actor handler 的 stackless lowering（需显式可让出续体）

将可挂起 handler 编译为显式状态机：

```text
on Query():
    x = await db.get(key)
    return x + 1

lowered:
  frame { pc: u8, pending_id: RequestId, value: i64 }
  resume(frame, event):
    pc=0 -> start request; pc=1; return Pending
    pc=1 -> read completion; return Ready(value + 1)
```

普通非异步内部函数仍使用正常原生调用栈、允许内联。handler 在异步 `await` 处只保存经活性分析确认的局部变量，不保留任意原生栈帧。CPU 密集循环不能只依赖 `await` 抢占，必须有**编译器插入的安全点/预算检查**；没有可见安全点的外部函数放 blocking pool。

### 5.4 安全点（Safepoint）与抢占

- 在循环回边、递归入口、分配路径、受控函数边界插入 `poll_budget()`；**检测预算耗尽本身不能恢复任意原生栈**。只有已由 MIR 降低为 `Ready/Pending/Yield(Continuation)` 的可让出代码路径才能保存帧并返回调度器；普通同步原生调用链只可检查取消/诊断或在返回后协作让出。详见第 5.6 章纠正方案。
- 常规安全点用于**调度/取消检查**；**代码升级安全点**仅在 actor handler 退出、无借用和外部资源持有不兼容状态时允许。两者不能简单等同。
- 若未来实现移动式 Actor GC，LLVM `gc.statepoint` / stack map 可作为实现基础；不能假设 LLVM 自动完成 GC 根跟踪。
- 内联与跨模块优化：**同一 `CodeVersion` 内部允许跨函数内联**；动态版本边界通过间接入口；编译器必须防止把可升级边界优化消除。
- 抢占保证为“受编译器管理的代码在安全点公平调度”；不是 OS 级强制中断任意机器指令。

### 5.5 目标平台与构建产物

首发目标 `x86_64-pc-windows-msvc`、`x86_64-unknown-linux-gnu`，同时固定 libc/CRT、最低 OS 和编译器版本范围；打包时加入 target triple、CPU features、ABI version。跨平台包可含多个 target slice，但建议首版**一平台一包**，降低体积与测试复杂度。

- Debug：符号信息可外置符号包，但 `.arb` 必须内含校验用 build-id 与符号映射 ID。
- Release：`-O2` 为默认；LTO 仅限版本内，避免强行把独立升级单元合并到不可重定位大镜像。
- 增量编译：按 module + type schema + dependency ABI hash 生成缓存 Key；ABI/Schema 变化触发受影响依赖重新构建。
- 可复现：排序文件表、固定时间戳策略、规范化路径、规范化序列化、固定编译选项。

### 5.6 可让出原生执行与同步计算边界

> **实现约束**：早期草案 的“循环回边插入 `poll_budget()`，超预算就让出 Worker”在普通同步原生调用链中**不成立**。轮询只能发现预算耗尽；没有可持久化的执行上下文，就无法安全把 CPU 上的深层原生栈暂停、换核并稍后恢复。这是会改变编译器 IR 与调度器 ABI 的 P0 设计问题。

#### 5.6.1 三条真正可行的实现路线

| 路线 | 基础机制 | 适合 | 成本/缺点 | 决策 |
|---|---|---|---|---|
| A. Stackless CPS/continuation | 将所有**可能让出**的函数调用链编译为可分段执行的状态机，必要局部变量存堆帧 | 单 Actor 高频消息、显式 async、类型检查强 | 需要 `may_suspend` 效果沿调用图传播，深链调试和优化复杂 | **M0/M1 采用，范围受限** |
| B. Stackful fiber/coroutine | 为执行单元提供独立可保存的栈与寄存器上下文，预算点切换 fiber | 任意深度的同步函数链，接近 Erlang 风格让出 | 栈保留/增长、Windows/Linux 汇编上下文、ABI/SEH/展开、栈指针安全 | **S0 Spike 并行 POC（v2.1 前置）** |
| C. OS 线程抢占 | 每个可阻塞计算单元用系统线程，交给内核调度 | 隔离阻塞 FFI / 少量重计算 | 不适合百万级 Actor；线程成本高 | 仅 blocking/CPU worker pool |

**正式 v0.1 决策**：Actor handler 默认为 stackless，可显式 `await`；所有编译器标记为 `may_suspend` 的内部调用链才允许在预算点 `Yield`，其状态机帧必须包含 live variables 与正确 drop glue。**普通 `fn` 同步计算不保证中途抢占**。对 CPU 重计算必须显式使用 `spawn_cpu`/blocking pool，或编译为具有 `yield_point` 的可暂停计算任务。

**v2.1 修订（决策时序纠正）**：上一版把 B 路线放到“P2 后续研究”是**次序错误**。A 路线一旦落地，MIR 的 continuation frame layout、`resume/destroy` ABI、drop glue 组织方式全部随之冻结，属于**不可逆架构点**；若 B 路线在深度同步调用、抢占公平性或迁移复杂度上明显占优，这部分工作将大面积作废。因此：

| 要求 | 内容 |
|---|---|
| 并行验证 | B 路线 POC 与 A 路线 Spike **同期**进行（各 2 周量级），不得后置 |
| 对照指标 | 栈保留 RSS / 每 Actor 平均内存、上下文切换成本、p99 停顿、`cancel` 与旧版 `destroy` 的可实现性、跨版本迁移复杂度、调试可读性 |
| 冻结条件 | A/B 数据出来之前，`ContinuationFrame` 布局与 `resume/destroy` 签名**只能是草案**，不得进入 ABI 冻结流程（RFC-0002） |
| 判据 | 若 B 路线在 2 周内能在两平台完成“深度 100 递归 + 10 秒同步循环 + cancel 后单次析构”，则 §5.7 需重新评估，不允许以“已经写好 CPS”为由拒绝 |
| 退路 | 若 A/B 都无法满足公平性与迁移安全，退回到“显式可让出 API + CPU 专用任务池 + 进程级滚动替换”，并同步修订 §11 的升级粒度 |

#### 5.6.2 MIR 与 Runtime 的严格契约

```text
MIR FunctionEffect = Pure | MayBlock | MaySuspend | UnsafeNative
MaySuspend 函数必须输出可恢复 ContinuationFrame：
  frame_layout_hash, state_id, live_locals, destructor_table,
  resume_entry, destroy_entry, owner_code_version
resume(ctx, event, budget) -> Ready(value) | Pending(wait_key) | Yield(frame) | Failed(error)
```

- `poll_budget` 只作为 IR 可让出点的**条件分支**，如果需要 Yield，必须通过状态机返回到调度器，不得在任意栈深度 `longjmp` 丢弃析构器。
- 编译期阻止 `&mut`、不可安全 pin 的指针、非静态局部借用跨挂起点活跃；FFI、锁、事务 guard 需额外检查 `suspend_safe` 属性。
- `cancel` 和 `Yield` 不能跳过资源析构：Continuation 提供 `destroy(frame, reason)`，旧代码仍保活直到析构完成。
- 代码升级**不是**公平调度让出：同一 handler 挂起可以在 V1 恢复执行，但在它结束以前，Actor 不能迁移到拥有不兼容 continuation layout 的 V2。
- LLVM 官方 coroutine lowering 可以作为后端实现参考，但不提供 ucell 的 Actor 公平性或版本化安全性语义。

#### 5.6.3 必做验证

- 一个深度 100 的递归调用链、一个 10 亿次循环、一个连续 10 秒的纯同步计算分别测试：哪些可让出、哪些会饿死 Worker，以及检测并告警的时间。
- 每个 Yield 点验证值/引用活性、局部析构次数、panic/cancel/timeout 恰好执行一次 cleanup。
- LLVM -O0/-O2/LTO 下结果一致，版本安全点不因编译优化被消除。
- 与 stackful fiber 原型对照栈保留 RSS、CPU 上下文切换、p99、公平性和迁移复杂度，以数据决定后续路线。

---

### 5.7 可暂停函数的真实 lowering 与版本 pinning

选择的 M0 是**受限 CPS/状态机**，不是“普通原生栈随时抢占”。编译器把 `may_suspend` 标记沿调用图传递；同步 `fn` 可以保持原生调用方式，但如果一个循环必须公平让出，该循环和跨越它的必要调用链必须改写成可恢复状态机。遇到不支持的递归/闭包逃逸组合时，编译器应给出明确错误或要求开发者改用 CPU 专用任务池。

```text
源代码: async fn calc(n) -> ...
  ↓ 活性分析 + 效果检查
MIR: block_0 ... suspend_point_17 ... block_18
  ↓ frame layout
ContinuationFrame {
  code_image_guard, layout_hash, pc, owned_live_values,
  waiting_token, cleanup_table, cancellation_state
}
  ↓ 原生函数
resume(frame, event, budget) -> Ready | Pending | Yield | Failed
cancel(frame, reason) -> CleanupComplete | CleanupPending
```

**严格约束**：`resume()` 返回后栈上的临时借用全部无效；挂起帧的 `destroy` 是编译器生成的旧版代码，旧版不可在 `destroy` 完成之前卸载。预算耗尽检查不能在禁止挂起的锁区、原生 FFI 栈帧和不可重入资源事务之间擅自 Yield。

**可测的性能预算**：对每类可挂起 handler 记录 frame 大小、状态机分支数、每百万循环预算点额外指令、Yield→Resume 次数、p99 停顿；让“运行时公平”成为可量化成本而不是无条件口号。LLVM stackmap/statepoint 与代码 patchpoint 不能替代此 lowering；其语义作用须分别核对官方文档。

## 6. Actor Runtime 与调度器

### 6.1 Actor 生命周期与状态机

```text
New ──spawn──> Runnable ──dispatch──> Running ──await──> Waiting
                 ▲                      │                │
                 │                      └──yield─────────┘ (之后可再调度)
                 └──────── wake / message / timer ────────┘

Running/Waiting ──stop/crash──> Exiting ──cleanup──> Dead
                                  │
                                  └── Supervisor restart ──> New
```

状态含 `New`, `Runnable`, `Running`, `Waiting`, `Exiting`, `Dead`。`Migrating` 可作为升级管理的附属状态或独立状态；所有转移都要规定持锁方式及 CAS 状态期望。**永远不允许两个 Worker 同时把同一 Actor 从 Runnable 改为 Running。**

### 6.2 Actor Control Block（ACB）

```rust
// Rust 风格伪代码：仅展示字段，不是稳定 ABI
struct ActorControlBlock {
    id: ActorId,             // 节点 + 本地槽 + generation
    status: AtomicU8,        // runnable/running/waiting/exiting
    owner_worker: AtomicU16,
    priority: Priority,
    budget: AtomicI32,
    mailbox: Mailbox,
    pending: PendingRequests,
    timer_tokens: TimerSet,
    links: LinkSet,
    monitors: MonitorSet,
    supervisor: Option<ActorId>,
    state_handle: StateHandle,
    version: Arc<CodeVersion>,
    continuation: Continuation,
    metrics: ActorCounters,
}
```

`ActorId` 包含 generation 以防旧 ID 重用导致 ABA。控制块中的热字段按缓存线布局、控制头与冷元数据分离；使用分片 allocator 和惰性分配 mailbox、monitor。不要把 `Arc` 的引用计数成本当成免费的；热门路径考虑不可变指针的 Epoch/slot 方案，先测再优化。

### 6.3 M:N 调度算法（首版）

- Worker 数量默认为可用逻辑 CPU 数，允许覆盖并支持 NUMA 探测。
- 每 Worker 本地 deque，Owner 从一端取任务，Stealer 从另一端窃取；全局队列用于首次分派、突发或公平回退。
- `Running` 期间 Actor 不能重复进队；发送消息给已运行 Actor 仅置 pending/wake 标志。
- 优先级 `system/high/normal/low` 用带权轮转与老化，禁止高优先级持续饿死普通业务。
- `budget` 初版按安全点或执行片段记账；**不能由一个普通 `poll_budget()` 直接抢占任意同步原生栈帧**，只允许在编译器明确的可挂起状态机边界 `Yield`；再研究指令/时间校准。
- 睡眠 Worker 使用有界自旋 + OS parker/condition variable；网络完成队列唤醒优先避免跨核频繁迁移。
- 亲和性：Actor 尽量留在最近执行 Worker；仅负载失衡时窃取。NUMA 系统可设节点内优先、跨节点次级。

### 6.4 关键调度伪代码

```rust
fn worker_loop(worker: &Worker) {
    loop {
        poll_io_and_timers(worker);
        let Some(actor) = worker.local_pop()
            .or_else(|| global_pop())
            .or_else(|| steal_work())
        else {
            park_until_event();
            continue;
        };

        if !actor.cas_state(Runnable, Running) { continue; }
        let version_guard = actor.pin_version_for_execution();
        // resume 返回时当前原生调用栈已退出；Yield 仅来自可保存的 continuation。
        let outcome = actor.resume_handler_with_budget();
        drop(version_guard); // 挂起帧自身还持有 CodeVersion strong handle
        match outcome {
            Ready  => actor.schedule_if_mailbox_nonempty(),
            Yield  => actor.enqueue_once(),
            Wait   => actor.set_waiting_and_recheck_wakeup(),
            Exit(e)=> actor.begin_exit(e),
        }
    }
}
```

必须将 `set_waiting` 和消息到达竞态设计成**无丢唤醒协议**：例如使用状态位 `WAKE_PENDING` 与 CAS 循环，在成功休眠前重新检查队列及标志。上线前用 Loom/线性化测试验证（Loom 是测试探索工具，不能替代真实压测）。

### 6.5 阻塞 I/O、CPU 密集与 NIF/FFI 隔离

- `async` I/O 不占用 Worker 等待时间；OS completion 转成可调度事件。
- 文件系统等无法真正异步的操作进入大小受限的 blocking pool；队列满时返回可观测背压。
- `native unsafe` 或 C FFI 若长时间阻塞不能靠 safepoint 抢占，默认应在隔离线程或单独进程执行。
- CPU 密集长循环通过 MIR 插入 `poll_budget`；不可安全让出的代码须标注 `@nonpreemptive(max_hint)` 并受运行时监控。

### 6.6 Supervision / Link / Monitor

- **Link**：双向故障传播，支持 `trap_exit` 或类型化 ExitEvent。
- **Monitor**：单向观察，返回独特 `MonitorRef`；解除监控后可能仍需处理竞态中的通知。
- **Supervisor**：one_for_one、one_for_all、rest_for_one；重启窗口、指数退避、隔离熔断、静态/动态子树。
- **Actor Exit**：`normal`、`shutdown`、`error`、`panic`、`killed`、`node_down` 区分；退出时取消计时器、pending RPC、I/O 并防重复释放。
  - **v2.1 补充（ADR-018）**：`killed` 是**协作式**语义，与 Erlang 的“可强制终止任意进程”不同。本设计没有内核级抢占，因此：
    - 对 `Waiting`/`Suspended` 的 Actor，`kill` 通过丢弃 continuation（执行 `destroy` 清理）实现，语义可靠；
    - 对正在 Worker 上执行且不产生 `Yield` 的 `Running` Actor，**`kill` 无法在指令级生效**，只能标记为 `KillRequested`，等下一次安全点检查或代码返回；
    - 唯一兜底是 **Worker 隔离**（把该 Worker 标记为不可信并停止派发）与**进程重启**。因此 `@nonpreemptive` 代码一旦死循环，等价于“整个进程需要重启”，必须在监控与运维预案中显式承认，禁止在 SLA 中承诺“单 Actor 崩溃不影响服务”。
- **孤儿/子任务**：结构化并发避免无监管后台任务；允许显式 detached，但必须登记 owner/supervisor。

### 6.7 验收

- 100 万空闲 Actor 的内存、创建/销毁时间逐一记录；若资源不足可测梯度 1万/10万/50万并解释瓶颈。
- 同 Actor 并发处理计数**永远不超过 1**；多核压力/线程切换/取消/升级下成立。
- 无丢唤醒、无重复调度、无活跃 Actor 永久饥饿；长循环安全点有效。
- Supervisor 重启风暴有限速；Monitor/Link 可正确处理退出竞态。

---

### 6.8 Actor await、重入、等待链和升级静默点

#### 6.8.1 定义四个互不等价的 Actor 状态

1. `Idle`：无运行中的 handler/continuation，允许启动新消息和评估升级。
2. `Running`：handler 正在 Worker 上执行，其他 Worker 不得同时运行该 Actor。
3. `Suspended`：handler 的 continuation 已持久化且等待外部完成；**业务状态仍归该 handler 独占**，不允许任意业务消息插队。
4. `QuiescentForUpgrade`：没有活动 handler/旧版 continuation；持有的 Runtime 资源已经与 state 分离，跨版本共享引用已经完成兼容验证。

`Waiting` 不应被等同为 `QuiescentForUpgrade`。对于长时间等待的挂起 handler，采取策略：`finish_old`（默认，等待并继续 V1）、`cancel_then_migrate`（须有取消与补偿语义）、`restart_from_checkpoint`（持久任务专用），不能静默“中间升级”。

**v2.1 补充：迁移必须有时限（ADR-019）**。上一版只给出三种策略，没有给出时限与超时后的强制动作，实际运行会演化为“长期 pending 的 Actor 把 V1 无限期钉住”。正式规则：

| 项 | 规定 |
|---|---|
| `migration_deadline` | 每个发布必须声明（Manifest 必填，默认 30 分钟，而不是操作默认无限期等待） |
| 超时动作 | 必须显式选择 `pause_and_report`、`supervised_restart` 或 `remain_on_v1_bounded` 之一，**禁止**“默默继续等” |
| `remain_on_v1_bounded` | 允许保留旧版，但必须纳入 `max_retained_versions` 预算；预算耗尽时禁止新的 Activate，并触发运维告警 |
| 不可迁移原因必须可解释 | 每个滞留 Actor 报告滞留原因（`suspended_continuation`、`mailbox_never_idle`、`long_running_handler`、`shared_code_ref`），并计入指标（§15.1） |
| 与 §6.11 的关系 | 若 ADR-014 的“受限并发派发”落地，`Suspended` 期间仍可推进的 Actor 将显著缩小滞留集合；这是该 ADR 的主要收益之一 |

#### 6.8.2 `call.await` 语义与典型死锁

```text
A.handle() → await B.call()
B.handle() → await A.call()
A 的原 handler 没有释放状态独占权；A 的后续普通消息不能进入处理。
结果：等待环，只有超时、取消或外部恢复能打破。
```

处理方案：

- `ActorRef::call(self)` 默认报编译期或运行时自等待错误（若静态目标可确认则编译拒绝）；跨 Actor 环只能动态检测/采样，不保证完全静态发现。
- 使用 `Deadline` 和 `CancellationToken`；可选运行时 WaitGraph，记录 `A waits B`，对可检测到的环给出 trace/告警。
- `spawn_task` 只允许传入满足 `Send + 'static` 的**不可变快照或移交的 Owned 数据**，不能借用 Actor 的可变状态；后台结果以明确消息返回。
- 一定需要消息重入时，新增 `reentrant` 模式应单独 RFC，使用受限的可变状态分区/事务保护，并标注重入后的顺序变化。**不在 v0.1 实现。**

#### 6.8.3 Actor 迁移与邮箱投递线性化点

- 定义 `dispatch`：取出下一条业务消息、获得 Actor 独占执行权，并绑定一个 `CodeVersion`。
- 若已请求升级，在**派发下一条业务消息前**优先尝试迁移，而不是在业务 handler 内跳到新版。
- 迁移失败时该 Actor 保留旧版并继续工作、进入隔离，或由升级策略显式重启；不得静默丢弃已确认入队的消息。
- `call` 等待槽的实现与 Actor 版本无关，但回复 payload 必须进行 Schema 检查；迟到回复必须在 timeout/cancel 清理后可安全释放。
- 若 Actor 在升级完成后仍可能收到旧版本消息，必须有明确 `translate/reject/dual_version` 方案，不能假设发送方已经升级。

#### 6.8.4 新增验收

A→A、A→B→A、A→B→C→A、超时/回包同刻、`await` 时发布 V2、V1 长时间 pending、旧版 continuation 被取消、升级与 Exit 交错、控制通道满、升级超时：全部覆盖，并记录无无意状态重入、无丢唤醒、无重复完成。

---

### 6.9 资源预算、优先级与背压组合语义

#### 6.9.1 内存/CPU/消息限额必须是层级化的

```text
Runtime budget
 ├── Tenant / Application budget
 │    └── Supervisor budget
 │         └── Actor budget
 └── Version / Upgrade staging budget
```

Actor 数量、消息队列 byte 容量、pending RPC 数量、活动 timer、FFI 调用数、Socket send-buffer 字节数均计费。迁移 shadow state 要计入升级预算，不能规避正常内存限额造成 OOM。

#### 6.9.2 高优先级控制消息的隔离与滥用

- system/control 通道使用独立有限队列，只有 Runtime/授权 supervisor 能发；不能让外部网络输入冒充控制消息。
- 业务队列限额按字节和消息数同时检查；大消息通过共享缓冲也应计入逻辑占用。
- 控制消息允许优先处理 shutdown/cancel，但不得打破已有业务事务的原子性；控制队列本身爆满时有明确升级失败/停机降级策略。
- 过载有 `Reject | Backpressure | ExplicitDrop` 三种 API；`Drop` 只允许显式声明的可丢业务流。
- 引入 Actor 级“资源等待图”，避免 A 发送给 B 等容量、B 同时阻塞等待 A 的循环背压死锁。

---

### 6.10 确切的 Actor 循环、等待与取消协议（约束性伪代码）

以下是状态机契约，不是可直接粘贴的锁自由实现：

```text
on_send(actor, msg):
  reserve mailbox bytes+items or return Full
  enqueue(msg)                 // 单发送者 FIFO 的线性化点
  set WAKE_PENDING
  if status == Waiting: CAS(Waiting, Runnable); enqueue_once(actor)

worker_run(actor):
  CAS(Runnable, Running) or skip
  pin current code_image and handler continuation
  if actor has no suspended handler:
     if upgrade_requested: try_upgrade_at_quiescent_boundary()
     pop next business msg; bind code_version once
  result = resume(handler, completion_or_message, budget)
  if Ready: finalize handler; release state exclusion; next may run
  if Pending: retain continuation; mark Waiting then RECHECK wake flag
  if Yield: retain continuation; mark Runnable; enqueue_once
  if Failed: cleanup under old code guard; supervisor observes exit
```

`Pending` 并不会释放业务状态的**逻辑独占权**；它只释放 Worker 线程。Actor 的其他普通业务消息保持排队。为了不在慢 RPC 上永久阻塞，业务应使用带 Deadline 的调用和不借用状态的 `spawn_task`；但 A→B→A 的等待环仍可能发生，需动态 wait-graph 诊断、超时和有界取消。

**休眠和唤醒**采用 status + wake_pending 的可证明 CAS 循环；状态转移都必须有恰当的 release/acquire 内存序与线性化点。队列空与入队必须可同步观察。所有并发例子用 deterministic scheduler/loom 测试；队列满时异步等待容量需确保取消不遗留虚假预约。

**取消语义**：`cancel` 是请求而非任意机器指令强制中断。`Cancelled`、`Completed`、`TimedOut` 使用唯一终结状态；如果业务产生副作用，要返回“取消已请求/结果未知”而不是声称绝对未执行。`ActorExit` 的清理由 Runtime 拥有的控制队列推进，不得因业务队列满而永久挂起。

---

### 6.11 挂起期间的消息处理能力（P0 开放问题，ADR-014，v2.1 新增）

#### 6.11.1 问题陈述

上一版把“`await` 不重入”确立为不可协商的默认语义，并论证了它防状态被篡改的正确性。但把该规则与“stackless、无真抢占”组合后，会产生三个**产品级**后果，而这三点在原文里只被当作可接受的代价一笔带过：

| 后果 | 具体表现 | 影响面 |
|---|---|---|
| **业务冻结** | 一次慢下游调用（DB/跨服务）期间，该 Actor 不能处理任何其他业务消息 | 玩家操作全部排队，客户端表现为“卡住” |
| **邮箱膨胀 → 拒绝** | 有界邮箱被同发送者洪水填满后进入 `Reject`，消息被拒 | 需要业务自己实现重试/缓冲，或 Gateway 承担额外状态 |
| **版本滞留** | 挂起期间不可迁移，配合 §6.8.1 的默认 `finish_old`，长 pending 会把 V1 钉住 | 旧代码回收与内存预算失效 |

Erlang 之所以没有这些问题，是因为它的进程在 `receive` 等待时**仍能消费消息**。因此本方案若要保持“Erlang 的思维方式 + 原生性能”的定位，就必须正面解决而不是绕开。

#### 6.11.2 候选方案 A：受限并发派发（推荐验证方向）

```text
挂起时记录 handler 的"状态借用集" borrow_set(state_fields, resources)
dispatch 规则：
  若新消息 handler 访问的字段 ∩ borrow_set = ∅  → 允许并发派发（乐观）
  否则                                          → 排队等待（保守）
  无法静态判定（Dynamic/FFI/整结构借用）        → 排队等待
```

- **合法性来源**：M0 已有 move/borrow 与 `&mut` 独占检查能力（§4.6、§4.10）。把“同一时间仅一个 `&mut T`”从**类型内**收紧到**字段级**，即可在编译期给出 `borrow_set`，运行时只需做集合不相交判断。
- **语义**：并发执行的 handler 之间没有任何共享可变字段，因此观测不到彼此；这与“Actor 状态独占”的不变量在字段粒度上一致，而不是放弃该不变量。
- **代价**：字段级借用分析会让编译器实现复杂度上升（尤其涉及 `Vec`、`Map` 内部元素、方法调用传播）；`match`/切片/整结构借用容易退化为“保守排队”。必须用保守拒绝而非默认允许来落地。
- **必须伴随的规则**：并发派发的 handler 不得触发状态迁移（迁移仍要求全部 handler 结束，§6.8.1），否则 `ActorExecutionContext` 提交会与在途 handler 冲突。

#### 6.11.3 候选方案 B：显式 `select` / 显式可重入（保守路线）

保留“默认排队”，但提供两件显式的工具：

1. **`select` over pending**：handler 可在挂起期间等待“多个可能的完成事件 + 定时器 + 取消”，但不消费业务消息队列（与 §4.5 补充规范一致）。
2. **`reentrant(region)` 标注**：显式声明某个 handler 可在挂起时接收特定消息，且这些 handler 只能访问声明过的状态分区；由编译器校验分区隔离。

方案 B 的正确性更容易证明，但**业务可用性依赖开发者主动标注**，实际项目里容易出现“忘记标注 → 线上卡顿”。

#### 6.11.4 候选方案 C：状态释放型挂起（不推荐）

挂起时把状态整体移交给 Runtime，任何后续消息都可处理，恢复时再取回。语义最接近 Erlang，但要求状态可以被“序列化/冻结并恢复”，等于给每个挂起点引入 canonical 编解码成本，并且与 `&mut`/资源句柄语义冲突严重。**仅作为对照，不建议 M0/M1 采用。**

#### 6.11.5 验收与决策门禁

| 项 | 要求 |
|---|---|
| 必测场景 | 玩家 `await` DB 期间继续收到 10 条业务消息；断言：无状态错乱、无丢失、p99 可量化、邮箱未超限 |
| 对照基线 | 同上场景在“纯排队”语义下的表现（用于量化收益） |
| 与升级的交互 | 挂起 + 并发派发期间发布 V2：必须仍不可迁移，且不得产生混合版本执行 |
| 决策期限 | **M1 门禁前**必须选定 A 或 B 并写入 RFC-0001-r2；不得以“以后再说”进入 M2 |
| 失败降级 | 若 A 的字段级分析无法在预算内实现，则采用 B，并在 SDK 层把 `reentrant` 标注做成默认模板，降低漏标概率 |

**与 §4.3 的关系**：本节不推翻“`await` 不隐式重入”的安全目标，而是把它从“消息级禁止”细化到“字段级隔离”。在 ADR-014 冻结前，v0.1 实现仍按排队语义，但必须在文档、SDK 与监控中显式暴露该限制，不得对外宣称与 Erlang 等价。

## 7. 消息系统、RPC、邮箱与背压

### 7.1 消息语义与 Actor 模型

| 维度 | 默认语义 | 备注 |
|---|---|---|
| 本地顺序 | 同一发送者到同一接收 Actor 的**已接受消息**按提交顺序入队 | 不保证不同发送者之间全局顺序 |
| 可靠性 | `send` 成功 = 本地 Runtime 接受，不表示业务执行或持久化 | 允许 Actor 在处理前崩溃 |
| 邮箱容量 | 默认有界，可配置 | 不允许无意无限扩展 |
| 过载 | Reject / Await Capacity / Drop（需显式声明） | 控制消息可使用受控专用通道 |
| RPC | request ID + single-assignment completion slot | 超时后迟到回复安全忽略/记录 |
| 选择性接收 | 顺序语义优先；按 Tag 快速索引可选 | 复杂匹配可能线性扫描 |
| 广播 | 使用专门 pub/sub 或 Group Actor | 不让单 Actor 无界扇出阻塞业务 |

### 7.2 Mailbox 数据结构

首版采用**有界多生产者单消费者 MPSC** 或分片 MPSC（Actor 只有单消费者），队列槽位存放固定 `MessageEnvelope`（来源 ID、SchemaId、RequestId、priority、payload handle）。

大型消息以 `Shared<Bytes>` 或 `OwnedBytes` 传引用/移动；小型固定布局消息可直接内联；`Dynamic` 消息走运行时描述和序列化。跨节点消息绝不传裸指针或本机句柄，统一用版本化 wire schema。

### 7.3 RPC 直达关联等待槽

```text
Call(A→B, req#7)
  ├── A.pending[7] = CompletionSlot
  ├── B.mailbox.push(CallEnvelope(7))
  ├── B处理并产生Reply(7)
  └── runtime.complete(A.pending[7], result)
                    └── Wake Actor A / child continuation
```

`PendingRequests` 使用分片哈希表/稀疏槽数组；RequestId 包含 Actor generation + 单调序列 + 随机化或防重放域。回复完成操作原子地把状态从 `Pending` 改为 `Completed`，超时尝试从 `Pending` 改为 `TimedOut`，两者竞态只有一个生效。

**语义注意**：当 Actor 被 `call.await` 挂起时，回复到达只恢复该 Actor 已挂起的 continuation，不代表新业务消息可重入执行；取消后到达的回复必须安全销毁 payload。O(1) 为典型定位复杂度，不等于端到端常数时延，也不保证哈希表最坏情况。

### 7.4 邮箱分层是否必要？

首版把控制信号（shutdown、upgrade-ready、timer）和普通业务消息逻辑区分，设**有限额系统通道**避免被业务洪水完全淹没；同时不可无限优先处理系统消息导致业务饥饿。对于语义要求严格全序的业务消息，不能随意把高优先级插队破坏顺序。必要时将独立优先级交由显式 API，并在文档中标明顺序边界。

### 7.5 零复制的真实边界

| 路径 | 推荐策略 | 限制 |
|---|---|---|
| 小消息 | Inline + copy | 复制成本通常低于共享计数成本 |
| 同进程大不可变 ByteBuffer | Ref-counted immutable + slice | 需要防止少量 slice 长期持有巨大 Buffer |
| 独占 OwnedBytes | move ownership | 不能在发送方继续使用 |
| 用户定义复杂结构 | 先静态 schema 编码或 move | 内部引用、指针、GC 图不可直接跨 Actor 移动 |
| 跨节点 | 编码 + TLS + 网络发送 | 不保证零复制；加密通常仍需处理 |

### 7.6 性能与正确性测试

- 1→1 ping-pong、N→1 热点、N→N 分散、不同 payload 32B/256B/4KB/1MB。
- Mailbox 满、超时与取消竞态；发送者提前死亡；接收者迁移版本；reply 重复/迟到。
- 统计完成槽竞争、分配次数、拷贝字节、唤醒次数、队列等待时间、p99。
- 任意 selective receive 的正确匹配结果应与慢速参考实现一致。

---

### 7.7 跨版本消息 Schema、转换器与兼容性

#### 7.7.1 版本化稳定身份

每个公开 Actor 消息必须有 `MessageTypeId`（稳定逻辑 ID）、`WireSchemaVersion`、字段编号（推荐永久不复用）、兼容规则与默认值。Actor state 另有 `StateTypeId/StateSchemaVersion`；`SchemaHash` 仅用于检测相等，**不是完整的兼容判断算法**。

#### 7.7.2 兼容变更矩阵（拟议）

| 变更 | 是否默认兼容 | 处理 |
|---|---|---|
| 添加可选字段/带默认值字段 | 需要 Schema codec 双向验证 | 旧版接收时忽略未知字段，新版缺字段填默认 |
| 删除字段 | 可能不兼容 | 旧版仍消费时禁止复用字段编号，要求 tombstone |
| 整数收窄 `i64→i32` | 默认不兼容 | 显式有损/拒绝转换；溢出测试 |
| 消息重命名 | ID 不变可兼容 | 保持稳定逻辑 ID，显示名非身份 |
| 改变业务含义 | 不兼容 | 使用新消息 ID、转换器或双版本端点 |
| `Result`/错误类型改变 | 需要显式处理 | 新旧错误映射并区分未知错误 |
| 参数顺序/原生布局改变 | ABI 不兼容 | 不传原生 struct，使用 wire schema |
| 外部数据库字段 Contract | 不能只靠语言运行时保证 | 先 Expand/Backfill，旧版本 drain 完毕后 Contract |

#### 7.7.3 双版本传递的四条路径

```text
SenderV1 → ReceiverV1 : Fast path V1
SenderV1 → ReceiverV2 : V1 wire → adapter → V2 handler
SenderV2 → ReceiverV1 : V2 wire → downgrade adapter / reject
SenderV2 → ReceiverV2 : Fast path V2
```

Adapter 可以由编译器自动生成**结构兼容**部分，**语义改变**必须人工提供带测试的转换函数。跨本地版本的 Actor 消息同样必须走兼容边界；内部版本同构可以采用固定布局移动，但不能把 V2 原生 `struct` 指针直接交给 V1 处理。

#### 7.7.4 基于能力而不是只基于版本号发布

`Manifest` 添加 `provided_capabilities/required_capabilities`、`wire_protocol_range`、`state_migrators`、`resource_schema_range`。Upgrade Coordinator 构造每一个在场版本组合的兼容矩阵，缺转换器时拒绝 Activate 或限制混合运行。

---

### 7.8 消息兼容检查的编译规则与运行时协议

生成 `TypeId` 必须基于稳定显式标识（例如源码 `@message_id("game.Player.AddGold")`），不能仅把编译器模块名或函数地址 hash 当永久 ID。字段采用稳定数字编号；删除字段保留 tombstone。**结构兼容≠语义兼容**，变更单位/范围/含义须新消息 ID 或显式双向转换器。

本地同版消息可走紧凑布局；跨版本时的编码链必须是 `SenderVersion → Canonical Envelope → Adapter → ReceiverVersion`。`Envelope` 中持有 payload 所有权、`MessageTypeId/SchemaVersion`、sender generation、request correlation，并在 `call`/`reply` 中将 schema 失败映射成类型化错误，不静默 drop。`send` 已接受但暂未被旧版 receiver 处理的消息，在迁移后也必须能够转码或按可观测拒绝策略处理。

**回滚兼容窗口**：在声明允许回滚的版本组合中，必须既验证 V1→V2，也验证 V2→V1；新增 V2-only 消息会让“随时回滚”不成立。Release activation 必须保存该兼容矩阵的机器可读报告。

**v2.1 补充：并存版本数必须硬性设上限（ADR-017）**。`Manifest` 的 `max_old_versions = 3` 与“任意版本组合都要构造兼容矩阵”是两个互相矛盾的要求：N 个并存版本意味着 N×(N-1) 条有向适配边、N 个 `CodeImage`、以及 N 份资源快照，测试组合数随 N 非线性增长，而实际收益接近于零。

| 规则 | 内容 |
|---|---|
| 稳态并存 | **最多 2 个 release**（当前默认 + 1 个正在 drain 的旧版） |
| 第 3 个版本 | 仅允许在 canary 窗口内存在，且必须声明 `residency_budget` 与退出时限 |
| 超过上限的动作 | 拒绝 Activate，而不是“尽力保留”；错误必须可观测（`RetentionBudgetExhausted`） |
| 适配器范围 | 只需保证“相邻版本对”双向兼容；跨多个版本的直连适配必须显式生成，不允许隐式串联 |
| 长跑兜底 | 若长期无法 drain（旧 continuation/回调持续存在），触发滚动重启预案，而不是无限期累积（§11.7） |

## 8. 内存管理、对象布局与共享数据

### 8.1 为什么不直接采用“全局 GC”或“全部手动管理”？

全局 GC 容易获得开发体验，但共享堆对延迟和隔离带来复杂性；全部手动释放容易引入悬空指针，尤其跨 Actor 和跨版本调用。首版采用更容易验证的 **所有权值模型 + Actor 私有数据 + Shared immutable + Arena scratch**；待业务模型稳定，再评估可选 Actor 局部 GC。

### 8.2 类型数据布局

- `i64/f64/u32` 等数值保持原生无装箱表示。
- `struct` 依据对齐规则紧凑布局；跨 ABI 结构使用显式 `repr(C)` 或 `repr(stable_vN)`。
- `enum` 采用 discriminant + payload，优化空变体布局；对外消息序列化依 Schema，不发送 struct 原始内存。
- `Vec<T>`、`String`、`Bytes` 的 Runtime 内部布局可以优化，但跨编译器版本必须由句柄访问或受版本 ABI 约束。
- 跨独立 CodeImage 的共享内存 `Shared<T>` ABI 仍要求引用计数对象**只读**，若存在隐藏可变缓存需额外同步和 trait 约束。本地 cell Actor 接口按 §4.6 的 2026-11-16 实现范围更新，不因此获得跨版本兼容。

### 8.3 分配器分层

```text
Runtime Allocator
  ├── Worker slab: ActorControlBlock、MailboxSlot、TimerNode
  ├── Actor-owned heap: long-lived state、owned values
  ├── Handler scratch arena: request-scoped temporaries
  ├── Shared immutable heap: large Bytes / immutable config
  └── I/O buffer pool: fixed/bucket-sized buffers
```

各层分别统计已保留、已使用、峰值、碎片和借用/引用数量；Actor 退出时做确定性释放和尾部清理；Arena 内不得泄漏悬空借用给 Actor State、Pending Future 或 FFI。

### 8.4 GC 路线决策门槛

| 方案 | 优点 | 风险 | 决策 |
|---|---|---|---|
| 所有权 + RAII + Arena | 原生可预测、容易与 Rust Runtime 结合 | 借用规则复杂、循环图需要显式方案 | M0 默认 |
| Actor 局部非移动 GC | 容易实现动态对象、少量 safepoint 复杂度 | 长期碎片化、root 跟踪和分配开销 | M1 研究 |
| Actor 局部移动式分代 GC | 潜在更优对象局部性/碎片 | LLVM stack maps、写屏障、跨版本根安全难 | M2 条件研究 |
| 全局 tracing GC | 编程方便 | 隔离/暂停/并发实现复杂 | 不作为主路线 |
| 引用计数一切对象 | 即时回收、简单对象生命周期 | 循环与原子计数成本 | 仅共享不可变大对象 |

决定是否引入局部 GC 的触发条件：真实业务大量构造动态树/图导致所有权方案繁琐，且 GC 原型证明吞吐/尾延迟优于或可接受。引入移动式 GC 前必须先有精确根映射、safepoint、FFI pinning、旧版代码栈帧识别规则。

### 8.5 共享表（ETS 替代设计）

提供 `LocalMap<K,V>`（Actor 私有）和 `SharedTable<K,V>`（运行时共享）两类：

- Hash 分片数可配置且可观测；Key 分布不均时支持热 Key 探测与分裂。
- Read-mostly 场景使用不可变快照/RCU；写多场景使用 Sharded locks 或并发结构。
- 支持 `get/put/update/compare_exchange/batch`；避免 `get-modify-put` 在并发写下丢更新。
- 遍历/快照语义明确：弱一致迭代或带版本快照，不能两者混称。
- 高并发计数器采用分片聚合并注明读取的精确性和成本。
- 所有跨版本持久结构都使用 SchemaId/迁移规则，不能让旧 layout 指针留在共享表里。

---

## 9. 网络 I/O、协议栈与系统资源

### 9.1 Windows 与 Linux 的 I/O 机制

| 平台 | 内核 API | 实现重点 | MVP |
|---|---|---|---|
| Windows | IOCP + Overlapped Winsock | Completion key、OVERLAPPED 生命周期、取消完成、缓冲区 pin | 必做 |
| Linux | epoll + nonblocking socket | `EPOLLET`/LT 语义、读到 EAGAIN、fd generation、防重复事件 | 必做 |
| Linux | io_uring | 注册缓冲区、提交/完成队列、内核 feature probe、fallback | 第二阶段 |
| macOS/BSD | kqueue | kevent 注册、EVFILT_READ/WRITE、取消/close | 后续 |

**Windows I/O 生命周期**：已投递的 overlapped I/O 的 `OVERLAPPED`、WSABUF、socket 等资源必须活到操作真正完成（包括取消后的完成通知处理），不能仅调用取消 API 就立即释放。IOCP 可通过 `GetQueuedCompletionStatus(Ex)` 批量收割完成事件；每 I/O shard 配置完成端口与线程策略，避免盲目过度分片。

**Linux epoll**：每连接读/写状态机；所有 read/write 都处理短读短写、EINTR、EAGAIN、对端半关闭与 fd 重用。采用 LT 做可靠基线，验证后可用 ET/one-shot 减少重复事件。

**io_uring**：不能假设所有 Linux 内核或容器策略均支持全部操作；必须按运行时检测能力选择 SQ/CQ 功能并退回 epoll，量化其对真实 TCP、文件和 TLS 负载的净收益。

### 9.2 网络 Runtime 抽象

```rust
pub trait IoDriver {
    fn submit_recv(&self, socket: SocketHandle, buffer: IoBuffer, token: OpToken);
    fn submit_send(&self, socket: SocketHandle, buffer: IoBuffer, token: OpToken);
    fn cancel(&self, token: OpToken) -> CancelRequestResult;
    fn poll(&self, max_events: usize, deadline: Instant) -> Vec<IoCompletion>;
}
```

上述 trait 是 Rust 侧内部示意，**不**直接作为跨版本 ucell ABI。`OpToken = {slot, generation}` 防止过期完成关联到已复用的 I/O 操作。Completion 与 Actor wake 解耦，避免在 OS I/O 线程里执行复杂业务代码。

### 9.3 Socket 状态机

```text
Created → Connecting → Established → HalfClosedRead/Write → Closing → Closed
                                   ├── TLS handshake / renegotiation policy
                                   ├── recv window + send queue
                                   └── error / timeout / cancellation
```

每个连接设 `recv_high/low_watermark`、`send_high/low_watermark`；超高水位暂停读取或拒绝写入；对慢客户端使用超时或限速。KeepAlive 和 idle timer 均由 Runtime TimerWheel/Heap 管理；`close` 必须幂等，避免重复释放。

### 9.4 TLS 与协议

- TLS 采用成熟库（优先复用 Rustls 或受审查的等效实现），提供 TLS 1.3 / 1.2 按策略启用、ALPN、SNI、证书轮换、客户端认证。
- HTTP/1.0/1.1：增量 parser、chunked、keep-alive、pipeline 规则、request smuggling 防护。
- HTTP/2：HPACK/Huffman、streams、flow control、GOAWAY、RST_STREAM、priority 防御、rapid reset/frames flood 限制。
- HTTP/3：QUIC/UDP 复杂度很高，后续作为库构建；首版不因 H3 拖累网络 Runtime 验证。
- WebSocket：握手、mask、fragmentation、ping/pong、UTF-8 验证、max payload、压缩限制。
- TCP/UDP：通用字节流或报文接口；协议层绝不在统一 Actor mailbox 中无限堆积。

### 9.5 具体 benchmark 套件

- TCP echo：C=100/200/400/800/2000；消息大小 16B/256B/4KB/64KB；记录 PPS、GB/s、p99。
- HTTP/1.1：`/hello`（框架固定开销）+ JSON encode/decode + body echo + TLS + 静态文件；与 Erlang/Go/Rust 的**等语义**实现对照。
- HTTP/2：多路并发 streams、headers 大小、流控、rapid reset 防护，不能只和 HTTP/1.1 的 hello 比总 QPS。
- Windows：至少记录 CPU、网卡、线程数、I/O shard、Completion 批量大小、内核版本与 IOCP 配置；Linux 同时记录 epoll/io_uring 路径。
- 正确性指标永远优先：零错误、零乱序/重复处理、可控内存、无连接泄漏，再比较吞吐。

---

### 9.6 I/O 完成线程、Buffer 和线程局部状态

#### 9.6.1 调度线程与 I/O 完成线程不必一一对应

- IOCP 支持从一个或多个线程拉取完成；**不是**必须每个 Worker 配一个 completion port。首版先实现 `IoShard` 独立队列 + Actor wake，按配置扫描 shards/线程并通过 benchmark 选择。
- Linux epoll fd 与连接 slot 的注册/注销由拥有者管理；`fd` 可能重用，事件必须关联 generation token。`EPOLLONESHOT` 重臂协议、关闭竞态和半关闭必须测。
- IO buffer 要明确 `PinnedBuffer` 生命周期：调用 cancel **不等于**立即可复用，直到该操作终止/完成状态被消费。
- Timer/Network 请求取消与 Actor 死亡并行发生时，IO 完成回调仍可能迟到；所有 handle 都带 generation 防 ABA。
- TLS record 分片、Write batching、背压与大 Response 流式消费要以真实 workloads 测量，而非仅以裸 TCP echo 比较。

#### 9.6.2 ABI/线程本地状态的限制

不能让动态加载的 guest DLL 在未知 worker 的线程本地状态中留下悬空析构器、线程退出回调。若库创建线程或 TLS 对象，必须登记、join/unregister 后才允许 unload；不可确认时设置 `unload_policy=never`。

---

### 9.7 I/O 请求生命周期的可验证不变量

| 状态 | 保留内容 | 安全释放条件 |
|---|---|---|
| Created | socket capability、buffer token | 尚未提交可直接 Drop |
| Submitted | OVERLAPPED / OS token、PinnedBuffer、OpToken、Actor generation | completion 确认或 OS 明确保证已结束 |
| CancelRequested | 原提交资源全部仍被 pin | 收到最终 completion/明确确认结束 |
| Completed | 完成状态入 Runtime 内存队列，不直接进入业务回调 | 消费 completion，释放对 buffer/socket 的内核引用 |
| Delivered/Dropped | 业务事件已经交付或被取消 | Runtime 的持久引用与 guard 全部清零 |

Windows `CancelIoEx()` 只发出取消请求，并不代表已完成；对于已经完成的操作可能返回 `ERROR_NOT_FOUND`，也可能最终正常完成。Linux epoll fd 关闭与 fd 复用必须通过 `{slot,generation}` 防止迟到事件作用于新连接。所有 Buffer 管理、错误路径与取消都按一条 invariant 审核：**内核可能访问的内存必须仍然有效且不可移动**。

## 10. `.arb` 单文件应用包格式（交付机制，不是核心创新）

### 10.1 总体原则

**构建/发布是一个完整文件，装载和执行可以是多个内部代码单元；发布完整性和运行中版本转换是两种不同事务。** 首版支持单平台文件，后续支持 fat bundle（多个目标架构代码 slice）。所有偏移、长度、段数量和压缩展开比例必须在读取任何数据之前做边界校验。

**v2.1 定位纠正（ADR-016）**：上一版把本节称为“关键创新点”是不准确的。**带签名的、内容寻址的分段容器是成熟工程**——OCI 镜像、.NET single-file、jpackage、SquashFS、asar、WASM component 都已有等价形态；真正的差异化在 §11（版本化 CodeImage + 静默点状态迁移 + 双版本 Schema 适配）。因此本节的定位调整为：

| 原则 | 含义 |
|---|---|
| 容器语言中立 | 扩展名 `.arb`（**A**pplication **R**elease **B**undle）不绑定 ucell：Runtime 同样应能装载以 Rust/C 直接构建的 release（§0.2.1 的 S0 阶段正是这种用法） |
| 字节规范延后冻结 | 只有在 Loader 语义（§11）稳定后才冻结 Header/Canonical CBOR 的字节布局；提前冻结会把不确定性固化成兼容包袱 |
| 语义优先 | 先保证“验签 → 装载 → 版本注册 → 回滚”这条链路正确，再优化压缩率、去重与装载速度 |
| 不追求格式自研 | 优先复用成熟的 canonical CBOR / zstd / Ed25519 实现，减少自研解析器的攻击面 |

**magic 与命名**：Header magic 为 8 字节 `ARBBNDL1`（v1 起固定），不包含语言名，避免生态扩展时再次改名。

### 10.2 文件布局草案

```text
+--------------------+
| ARB Header         |  magic/version/flags/manifest_offset/index_offset
+--------------------+
| Canonical Manifest |  app/target/runtime ABI/dependencies/capabilities
+--------------------+
| Module Index       |  module_id, code_slice_id, schema hashes, dependencies
+--------------------+
| Code Slice(s)      |  PE/COFF image / ELF image / relocatable objects
+--------------------+
| Type & State Meta  |  TypeId/SchemaId/field layout/migration entries
+--------------------+
| Resource Table     |  config, assets, templates, cert refs, embedded files
+--------------------+
| Content Chunks     |  hash-addressed, optionally zstd-compressed payloads
+--------------------+
| Signature Footer   |  key-id / alg / signature over canonical signed body
+--------------------+
```

文件可能较大，不依赖把整个包一次复制进内存。索引与 Manifest 单独读取，块数据按 offset 惰性访问、验证哈希后装载或解压。资源文件可以保持只读虚拟路径 `bundle://resources/path`，需要提供真实文件路径给 OS/native 库时才释放到版本化资源缓存。

### 10.3 Header / Index 的字段规范（建议）

| 字段 | 类型 | 约束 |
|---|---|---|
| `magic` | `[u8;8]` | 固定 `ARBBNDL1`（示意） |
| `format_major/minor` | `u16/u16` | 不支持 major 立即拒绝 |
| `header_size` | `u32` | 限制最大值与对齐 |
| `flags` | `u64` | 未知 mandatory bit 拒绝 |
| `file_size` | `u64` | 必须与实际文件匹配 |
| `manifest_offset/len` | `u64/u64` | 整数加法检查溢出 |
| `index_offset/len` | `u64/u64` | 段不能越界或意外交叉 |
| `digest` | 32 bytes | 整体或 canonical signed payload hash |
| `signature_offset/len` | `u64/u64` | 不允许自包含签名语义歧义 |

容器元数据使用明确**小端**字节序；所有 `offset + len` 使用检查溢出的运算；单个字符串、表项、段数、嵌套深度、总解压量、单资源上限均可配置且默认有限。实际 Header 字节布局通过 RFC/黄金测试冻结，上表只是结构要求。

### 10.4 Manifest 示例

```toml
format = 1
app = "game-server"
version = "2.3.0"
release_id = "sha256:..."
runtime_abi = "1.2"
target = "x86_64-pc-windows-msvc"
entry = "game.main"

[upgrade]
from = ["2.2.x"]
policy = "per_actor_safe_point"
max_old_versions = 3
migration_timeout_ms = 30000

[resources]
mode = "versioned_read_only"

[security]
signature_required = true
key_id = "prod-release-2026"
```

`release_id` 根据规范化内容的 hash 而不是随意字符串产生；每个版本包不可变。将 `runtime_abi` 与 `state_schema_version` 分开，避免“应用版本号相同”被错误地当作 ABI 兼容证明。

### 10.5 打包、签名与供应链安全

- 编译器输出模块 hash、依赖 hash、编译器版本、target triple、ABI hash、Schema hash。
- Bundle Builder 去重、归一化排序、可选 zstd 压缩、计算 SHA-256（规范化内容），使用 Ed25519 等受认可算法的成熟实现签名。
- 签名作用域覆盖 Header 规范化字段、Manifest、索引和全部内容块 hash，避免只签 Manifest 却可调包资源的漏洞。
- Runtime 使用预设 trust store 验证签名和允许的发布者、版本回退策略；测试环境允许显式 `--allow-unsigned`，生产默认禁止。
- 可维护 SBOM、依赖锁文件及可复现构建记录；不把私钥或明文长期凭据直接打包进应用资源。
- zip/slip/symlink/path traversal、巨量展开、重叠块、重复 key、资源覆盖、大小整数溢出都需要拒绝或安全处理。

### 10.6 代码加载方案比较与阶段选择

| 路线 | 单文件交付 | 原生可执行 | 跨平台成本 | 性能/升级粒度 | 采用 |
|---|---|---|---|---|---|
| `.arb` 包含完整 `.dll/.so`，按版本解缓存后 OS Loader | 是 | 是 | 低 | 版本镜像级；可共享包内资源 | **MVP** |
| `.arb` 含 relocatable objects，LLVM ORC/JITLink | 是 | 是 | 中高 | 模块/对象级装载；需研究 COFF 完整能力 | **M2 候选** |
| 自写 PE/ELF 内存装载 | 是 | 是 | 极高 | 细粒度可控，但异常/TLS/重定位风险大 | 不优先 |
| 所有工作负载强制只走解释执行 | 是 | 否（或 JIT） | 中 | 不满足原生常态路径的性能目标 | 不作为唯一路线；1.0 同时提供 §15.3.1 的动态执行入口 |
| 完整应用独立进程替换 + Socket 接管 | 可以 | 是 | 中 | 可靠隔离，Actor 内存状态迁移较复杂 | Runtime 核心升级备选 |

### 10.7 Windows/Linux 初版安全落盘策略

`cache/{app}/{release_id}/{target}/{image_hash}/code.dll|code.so`：先写临时文件、`fsync`/flush、校验 hash、原子重命名、目录权限严格；目录与文件名不包含用户输入路径片段，DLL/SO 使用**绝对路径**加载，限定依赖库搜索路径。旧版本文件即使 OS 不允许覆盖或删除，也不影响新版本加载；GC 时记录 pending-delete 并后续重试。

**限制**：基于单个大动态库的首版，虽然包索引能判断哪些模块改变，但 OS Loader 通常仍会映射新的完整代码镜像；要真正按模块增量装载并跨版本重用机器码，必须等后续模块化对象装载支持落地。

---

### 10.8 ARB 规范化编码、签名、缓存与防 TOCTOU

#### 10.8.1 容器规范必须冻结的未决项

- `ARB v1` 允许的最大 Header/Manifest/Index/Chunk 数、字节和压缩比；所有限制必须由 fuzz 触发真实拒绝。
- 规范化编码（Canonical CBOR 或自定义固定布局）需固定字段排序、重复字段拒绝和 Unicode 规范；`TOML` 更适合作为人类输入配置，不直接等同规范化签名二进制。
- `release_id` 的求值范围不得与自身产生循环：例如先定义 canonical unsigned payload，计算 `ContentRoot`，再把哈希写入 Manifest/签名 Footer；必须规定哪几个字节不参加哪一次 hash。
- `chunk` 内容哈希与索引签名需要自洽，不允许二次解析不同字段得到不同结果；使用 fuzz 验证 verifier 与 loader 解析一致。
- `resources` 读取 API：`bundle.open(path)`, `bundle.read(path)`, `bundle.version()`；路径采用 `/` 分隔符，拒绝 `..`、NUL、绝对路径和重名大小写冲突。
- 单文件交付与单文件 OS 进程执行是不同能力。MVP 明确是 `ucell runtime` + `app.arb`，若需要独立 EXE 则未来实现嵌入式 launcher。

#### 10.8.2 防 TOCTOU 与缓存替换攻击

1. 下载到进程专用 staging 目录、拒绝符号链接、显式权限与配额。
2. 先完整校验签名/索引/内容哈希，再将每个代码片段以内容地址命名。
3. 通过安全的目录句柄/创建选项创建缓存文件，避免校验之后路径被另一个用户替换。
4. Flush 文件内容，并根据平台能力同步目录/原子 rename；处理 Windows 占用和重试。
5. `LoadLibraryExW`/`dlopen` 只传受控绝对路径；校验依赖 DLL/SO 搜索规则，限制搜索目录。
6. 缓存清理按已打开句柄和版本引用决定，不因为新包同名覆盖旧镜像。

#### 10.8.3 可重现发布与密钥管理

- 构建过程使用 pinned 编译器、目标三元组、链接器和依赖锁、固定时间戳策略；Windows PDB、Linux BuildID 应有脱敏且可对应的唯一标识。
- 离线验签 trust store 与发布签名 key 分开；密钥轮换与撤销、最小版本回滚阻断、紧急授权回退策略独立成 RFC。
- 包应产生 SPDX/CycloneDX SBOM（选择其一作为主格式）与 provenance，签名与下载链路可审计。

---

### 10.9 `ARB v1` 唯一规范化签名方案（建议冻结）

为了避免 `release_id` 与签名自引用，**永远不对含自身签名结果的整文件直接求哈希并把值写回同一字段**。建议定义如下顺序：

1. 把 `manifest_core`（不含 `release_id` 与任何签名）、`section_index` 和各 chunk 的 **未压缩内容 SHA-256 和存储块字节 SHA-256** 按确定字段顺序编码为 canonical CBOR；禁止 duplicate key、无穷小数表示、非规范整数编码和未知 mandatory feature。
2. 计算 `ContentRoot = SHA256("ARB-v1-CONTENT\0" || CanonicalManifestCore || CanonicalSectionIndex || OrderedChunkDescriptors)`。每个 descriptor 含类型、id、未压缩长度、压缩长度、编码算法、logical_hash（解压后）、stored_hash（磁盘实际存储字节），并确保索引中没有别名/重叠或未签段。
3. `ReleaseId = hex(ContentRoot)`；写入非自引用固定字段。签名记录用 `Ed25519` 对 `"ARB-v1-RELEASE\0" || ContentRoot || CanonicalEnvelopeFields` 签名，其中 EnvelopeFields 至少包括容器主版本、目标平台、宿主 ABI、key-id、算法和防回滚 release_counter。
4. 保存 **唯一** SignatureRecord；验证端解析一次，同时验证 stored_hash 与 logical_hash，验证字节范围覆盖完整文件中全部可执行/资源块，禁止未认证尾随字节、重复签名字段与未知格式扩展；在签名验证通过前绝不执行 `module_init` 或解包可执行内容到可加载路径。
5. 同一 `ReleaseId` 对应相同内容 root；修改资源、可执行镜像或 manifest 都改变 root。发布签名可以改变而内容 ID 不变；版本进度/签名轮换通过 trust policy 与 release_counter 独立管理。

**注意**：以上是完整方案的签名信息流，而非冻结字节级规范。Header 固定字节偏移、Canonical CBOR profile、字段 ID、签名 alg whitelist、chunk payload/hash 关系必须由 `arb-format.md` 的十六进制 golden fixtures 冻结。不要在语言设计文档中假装一个示意表已等于可互操作格式。

**加载缓存的安全边界**：在专属 staging 目录先完成签名及全部内容校验；将镜像以内容地址复制到权限受限的只读版本目录，重新验证实际加载的最终映像及依赖路径，锁定目录访问权限以防 TOCTOU；Linux 使用受控 `dlopen()`，Windows 使用绝对路径的 `LoadLibraryExW` 与受限 DLL 搜索规则。`inspect` 绝不执行包中代码。

**配额**：必须有限制 `manifest/index/chunk count/单 chunk 解压/总解压/最大字符串长度/嵌套深度/压缩比/临时磁盘空间`，默认为保守值并可通过可信运维配置调整；不能由包本身无限放宽。攻击者可控的路径与符号链接必须在解析和落盘时被拒绝。

## 11. 热更新系统（最重要的系统规格）

### 11.1 基础语义

每个 `CodeVersion` 是一个**不可变应用版本快照**：函数入口、类型元数据、资源快照、消息协议、状态迁移器、平台代码镜像、依赖关系。Actor 持有版本句柄。新代码发布后，**默认入口**一次切到新版，但存活 Actor 只能在安全点升级。多个版本并存是设计能力而不是无限保留承诺。

### 11.2 为什么单纯原子交换函数指针不够

即便新函数地址已发布，也可能仍有线程提前加载旧地址但尚未进入旧函数；旧代码还有返回地址、回调、函数闭包、定时器、TLS、静态变量或 FFI 注册。必须把调用入口读取、执行、回调及卸载纳入保护周期。**Atomic pointer swap 只能解决入口切换，不解决代码生命周期与状态布局兼容性。**

### 11.3 版本注册与数据结构

```rust
struct CodeVersion {
    release: ReleaseId,
    abi: RuntimeAbiId,
    image: LoadedImageHandle,
    entry_table: EntryTable,
    schema_registry: SchemaRegistry,
    resources: Arc<ResourceSnapshot>,
    dependencies: Vec<ReleaseDependency>,
    migration_graph: MigrationGraph,
    status: Atomic<VersionStatus>, // Prepared, Active, Draining, Retired
    // lifetime protected by strong handles AND execution epochs
}

struct AppCodeRegistry {
    active: AtomicVersionHandle,        // 逻辑原子发布（实现需防 UAF）
    retained: VersionMap<ReleaseId, Arc<CodeVersion>>,
}
```

**不能把 `AtomicPtr<CodeVersion>` 的裸 `load` 与另一个线程释放对象拼在一起**；可采用锁/Arc-swap 类 API、Hazard Pointer 或 Epoch Guard，统一审计。`CodeVersion` 无法卸载时应报告保留原因，而不是粗暴调用 FreeLibrary/dlclose。

### 11.4 升级状态机

```text
Discover → Verify → Prepare → Stage → Preflight → Activate
                                              │
                                              ▼
                                     Migrate existing actors
                                              │
                             ┌────────────────┴───────────────┐
                             ▼                                ▼
                          Commit                            Abort
                             │                                │
                             ▼                                ▼
                  Drain old versions                  Preserve / Rollback
                             │
                             ▼
                          Reclaim
```

| 状态 | 具体操作 | 失败时动作 |
|---|---|---|
| Discover | 发现新 `.arb`/命令指定路径；创建发布事务 ID | 不影响运行 |
| Verify | 签名、hash、段大小、runtime ABI、target、权限检查 | 拒绝包并记录原因 |
| Prepare | 解包/装载代码、链接符号、创建版本对象，不执行外部副作用 | 卸载未发布映像 |
| Stage | 建立只读资源快照、迁移器、协议兼容矩阵 | 保留旧版 |
| Preflight | 运行只读/隔离 smoke checks、迁移可行性统计、容量预算 | 不 Activate |
| Activate | 原子切换**新请求/新 Actor 默认版本**，生成发布 Epoch | 新代码不可用则退回旧默认入口 |
| Migrate | 在 Actor handler 消息边界执行迁移并切版本 | 单 Actor 保持旧状态/版本或隔离，按策略决策 |
| Commit | 达到发布健康门槛并完成既定迁移策略 | 可能进入受限回滚，视副作用而定 |
| Reclaim | 无执行/回调/资源引用后，释放代码和旧资源 | 延迟回收，不能强制 UAF |

### 11.5 Actor 迁移算法（概念伪代码）

```rust
fn try_upgrade_actor(actor: &mut Actor, target: &CodeVersion) -> UpgradeOutcome {
    assert!(actor.is_at_upgrade_boundary());
    if actor.version.release == target.release { return AlreadyCurrent; }
    let plan = find_migration_path(actor.version.schema(), target.schema())?;
    let new_state = plan.migrate_in_isolated_budget(&actor.state)?;
    plan.validate(&new_state)?;

    // 底层以 Actor 排他拥有权执行；commit 之前原状态保持有效。
    let old_state = actor.swap_state_and_version(new_state, target.strong_handle());
    release_old_state_after_safe_commit(old_state);
    Upgraded
}
```

关键：`migrate` 应从旧状态构造新状态，不能原地破坏旧状态后再报告失败；若迁移内存巨大，可使用 copy-on-write/分阶段 shadow state，但必须定义明确的不可见部分更新机制。**首版仅允许不存在正在挂起的旧版 handler continuation 且 Actor 位于消息/处理事务边界时进行迁移。**Actor 迁移时暂缓其普通 mailbox dispatch；Timeout/Control 请求可标记，但不能并行修改其业务状态。旧状态的析构器必须在旧版代码仍处于保活状态下调用；资源句柄应留在 Runtime 持有的资源表中，详见第 11.11 章。

### 11.6 版本切换粒度对比

| 粒度 | 优点 | 缺点 | 决策 |
|---|---|---|---|
| 每次函数调用查询全局函数表 | 任何下一次调用都可获得新版本 | 版本混用与 inlining 优化受限 | 只对插件/显式动态 API 使用 |
| 每个模块版本单独切换 | 更灵活、较小迁移范围 | 跨模块 ABI 组合爆炸 | 未来配合依赖图限定 |
| **每个 Actor 绑定应用代码快照** | handler 内可直接调用/内联、版本一致 | Actor 迁移存在分批窗口 | **主要运行语义** |
| 整进程 Stop-the-world 全部切换 | 一致性直观 | 长时间阻塞与失败复杂 | 只允许显式维护窗口 |
| 原地改写机器指令 | 理论上常态路径开销低 | 多核指令同步、异常信息、权限复杂 | 不作为默认 |

### 11.7 多版本与回收策略

- `max_retained_versions` 为资源预算，不等于“超过数目立即杀死 Actor”。超预算先阻止发布或触发有界 drain；超时按运维策略重启滞留 Actor。
- `ExecutionGuard` 覆盖从读取入口地址到函数返回、挂起时必要的 continuation 引用、回调注册；进入 FFI 的插件必须显式登记版本生命期。
- 回收条件：`active_entry != V`、`actor_refs == 0`、`execution_hazards == 0`、`callbacks == 0`、`owned_resources == 0`，再等待 Epoch Grace Period，然后安全卸载/删除缓存。
- Windows `FreeLibrary`/Linux `dlclose` 不能替代上述检查：OS loader 只知道映像引用，不能判断业务代码是否还会通过裸指针访问。
- 旧代码可能含静态析构/线程局部状态，卸载行为须在平台测试中验证；无法安全卸载的 native 插件采用 process-lifetime 保留或隔离子进程。

**v2.1 补充：长跑服务的驻留预算与“发版节奏”约束（ADR-017/019）**。本节前五条都只说“不能为了卸载制造 UAF”，是正确的一侧；但缺少另一侧——**长期不回收的代价必须被量化并封顶**，否则目标场景（游戏服连续运行数月、按周发版）会出现 RSS 与映像映射数单调增长：

| 项 | 规定 |
|---|---|
| 映像驻留成本 | 每个驻留 release = 一个完整原生代码镜像 + 一份资源快照 + 一份 schema 注册表；必须实测单版本常驻字节数并写入容量模型 |
| 稳态上限 | 2 个 release（§7.8），超限拒绝 Activate，不做“尽力保留” |
| 驻留预算 | `retained_image_bytes`、`retained_resource_bytes` 纳入 Runtime 预算层级（§6.9.1），与 Actor 预算同源统计 |
| 发版节奏公式 | `N_驻留 ≈ ceil(发版间隔 / drain 时间)`；若计算值 > 2，必须优先缩短 drain（迁移 deadline、重启滞留 Actor），而不是放宽上限 |
| 兜底机制 | 明确允许“滚动重启”作为回收手段，并在运维文档中给出触达条件；不得把“永不重启 + 永不卸载”同时作为设计目标 |
| 必测证据 | 72h soak + 连续 100 次发版后：映像数、RSS 斜率、句柄数、pending-delete 队列长度的曲线（§16.5 G5/G9） |

### 11.8 回滚的四种层级

1. **发布前失败**：尚未 Activate，直接卸载新版本，旧版完全不受影响。
2. **默认路由回滚**：已 Activate 但旧 Actor 尚未迁移，切回默认入口；新版已启动的 Actor 需单独处理。
3. **状态可逆回滚**：通过 reverse migration 或保留 old state snapshot，确保数据能恢复，且新消息协议兼容。
4. **存在不可逆副作用**：数据库写入、外部支付、跨节点消息等不能仅靠换回代码撤销；需要补偿操作、Expand/Contract Schema、业务幂等与发布隔离，可能只能前滚修复。

### 11.9 分布式发布的升级一致性

本地 `Activate` 原子，不代表集群所有节点同一时刻切换。默认采用**分批滚动发布、双版本协议兼容**；对必须全局同步的规则可设置 Epoch/Barrier：先全部节点 `Prepare`、停止启动新事务、等待 fence epoch、生效后解除阻塞。该流程涉及可用性与一致性权衡，不保证网络分区下零停机强一致切换。

### 11.10 热更新测试矩阵（必须覆盖）

| 场景 | 注入点 | 正确结果 |
|---|---|---|
| V1→V2 普通业务升级 | Actor 空闲或消息结束 | 状态正确迁移，Socket 保持 |
| 旧 handler 正在执行 | 业务循环中途发布 | 不强行换栈；在安全边界升级 |
| Pending RPC / Timer | 回复刚到、超时竞态 | 关联正确，不丢唤醒、不重复完成 |
| 新包校验失败 | signature/hash/offset | 旧版继续运行，拒绝加载 |
| 资源更新成功、代码装载失败 | Prepare | 未发布任何混合状态 |
| 状态转换抛错 | Migrate | 单 Actor 保留旧版/按策略隔离 |
| 第 3/4 个版本发布 | 前两个旧版仍执行 | 不发生 UAF，不强制 purge |
| 网络长连接 | 每秒高流量时发布 | 连接不因代码升级自动中断 |
| native callback | 持有旧版函数指针 | 旧镜像保持；清除后才能卸载 |
| 回滚与数据库版本不兼容 | Schema 已收缩 | 拒绝不安全回滚或走补偿路径 |
| Windows 文件被占用 | DLL 缓存清理 | 不影响当前装载和后续升级 |
| 资源包恶意路径或炸弹 | Verify/Stage | 拒绝且内存/磁盘开销有界 |

---

### 11.11 CodeImage、析构器、回调与资源生命周期

#### 11.11.1 分离三种版本与两种所有权

- `AppRelease`：不可变包版本。包含模块、依赖、配置与资源快照。
- `CodeImage`：实际 DLL/SO 或目标对象、函数表与编译器生成的 **drop glue**。
- `StateSchema`：Actor 业务状态字段布局及编解码、迁移函数。
- `RuntimeOwnedResource`：Socket/Timer/PendingRPC/IO buffer；仅 Runtime 可以销毁其内部资源对象。
- `CodeOwnedValue`：闭包、trait-object/vtable、编译器生成的复杂结构及析构器；**不能在包含析构器的代码镜像卸载后再析构**。

早期草案 `CodeVersion` 的 strong handle/epoch 设计不够：**持久对象是否含旧版 drop glue、注册回调与异常展开信息**必须成为显式版本引用来源。

#### 11.11.2 提供真正可实现的 ABI 对象头

```c
/* 新拟议的最小 ABI 结构；实际定稿需含填充、对齐和大小检查 */
typedef struct UcellOpaqueActor UcellOpaqueActor;
typedef struct UcellOpaqueVersion UcellOpaqueVersion;
typedef struct UcellOpaqueResource UcellOpaqueResource;
typedef struct {
    uint32_t abi_major;
    uint32_t abi_minor;
    uint32_t struct_size;
    uint32_t feature_bits;
    void* opaque_runtime;
} UcellHostApi;

typedef struct {
    uint32_t abi_major;
    uint32_t abi_minor;
    uint32_t struct_size;
    uint32_t reserved;
    int32_t (*module_init)(const UcellHostApi*, UcellOpaqueVersion*);
    int32_t (*actor_resume)(UcellOpaqueActor*, void*, uint32_t);
    void (*actor_state_drop)(void*, uint64_t schema_id);
    int32_t (*actor_state_migrate)(uint64_t, const void*, void*);
    void (*module_fini)(UcellOpaqueVersion*);
} UcellGuestExports;
```

*仅示意接口设计，不能直接作为冻结 ABI*。实现时要进一步规定 `panic=abort`/unwind、宿主回调不得从 guest 跨入非兼容异常、指针 lifetime、固定宽度整数、错误缓冲区与长度、字节序、重定位依赖。生产 ABI 最好使用**句柄与回调表**，避免新版本直接读取 Rust Runtime 的私有布局。

#### 11.11.3 升级期间的代码引用守卫来源

`CodeImage` 必须追踪：

| 来源 | 释放条件 |
|---|---|
| 正在执行的 V1 handler/native stack | 栈返回，execution guard 离开 |
| V1 continuation 的 resume/destroy 地址 | 完成或受控取消，执行旧版 destroy |
| V1 编译生成的 state destructor/trait vtable | 旧对象完全迁移或在旧版代码仍有效时销毁 |
| FFI callback、第三方注册线程、TLS cleanup | 注销 + 确认没有可能在途回调 |
| Runtime 定时器/资源的业务闭包 | Timer 取消/执行完成 + 释放闭包 |
| Socket 的 Runtime-owned handle | 不依赖旧 DLL；Socket 本身可继续持有 |
| 资源快照 `ResourceSnapshot` | 所有使用旧资源的逻辑事务结束 |
| 崩溃栈展开/调试帧相关元数据 | 不再有活动栈帧，平台卸载规则允许 |

**释放顺序**：迁移构造新 state → 验证 → 原子提交新 state + CodeVersion → 使用**旧版本析构器**释放旧 state → 释放旧引用 → 等待读取入口的 grace period → 平台 unload。若不能确定安全性，改为永久保留本次进程生命周期，报告 `RetainedDueToUnknownReferences`，绝不冒险卸载。

#### 11.11.4 原生 loader 的额外限制

- Linux：ELF 符号可见性、`RTLD_LOCAL`、`RTLD_NOW`、RPATH/RUNPATH 与构造器必须控制，不能假设 `dlclose()` 保证立即解除所有映射；也不能默许多个版本的全局符号互相绑定。
- Windows：对每个版本使用唯一绝对路径；DLL 搜索路径限制、运行时库/CRT 一致性、依赖 DLL 冲突、`DllMain` 禁止复杂阻塞操作；`FreeLibrary` 的模块引用计数**不追踪业务层裸函数指针**。
- 任何版本内含 `thread_local`、全局单例、native 背景线程或未可撤销外部注册，必须声明 `unload_policy = never | drain | safe`，MVP 默认保守。
- 不允许跨版本自由释放不同分配器创建的裸对象：要么统一用 Runtime allocator 与运行时 deleter，要么由创建版本提供绑定的 destroy 回调。

#### 11.11.5 升级峰值内存预算公式

```text
Peak ≈ RuntimePermanent + Resident(V1) + Prepared(V2)
       + StateV1 + ShadowStateV2 + SharedBuffers
       + ResourceV1/V2 + InflightIO + SafetyMargin
```

Prepare 前根据旧状态数量与估计迁移成本算预算，无法满足时拒绝升级或控制批次，避免大量 Actor 并行复制状态造成 OOM。升级速率按 Actor 数、字节数、每秒 CPU、p99 延迟及后台压力双限流。

---

### 11.12 强类型状态迁移：跨版本不可直接传裸 `State*`

早期伪代码 `target.migrate(&actor.state)` 只能被视为逻辑描述；V2 代码**不能直接按自己的原生布局解引用 V1 对象**。正式 M0 采用 `旧版生成快照 → 独立 canonical state codec → 新版解析/升级 → 校验 → 单次切换`。具体实现：

```text
Actor Quiescent(V1, state_v1)
  → pin(V1.CodeImage, V1.StateDescriptor)
  → V1.encode_state_to_canonical(&state_v1, bounds)  // 可失败，不消耗旧状态
  → hold Runtime-owned ResourceHandles (socket/timer IDs, generation)
  → V2.decode_and_migrate(snapshot, v1_schema_id)    // 生成新布局
  → V2.validate(state_v2) + resource capability/ownership check
  → acquire_actor_exclusive_commit_token
  → atomic_publish(ActorExecutionContext{code: V2, state: state_v2, resources: handles})
  → under V1 guard: V1.drop_state(state_v1)
  → release V1 guard after any other V1 callbacks/closures have finished
```

**Commit 线性化点**是发布整份 `ActorExecutionContext` 句柄（代码版本 + state + schema + 资源能力），不是分别改两个全局指针。提交前任何错误均丢弃新 state 并保留旧 actor；提交后的 `drop` 不允许悄悄撤回 commit，必须记录释放失败，必要时延迟回收或隔离资源。迁移期间仍允许 Runtime 接收并排队消息，但不能让第二个 Worker 运行该 Actor。

**无损 resource transfer**：Socket/Timer/PendingRPC 的真正所有者是 Runtime 的 generation-checked 表；V1/V2 只持有稳定句柄。对不可转移的 native 资源，迁移必须显式拒绝、等待释放或要求重启。Actor 私有复杂对象不能因结构字段名字相同而默认跨版 memcpy。

**升级失败策略**：`remain_on_v1 | pause_and_report | supervised_restart` 三选一，必须在 manifest 中显式定义；进程持续服务不等于所有 actor 都升级成功。升级进度分布、滞留原因、版本驻留容量和迁移内存预算需可观测。`rollback` 只在 reverse migrator、双版本消息/持久数据兼容和外部副作用允许时开放。

## 12. 分布式 Actor、目录与集群

**原生段内恢复与公平调度增量（2026-11-15）**：保持普通 fn/on、request/receive 和隐式挂起。LLVM 计算检查点最多 16 个 MIR 操作，宿主保存段内 PC/逻辑寄存器/前驱及显式 helper 父栈，量子耗尽让出、总预算和期限不重置。周期探测注入队列，单 worker 持续计算时后来提交的其他 Actor 请求仍能完成；Owned/Phi/多输出/递归、工作线程迁移、取消及失败不发布候选均有定向覆盖。同源码 TCP/常驻长计算及 24 项库级定向通过，无性能基准或全量测试。仍为宿主续延与原生计算的组合，单个 bulk 操作不抢占、同 Actor 不重入；完整 Guest ABI/远程常驻/热更新、Linux/跨机/内存工具与性能验收继续后置。[本批记录](原生Actor段内恢复与公平调度-2026-11-15.md)。

**错误传播与复杂挂起表达式增量（2026-11-15）**：普通 fn/on、request/receive 和隐式挂起保持。Result/Option ? 在源返回类型下展开，Actor 先处理传播再包装回复/候选状态；聚合字面量、字段/索引/切片、稳定嵌套目标与集合变更参数可挂起，保留顺序/短路/单次下标和先验证后 RHS。原源码类型/效果/所有权先检查，展开后再查。现有 .cer TCP、坏帧、常驻七请求及精确表达式在受管/原生两条路径通过，26 项库级定向通过，无性能基准或全量测试。Err/None 为正常业务返回，资源先关闭/停止再传播；故障/取消才丢弃未完成候选。带挂起/? 的推导式、间接调用、借用跨挂起及原内联布局边界继续保留，完整 1.0 未完成。[本批记录](错误传播与复杂挂起表达式-2026-11-15.md)、[语义和边界](../language/错误传播与复杂挂起表达式.md)。

**挂起推导式与函数值增量（2026-11-16）**：普通 fn/on、request/receive 和隐式挂起保持。列表/Map/Binary 的生成器、筛选、输出可挂起及传播 ?，多生成器/嵌套/循环条件保持顺序；Fn<参数...,返回> 与 fn_ref(具名函数) 经封闭类型分派接入参数/返回、局部、字段/Actor 状态和集合调用，模块按词法绑定与原可见性解析。三模块批量 JSON Actor 服务在受管/原生两条路径通过，坏批次不写状态、后续请求继续，Binary 导出可挂起；26 项库级定向与四个 CLI 场景通过，无性能基准或全量测试。闭包、泛型 Fn、交互 Shell 函数值持久保存及跨版本 ABI 待补，原有借用/布局/预算约束保持；完整 1.0 未完成。[本批记录](挂起推导式与函数值-2026-11-16.md)、[语义边界](../language/挂起推导式与函数值.md)。

**闭包捕获、泛型函数值与 Shell 会话增量（2026-11-16）**：新增 fn_ref(function,captures...) 显式按值绑定前缀参数，环境可逃逸、跨挂起及进入 Actor 状态；泛型引用按具体 Fn 上下文/捕获实例化，泛型高阶参数、返回值及 ? 类型提示贯通。Shell 在当前进程内保留真实函数值与环境，不重放创建；兼容重定义/reload 使用新代码与原捕获值，不兼容/运行故障保持旧状态，新增目标按身份调整嵌套标签，drop/reset 回收元数据。普通 fn/on、request/receive 与隐式挂起保持，多文件配置 Actor 同源受管/原生及十次 Shell 提交通过，23 项库级定向通过，无性能基准或全量测试。匿名函数字面量、共享可变/借用捕获、递归环境、原生 Shell、跨版本/节点 ABI 及热更新兼容仍待补或验收，原布局/预算保持，完整 1.0 未完成。[开发记录](闭包捕获泛型函数值与Shell会话-2026-11-16.md)、[语义](../language/闭包捕获与Shell会话保留.md)。

**匿名函数与共享可变捕获增量（2026-11-16）**：新增 fn[capture:Type=expr](parameter:Type)->Type{body}，支持显式捕获、泛型、模块与 Shell 会话保留；函数身份不含创建时捕获值，内部 helper 隐藏并随存活引用清理。Shared<T> 具体载荷用 cell Actor 维护，new/get/set/swap/受检 add/close 沿 try_request/receive 隐式挂起；读取为快照，累加溢出返回业务 Err 并保持值和 cell 存活。Creator 退出后两个 Worker 共用计数回调，同源受管/原生验证总计 7；18 项定向及八个新旧 CLI 场景通过，无性能基准或全量测试。Shared 显式关闭、占现有 Actor 容量，不做最后引用自动关闭；Shell cell、泛型 Shared<T>、共享内存及跨版本/节点/热更新兼容后置，原布局和预算保持，完整 1.0 未完成。[开发记录](匿名函数与共享可变捕获-2026-11-16.md)、[接口边界](../language/匿名函数与共享可变捕获.md)。

**Shell Shared 后端与资源清理增量（2026-11-16）**：受管 Shell 接通真实 cell Actor、跨命令共享捕获、容器/闭包/cell 内容根图追踪；最后别名、故障/取消/超时/容量失败及 reset/结束清理，--check 不创建 VM。模块 reload 保留原 cell，不兼容载荷拒绝替换；cell 执行和内容接入提交预算，? 参数的 unit 挂起调用展开修复。32 项库级定向及九个新旧 CLI 场景通过，无性能基准或全量测试。普通服务仍显式 close/运行域退出清理，自动跨 Actor 回收、泛型 Shared<T>、共享内存、原生 Shell 及跨版本/节点兼容继续后续。[开发记录](ShellShared后端与资源清理-2026-11-16.md)、[接口边界](../architecture/runtime/ShellShared后端与资源清理.md)。

**普通服务 Shared 跨 Actor 自动回收增量（2026-11-16）**：本地 Catalog 服务组接通状态、排队参数、SSA/helper/异步帧、Ref 回复与监督重启参数的根图；跨 Actor 交接保持能力保留，最后根、故障/取消/退出及无根 Ref/cell 循环清理。长期回合释放 150 个 cell，宿主 Call/receiver/Lease 接回复生命周期；目录切换前启用保留，发布封口期间暂停收集。同源受管/LLVM 原生常驻各八请求通过，30 项定向及七个 CLI 场景通过，无性能基准或全量测试。显式 close 保留，跨节点 Shared、泛型载荷、共享内存实现、原生 Shell 和完整跨版本/节点能力 ABI 继续后续，完整 1.0 未完成。[开发记录](服务Shared跨Actor自动回收-2026-11-16.md)、[生命周期](../architecture/services/服务Shared跨Actor自动回收.md)。

**泛型 Shared 载荷增量（2026-11-16）**：普通泛型函数可操作 Shared<T>，先建立真实 Actor/标准库签名供推断，再单态化泛型函数与闭包，最后展开具体 cell 协议，保持 request/receive 和隐式挂起。支持 String、Vec/Map/Binary/数组、具体用户类型、Fn、ActorRef 与嵌套 Shared；写入移动、读取快照、受检累加及本地自动回收保持。多文件泛型库把 Shared<Document> 的读取回调交给持有者，创建者退出后仍可读取；Shell 加载/重载保留 cell。43 项定向、六个 CLI 场景通过，两份同源示例均受管/LLVM 原生执行，fallback=false；无性能基准或全量测试。泛型 struct/enum/Actor 声明、共享内存、Shared 跨节点/独立版本 ABI、原生 Shell 仍待补，完整 1.0 未完成。[开发记录](泛型Shared载荷-2026-11-16.md)、[语义边界](../language/泛型Shared载荷.md)。

**泛型 struct/enum/Actor 增量（2026-11-16）**：声明支持类型参数与 Scalar/Integer/Bool，封闭程序内按具体类型生成字段/枚举/Actor 消息与状态；泛型函数的工厂、返回值、模式、嵌套 Shared/Fn 和挂起接通。三文件 Repository 同时使用 Json/u64，直接 serve/run --actor "Holder<String>" 入口及 Shell 实例来源恢复/存活布局保护已补。88 项不同库级定向及 11 个 CLI 场景通过，多文件和常驻服务同源受管/LLVM 原生执行，fallback=false；无性能基准或全量测试。独立编译/跨版本泛型 ABI、trait、递归堆 ADT、原生热更新/原生 Shell 和集中平台验收仍待补，完整 1.0 未完成。[开发记录](泛型类型与Actor-2026-11-16.md)、[语义与边界](../language/泛型类型与Actor.md)。

**trait 级 where 与 supertrait 增量（2026-11-16）**：新增父接口/声明级条件、继承方法及关联类型、菱形原声明去重、同名歧义和循环/父前提检查。父接口独立 impl，静态调用保留原声明者，泛型默认方法/闭包、多文件和 Shell 元数据及兼容更新贯通。五文件记录服务通过单一 ServiceCodec 约束获得 Decode/CodecInfo/Item 校验能力，受管/原生常驻、Shell 嵌套回调 reload 及同步 AOT 已执行；75 项不同库级定向、14 个 CLI/AOT 场景通过，无原生回退，无性能基准或全量测试。泛型继承投影需由参数或匹配父实现确定；dyn/GAT/完全限定投影、独立方法泛型及独立 ABI、平台集中验收后续，完整 1.0 未完成。下文旧 supertrait/trait 级 where 待办以本批范围为准。[开发记录](trait级where与supertrait-2026-11-16.md)、[语义边界](../language/trait级where与supertrait.md)。

**where 与关联类型等式增量（2026-11-16）**：新增函数/struct/enum/Actor/impl where、参数/投影/聚合谓词和 Trait<Item=Type> 命名等式，贯通模块解析、名义身份核对、RHS 参数推断、impl Self 与关联类型声明契约。默认方法/闭包/Fn 和 Shell 保留/重载、约束收紧原子拒绝接通。五文件 JSON 服务含类型化 Snapshot/Count/错误保留，受管/原生常驻与同步 AOT 已执行；66 项不同库级定向、14 个 CLI/AOT 场景通过，无原生回退，无性能基准或全量测试。trait 级 where/supertrait、完全限定投影、GAT/dyn/独立方法泛型、独立 ABI 及集中平台验收仍后续；完整 1.0 未完成。下文旧 where/关联等式待办以本批为准。[开发记录](where与关联类型等式约束-2026-11-16.md)、[语义范围](../language/where与关联类型等式约束.md)。

**trait 关联类型与多约束增量（2026-11-16）**：新增关联类型声明/定义、Self::Item/T::Item、关联约束及 T:A+B，编译期投影解析与逐项证明；接入默认方法、泛型实现、函数/名义类型/Actor、闭包/Fn、Heap schema 及 Shell 重载/活跃布局保护。四文件 JSON 记录服务、同源受管/原生常驻、类型化快照和同步 AOT 已执行；56 项不同库级定向、13 个 CLI/AOT 场景通过，无原生回退，无性能基准或全量测试。where、关联等式约束、完全限定投影、GAT、dyn、独立泛型 ABI 和集中平台验收后续，完整 1.0 未完成。下文旧关联类型/多约束待办以本批为准。[开发记录](trait关联类型与多约束-2026-11-16.md)、[语义范围](../language/trait关联类型与多约束.md)。

**递归堆类型与静态 trait 增量（2026-11-16）**：新增 Heap<T>/heap_new/heap_unbox，打断递归布局，采用带类型描述的有界 Owned 节点编码；支持数据载荷及 Shared<Heap<T>>，不隐藏能力或代码引用。新增 trait/impl/Self、默认方法、泛型 impl 和函数/名义类型/Actor 约束，静态分派、检查签名/完整性/结构重叠和循环证明，方法沿 request/receive 和隐式挂起运行。多文件 JSON 递归列表求和、常驻错误恢复、Shell 保留/重载/布局保护及同步 LLVM AOT 实际执行；96 项不同定向、13 个 CLI/AOT 场景通过，原生段 fallback=false，无性能基准或全量测试。Heap 初版含复制，后续收口表示和成本；dyn 对象、关联类型、where/多约束、独立编译/跨版本 ABI、原生热更新/Shell 及平台集中验收仍待补，完整 1.0 未完成。[开发记录](递归堆类型与静态trait-2026-11-16.md)、[语义与边界](../language/递归堆类型与静态trait.md)。

**当前开发顺序调整（2026-11-14，进展更新至 2026-11-16）**：继续 .cer 完整服务主线，不扩展发布包装。前批 TCP、文本/JSON/DNS、同步 LLVM、多文件 Actor、启动参数/控制权/停机、操作超时/Ref 等待和监督连接池保留。本批修正 select 的源码接口：统一普通 fn/on、request/receive 与隐式挂起，select(refs,timeout) 只选就绪不消费/取消；函数分支支持普通/同步函数，任务便利形式保持作用域清理。新示例不要求 async/await，旧显式语法仅兼容。原生 Owned 计算段已补有界 print 捕获和本地常驻 serve，一次构建 DLL 后连续请求保留状态/重建预算；同源码受管/原生 TCP、各六次常驻请求、17 项定向、原生配额/输出/错误恢复、旧 codec/连接池场景通过，无性能基准或全量测试。本批已补宿主 PC/逻辑值/helper 栈的 LLVM 检查点恢复和就绪队列周期探测（24 项定向及服务场景通过，无性能基准或全量测试），后续已补 ? 跨挂起、复杂目标、挂起推导式和具名函数值；完整 Guest ABI、原生远程常驻/Shell/热更新、Shared 跨节点能力/共享内存后端、独立编译/跨版本泛型 ABI 和完整所有权继续开发（泛型 struct/enum/Actor 的封闭程序实例化已补）（匿名语法与 Shared cell 捕获已补）（显式按值捕获、泛型 Fn 与 Shell 会话内保留已补）。Linux/跨机、长稳、性能和内存工具集中验收后置，完整 1.0 未完成。见[本批记录](select隐式挂起与常驻原生Actor-2026-11-15.md)、[可运行示例](../../examples/select-service/README.md)、[当前接口](../architecture/services/通用select与原生Actor异步执行段.md)。

**2026-11-14 逻辑值校验与串行增量**：找到 VM 聚合校验中重复编码、成员 HashSet 和 Enum payload Layout Vec 的固定开销。保留完整公开类型布局检查，再递归校验逻辑值；规范字节、padding、类型目录、Ref、代际、credit、fuel、内存和取消/截止时间规则保持。最终七轮阻塞 47,811 → 50,557/s（+5.75%），默认 poll +5.09%，并相对回退前正式构建 +3.48%；本地 +43.16%，分配约 77.32 → 35.32 次/往返。小包合并试验撤回，最终运行源码仅 sum_layout 改变。57 项定向及 CLI 嵌套程序默认/System 通过，无全量测试。原矩阵大幅轮次波动仍保留，未宣称性能收口；见[结果与限制](远程Actor逻辑值校验与串行优化-2026-11-14.md)。

**2026-11-14 临时分配与跨线程缓冲增量**：新增宿主 RuntimeAllocator（≤512 字节 MiMalloc v2，大块 System，Rust 参考同步）；回包在容量充足时复用接收帧，发送准入失败恢复原正文；候选状态使用 owned materialization，小 patch 免临时索引、最多 4 个状态值栈暂存，VM 启动复用参数缓冲并保留失败恢复。分配约 81.32 → 77.32 次/往返；最终七轮阻塞 +1.20%（区间重叠），16 连接相对上一正式版 +3.26%，默认 poll -1.70%，没有显著突破串行平台。完成槽缓存与 1024 字节边界实验撤回。115 项定向与 CLI 默认/System 通过，无全量测试；见[完整测量及限制](远程Actor临时分配与跨线程缓冲优化-2026-11-14.md)。

**2026-11-14 协议等待与分配增量**：单 peer 有界非阻塞预读，空保留就绪没有事件时直接进入原 poll；小 Schema 逐次检查但不分配索引，补默认值的输出由构造保证。CLI 默认 MiMalloc v2，提供无 fast-alloc 构建回退，库不注册全局分配器；Rust 参考同步使用相同宿主策略。分配诊断约 93 → 81 次/往返；v3 多连接回退及中间样本全部保留，不作为最终结果。最终七轮阻塞 +11.90%、默认远程 +10.35%、本地 +54.07%；16 连接仍下降 2.23%，后续继续优化。94 项定向及默认/System CLI 执行通过，无全量测试。见[最终测量](远程Actor协议收发与分配优化-2026-11-14.md)。

**2026-11-14 VM 固定开销与 Release 增量**：只读二元运算及集合/字段投影借用输入，普通函数返回移交退休寄存器的值，准备封闭函数集时检查布局上限；保持运行期类型、fuel、内存、取消/deadline、代码身份与 credit。工作区 Release 启用 ThinLTO/单 codegen unit，Rust 参考同步使用，接受编译链接时间增加。233 项相关检查通过，无全量；原参数矩阵、七轮阻塞及五轮默认 Actor A/B 与独立分层探针见[记录](远程Actor固定开销与Release优化-2026-11-14.md)。

**2026-11-14 回复托管与 Ref 匹配增量**：完成对象直接持有回复 credit，省去独立 Arc；入站请求保留可重试共享托管。Ref 表使用 Entry 保留重复拒绝和移除前完整校验。单条提交栈数组方案五轮阻塞吞吐 -1.75%、p99 升高，已撤回。最终同参数矩阵、A/B 和轮换补充独立归档；62 项 RPC/Reactor 定向及相关 Release 示例构建通过，无全量测试。见[记录](远程Actor回复托管与单条提交优化-2026-11-14.md)。

**2026-11-14 阻塞接收边界与回执复用增量**：计数接收声明、try-lock 回退与绝对预算；协作接收目标就绪后完整消费当前 read 再返回，下一次有界处理保留 readiness。VM 每 slice 复用函数 Arc，类型帧单缓冲编码，每生产者复用同步批量回执，预算/custody 先释放再通知，保持原协议和 partial 语义。最终五轮原 poll 远程 +2.97%、阻塞 API +2.44%，本地基本持平；单连接对回退前构建 15 轮 p99 111.5 → 107.0µs，全部不利样本保留，区间重叠，本次未再现持续回退。原矩阵串行波动明显（ucell 27,702.70/s），另存轮换补充（阻塞 41,418.37/s、Rust 简化 TCP 78,294.72/s），不替换原矩阵。103 项定向及 CLI 构建通过，无全量测试；请求提交、Ref/credit 与 poll 波动仍需继续定位。见[设计](../architecture/network/远程Actor阻塞等待与批量回执复用.md)与[完整测量](远程Actor阻塞路径与单连接尾延迟优化-2026-11-14.md)。

**2026-11-14 结果等待、VM 与编码增量**：标量直接类型校验、规范 Reader、删除重复编码/请求二次哈希，保留 checksum 和 wire bytes；新增消费式 Pending::wait，单请求阻塞宿主驱动返回 I/O，多请求回退 Condvar。原 poll 接口五轮配对远程 +3.03%、本地 +6.44%；新阻塞接口同 exe 独立对照 +10.14%，不混入原三语言矩阵。原矩阵 ucell 34,332.98/s、Rust 简化 TCP 77,447.93/s。98 项相关检查及 CLI 构建通过，无全量测试；网络吞吐基本持平，单连接 p99 仍需观察。见[设计](../architecture/network/远程Actor结果等待与规范编码.md)与[完整测量](远程Actor结果等待与VM编码优化-2026-11-14.md)。

**2026-11-14 串行协作接收增量**：业务线程临时驱动单 peer 串行协议接收，1ms 空闲宽限后后台接管，流水线退回后台批量路径；补齐锁内队列复查、显式 Reactor 关闭与公告边沿通知。最终五轮串行 30,810.49 → 32,856.33/s（+6.64%），p99 62.5 → 56.4µs；单连接流水线基本持平。同源探针业务队列 unpark 约 5.5 万 → 0；正式 ucell 32,090.20/s、Rust 简化 TCP 76,597.89/s，客户端唤醒与 VM/协议仍有差距。56 项定向和 CLI 构建通过，无全量测试。见[设计](../architecture/network/远程Actor协作接收.md)与[完整测量](远程Actor协作接收与串行调用优化-2026-11-14.md)。

**2026-11-14 交接与唤醒增量**：专用有界接收队列、锁外定向通知、完成提示与取消清理、共享节点名、合并发送绑定校验、内嵌单条帧与回执。最终新旧配对单连接 +4.48%、16 连接 +3.10%；远程动态 Actor 五轮仅 +0.33%、基本持平，不能声称串行 Rust 差距明显缩小。原矩阵 ucell 31,069.45/s、Rust 简化 TCP 76,584.02/s，实际唤醒及完整调用链仍需继续优化。52 项定向和 CLI 构建通过，未跑全量。见[实现](../architecture/network/远程Actor有界交接与唤醒.md)与[完整测量](远程Actor交接唤醒与请求开销优化-2026-11-14.md)。

**2026-11-14 接收与生命周期增量**：完整帧立即分派协议工作，合并租约/心跳/credit 锁并在锁外入队；出队代际检查保留。取消与结果共用单次完成对象，删除写回执共享锁包装和固定帧头临时 Vec。最终新旧 A/B 远程动态 Actor +5.64%、单连接 echo +10.70%、16 连接 +22.13%；单连接相对回退前构建 +11.28%，回退已收回。原三语言矩阵中 ucell 远程 30,197.73/s、Rust 简化 TCP 76,519.37/s，接收交接/完整协议与 VM 仍需继续优化。44 项定向和 CLI 构建通过，未跑全量。见[实现](../architecture/network/远程Actor接收分派与完成对象.md)与[完整测量](远程Actor接收与生命周期优化-2026-11-14.md)。

**2026-11-14 空闲连接写增量**：串行且无在途写入的小帧在提交线程尝试一次非阻塞 TCP 写，剩余字节/拥塞仍交 Reactor；传输 guard、锁外完成及精确部分失败保持顺序和不重放。移除重复 packet 编码与每次 gather-write 描述符分配。同负载三语言复测远程 ucell 28,510.74/s、Rust 简化 TCP 76,442.00/s、Erlang 手写 distribution 27,228.69/s、gen_server 19,814.44/s；16 peer echo 320,052.39/s。35 项定向及 CLI 构建通过，无全量测试。原生加法隔离诊断确认剩余接收分派/协议与 VM 均需继续优化；见[完整记录](远程Actor空闲写优化-2026-11-14.md)与[实现](../architecture/network/远程Actor空闲连接非阻塞写.md)。

**2026-11-14 远程交接优化**：保持 Actor TCP v6 和握手认证/窗口，加入空闲串行管线异步直提交、精确完成回调与累计 credit 合并；并发流水线保持原有有界批量，不在 Reactor 执行 Handler。旧/新 Release 交替三轮，远程 Counter 中位 12,815.29 → 23,571.72/s（1.84×），p99 170.0 → 104.6µs；完整三语言复测 ucell 23,220.08/s，16 peer 网络 echo 305,804.70/s。单连接矩阵仍有波动，额外配对结果与所有边界均在[记录](远程Actor线程交接与MIR优化-2026-11-14.md)。41 项定向和 13 项 CLI 静态通过，未跑全量/跨机/Linux/长稳；完整 1.0 继续。

**2026-11-13 当前 D1 实现与性能增量**：主数据面为原生 Actor TCP v6 / hello v3，Cookie 仅在握手及 nonce 确认阶段认证，业务不再逐帧 HMAC，也不重复包装 Message。原有 Ref/credit/故障/控制能力保留。本机正式复测 24 组 × 3 次，16 peer / 1KiB / 每 peer window8 网络 echo 为 295,528.14/s；动态远程 Actor 为 11,656.66/s、波动明显，瓶颈未收口。42 项定向库级和 13 项 CLI 静态通过，跨机/Linux/长稳及全量仍后置。[完整记录](动态Actor与原生TCP优化-2026-11-13.md)。下列同日 v5 增量是原实现记录，当前传输策略以本章“传输范围调整”条款为准。

**2026-11-13 节点 Reactor 增量**：RPC socket 交给共享非阻塞 Mio owner；原每 peer 读线程删除，逻辑生产/维护线程暂保留。接通独占交接、不可复用 token、固定期限/分轮推进/准确部分写回执，发送 payload 移交及接收 allocation 复用；Cookie 明文 TCP、v5、credit/Ref/重连语义不变。17 项定向库级、13 项 CLI 静态与相关编译通过，完整平台/性能验收仍后置；控制面合并、内层复制及新类型热更新继续。见[说明](../architecture/network/节点共享Reactor与缓冲区移交.md)，下列“正式 Reactor 待开发”按本子集更新。

**2026-11-13 最新 D1 进度**：UCELRPC5 在 Cookie 明文 TCP、重连/credit/monitor/link 上接入签名远程创建与 owner-node 进程组。接收端先验证预安装 resource-only 源码包、显式白名单/信任 key/counter 下限及 release pin；Init Ok(true) 后才发布独立实例，停止/退出撤销导出及组成员，断线保留活实例并可重查默认组。支持多入口 VM 共享节点的精确回调/根绑定；没有远程源码上传、任意 PID、复制 pg 或持久计数器最高水位。编译、13 项定向库级与 13 项 CLI 静态通过；全量、CER 多进程、跨机/Linux/性能验收仍后置。正式 Reactor、新类型状态/异步帧热更新和工具链继续。详见[说明](../architecture/network/签名远程创建与进程组.md)与[记录](签名远程创建与进程组-2026-11-13.md)。本章以下保留历史范围，旧待办/协议版本以此为准。

### 12.1 逐步交付而非“自动透明分布式”

- **D0**：单节点 Actor，Actor ID 中带 node UUID、local slot、generation。
- **D1**：固定节点成员配置、跨节点 `send/call`、共享 Cookie 认证的明文 TCP 直连、超时、断线、协议版本；TLS/mTLS 为可选传输能力，不作为可信内网直连的前置依赖。
- **D2**：动态 membership、Actor Directory、分区迁移、主节点所有权租约。
- **D3**：持久 Actor、重启恢复、跨节点接管、故障一致性策略。

### 12.2 Actor 地址与防旧主

```text
ActorRef = { logical_id, incarnation/generation, route_hint }
Directory(logical_id) -> { node, incarnation, owner_epoch }
```

不能只用 `Node + Pid` 做业务永久标识。同一仍运行节点的网络重连更换 connection_id，保留 NodeId/incarnation；进程重启则生成新的 NodeId/incarnation，旧连接和旧 Actor 地址不可复用。外部持久化/共享资源的主权切换另需单调 fencing token，并由存储层检查，不能把随机实例身份或内存会话编号当作持久化主权证明。

### 12.3 Node Protocol

- Handshake：协议版本、节点身份、共享 Cookie 双向证明、功能能力、最大帧大小、可选 TLS/mTLS、压缩算法。
- Frame：`length | type | flags | correlation_id | actor_ref | schema_id | payload | checksum(optional)`；在 TCP/TLS 上长度上限和反序列化深度严格限制。
- 发送：bounded per-peer outbound queues、心跳、流控窗口、指数退避重连。
- 默认消息保证：**at-most-once attempt / best effort**，不默许自动重试非幂等调用；需要重试由 `RetryPolicy + IdempotencyKey` 显式表达。
- 对端断开后的调用结果可以是 `UnknownOutcome`：请求可能已执行但回复丢失，客户端需要幂等验证或查询。

**2026-11-13 传输范围调整**：可信内网使用 Cookie 握手认证 + 明文 TCP，节点发现只提供地址，业务消息由节点直接传输；跨机器明文直连不等待 TLS 实现。Cookie 不发送原始密钥，仅在 hello 与双方新 nonce 的发起方确认阶段做 HMAC，不对业务逐帧认证，也不复刻旧 MD5 握手。当前为原生 Actor TCP v6 / hello v3，移除重复 Message 包装及其 tag；Ref/credit/会话栅栏/重连及既有控制能力保留，无业务自动重放，不依赖外部 RPC 框架。Rust 的历史 rpc API 名称保留兼容，节点两端必须同时更新。明文流不提供加密或逐条防篡改；需要保密时显式选择 TLS/mTLS，禁止自动降级。Cookie 模式、跨机监听/通告/发现已接入，跨机验收仍后置。本机 24 组 × 3 次定向复测及完整边界见[性能记录](动态Actor与原生TCP优化-2026-11-13.md)、[实现说明](../architecture/network/动态Actor准备缓存与原生TCP.md)，不将网络 echo 成绩当作动态 Actor 吞吐。

**主传输选型**：1.0 固定内网节点采用 TCP 长连接，QUIC 暂不进入默认节点数据面。标准 QUIC 内置 TLS 与应用数据包保护，不提供标准的明文模式；多流丢包隔离/路径迁移等优势留给后续有明确需求的场景评估。当前优先推进有界批量/聚集写、减少编码复制、Reactor 与事件唤醒、背压及大消息调度；多通道必须保持 Actor 信号的顺序与因果契约。选型依据及后续基准指标见[分布式传输说明](../architecture/network/分布式节点与发现.md)，尚未运行 TCP/QUIC 性能对比。

**2026-11-13 重连与流控实现进度**：UCELRPC3 接请求/回复双 credit、接收 custody、有界 gather batch 与逐帧故障前缀；管理线程按原角色、短绝对期限和抖动退避重建连接。相同活节点保留身份/端口/根状态/导出，新 connection_id 隔离旧请求、旧引用和旧额度，serve-node 等待重连，不重放业务。默认滚动窗口仅在 RPC 独占接管时替代原 transport 累计额度；正式 Reactor、source 监视、远程 monitor/link/spawn/进程组与集中验收继续推进。见[说明](../architecture/network/节点重连流控与批量发送.md)。

### 12.4 目录与共识方案比较

| 方案 | 优点 | 缺点 | 适用 |
|---|---|---|---|
| Static route / hash shard | 简单、高性能 | 变更/故障恢复人工较多 | MVP |
| Gossip / eventual directory | 可扩展、易传播 | 分区期间可能路由过期 | 非强一致服务发现 |
| Raft/etcd 风格一致目录 | 防并发 owner、单调 epoch | 运维/延迟/多数派要求 | 主 Actor 所有权登记 |
| 所有消息经中心代理 | 路由简单 | 性能瓶颈与单点风险 | 小规模原型，不作为通用最终方案 |

**推荐**：高频消息不经中心目录；Directory 只用于解析和变更 owner；Gateway/发送端缓存 `ActorRef → node`，接收端校验 generation/owner epoch。控制面与数据面分离。

### 12.5 集群广播与群聊

群聊发送不是每条消息都遍历在线用户和服务器。可采用 `GroupOwner` + 按 Gateway/Shard 聚合订阅的 `FanoutService`：先将消息写入持久日志或定义的消息存储，再按在线 Gateway 批量分发；离线用户由持久信箱/消息同步处理。对超大群采用分层 fanout、延迟队列与流量限制。

### 12.6 节点迁移、持久性与灾难恢复

Actor 迁移不是直接 memcpy 其堆和原生栈。需要在可暂停边界生成版本化 State Snapshot、阻断旧 owner 写入、分配新 owner epoch、在目标节点恢复状态并接管队列。跨节点 in-flight 请求需要去重/查询结果，不能假设零丢失。分布式恢复和本地热更新共用 Schema/Migration 描述，但采用不同的故障事务。

---

### 12.7 持久 Actor 与故障恢复的独立契约

**先前示例“Deposit(100) 返回成功后 gold 不丢”仅在**进程仍存活、热更新过程不中断**的条件下成立。若要承诺进程崩溃后不丢，必须另做持久性协议。热代码替换不是持久化。**

#### 12.7.1 业务 Actor 的三种存储等级

| 等级 | 机制 | 保证 |
|---|---|---|
| Ephemeral | 纯内存 state | Actor 退出/进程重启可能丢失 |
| Snapshot | 周期性持久化 state 快照 | 最多恢复到最近一个成功快照，取决于重放日志 |
| Durable | 本地或外部事务日志 + 幂等命令 ID + checkpoint | 已提交事务按持久存储契约恢复；未决结果有 UnknownOutcome |

#### 12.7.2 对玩家余额/道具等敏感状态的建议

- `Deposit(cmd_id, amount)`：先按业务事务策略写入持久日志/DB，再以定义的线性化点返回成功。
- Actor 重启通过 `load_snapshot + replay_events` 恢复；重复 `cmd_id` 不能重复加币。
- 热更新迁移要读取持久 schema；旧代码/数据库的 Expand/Contract 兼容窗口不能提前结束。
- 将数据库的唯一约束、版本/epoch 校验与 Actor 内存状态一致性设计成显式协议。

#### 12.7.3 新增验收

运行中热更新无丢数据、Runtime 进程 crash/restart、系统断电故障模拟、DB 提交成功但回复丢失、Actor 重放重复命令、跨节点接管：分别给出预期语义，而不是统一写“不丢消息”。

---

### 12.8 Actor 状态恢复与代码热更新的职责分界

**热更新**是同一 Runtime 进程中的旧状态 → 新状态（通常不写持久日志）。**持久恢复**是在 Actor/进程/节点故障后，从数据库或 WAL 恢复到明确的已提交点。两个操作不能共享“成功”一词却具有不同保证。

建议接口：`EphemeralActor`, `CheckpointedActor`, `DurableActor`；只有后两类使用 `snapshot_schema` 与恢复器。Durable 模式的业务调用在回复 `Committed` 前，先确保数据库事务或有声明持久化语义的日志完成。重复 command id 由唯一索引或去重表防止双执行；存储层 owner_epoch 对跨节点抢占提供 fencing。数据库 schema 必须采用 Expand→Backfill→Contract，并且仅在没有旧使用者时 Contract。

## 13. 标准库、数据访问、FFI 与生态

### 13.1 标准库最小清单

| 模块 | API/能力 | 优先级 |
|---|---|---|
| `core` | Option/Result、集合、字符串、错误、时间、算术 | P0 |
| `actor` | spawn/send/call/receive/monitor/link/inspect | P0/P1 |
| `supervisor` | 重启树、生命周期、重启统计 | P1 |
| `async` | scope/task/join/select/cancel/timeout | P1 |
| `net` | TCP/UDP、DNS、TLS、地址、超时 | P2 |
| `http` | HTTP/1.1 server/client、路由、Header/Body | P2 |
| `ws` | WebSocket | P2 |
| `http2` | HTTP/2 server/client | P3 |
| `fs` | 文件、目录、资源包虚拟文件系统 | P2 |
| `codec` | JSON、CBOR、Schema Codec、压缩 | P2 |
| `log/metrics/trace` | 结构化日志、指标、追踪 | P1 |
| `db.postgres` | 连接池、事务、批量读写、prepared statements | P3 |
| `db.mysql` | 可选插件 | P3+ |
| `cache` | Redis 等外部缓存接口 | P3+ |
| `crypto` | Hash、随机数、签名、TLS 验证（封装成熟库） | P2 |
| `upgrade` | 版本、迁移、兼容性、发布状态 | P2/P3 |

### 13.2 FFI 设计

| FFI 方式 | 性能 | 故障隔离 | 适用 |
|---|---|---|---|
| `extern "C"` 直接 native 调用 | 最低调用开销 | 差（崩溃影响 Runtime） | 信任且短耗时的 C/Rust 原生库 |
| Blocking FFI pool | 额外调度成本 | 阻塞隔离较好，但不防内存破坏 | 文件/第三方同步 API |
| 外部子进程 + IPC | 较高调用成本 | 最好 | 不可信、高风险、需隔离 ABI 的插件 |
| WASM sandbox | 中等，受引擎与 Host API 影响 | 可控内存/权限 | 用户扩展、脚本与配置执行 |

FFI 默认不能跨语言异常边界 unwind；Rust panic/外部异常规则必须严格遵守选定 ABI。FFI 输入要显式长度、所有权、对齐和生命周期；可变共享内存要有同步契约。原生 FFI 导出必须登记版本句柄，卸载前清理回调和后台线程。

### 13.3 Erlang 生态互操作

优先通过 `Port`/标准 TCP/HTTP/gRPC/自定义二进制协议集成现有 Erlang 服务；如有必要提供 Erlang External Term Format 编解码，但仍需独立实现协议版本与安全边界。**不能宣称新 Runtime 可以直接在 BEAM 内运行 BEAM Actor 或共享 Erlang ETS 堆**。跨节点互操作必须按明确网络协议接入。

### 13.4 项目包管理

- `ucell.toml` 描述语言版本、依赖、runtime_abi、features、target、资源路径、upgrade policy。
- `ucell.lock` 固定依赖 hash 和编译环境；包签名与信任策略可配置。
- 支持私有 Git/Gitea registry，源码包与构建产物分离，依赖审查、离线构建与镜像缓存。
- 标准库公共 API 使用稳定语义版本，破坏性 ABI 变化必须显式升级说明。

### 13.5 生态与标准库来源策略（ADR-020，v2.1 新增）

上一版只给了 §13.1 的“最小清单 + 优先级”，没有回答一个决定项目成败的问题：**这些库用什么写、从哪来、谁维护**。一门新语言的第一批用户拿不到 HTTP 客户端、TLS、Postgres 驱动、JSON、指标导出时，语言本身毫无价值。因此在动工前必须选定来源策略，而不是逐项硬写：

| 策略 | 做法 | 成本 | 适用 |
|---|---|---|---|
| **S-A 绑定桥接（推荐默认）** | 用 Rust 实现能力层（TLS/HTTP/DB/序列化/日志），通过 `runtime_abi_v1` 的句柄 + 回调表暴露给 ucell；ucell 侧提供 thin wrapper（签名、错误映射、类型安全） | 低～中；需要在 ABI 里设计稳定的“能力表” | TLS、HTTP/2、DB 驱动、压缩、加密、系统调用 |
| **S-B 纯 ucell 实现** | 直接用 ucell 写库 | 高（每个库数人月），且早期编译器不稳会放大成本 | 只用于必须体现语言特性的核心库（Actor、Supervisor、异步、集合、Schema codec） |
| **S-C 生成绑定** | 由 IDL/C 头自动生成 ucell 侧声明 | 中；需要绑定生成器与 ABI diff 校验 | 稳定 C ABI 的第三方库 |

**必须遵守的边界**：

- 桥接层不得把 Rust 私有类型、非 `repr(C)` 结构和生命周期语义泄漏进 ucell ABI（§3.2、§11.11.2）。
- 每个桥接能力必须声明 `suspend_safe` / `blocking` / `unwind_safe` 属性，否则按 §5.6.2 拒绝在挂起点使用。
- 桥接层的版本与 Runtime `runtime_abi` 绑定；跨版本升级时，桥接层属于 Runtime 的一部分，**不参与** released 应用代码的热迁移。
- 结论：把“生态可用度”当成一个独立工作流与门禁项（§16.5 G10），而不是散落在 stdlib 优先级表里。

## 14. 安全模型、资源隔离与可信部署

### 14.1 威胁模型

| 威胁来源 | 攻击/事故样例 | 防护 |
|---|---|---|
| 外部网络 | 超长报文、HTTP smuggling、frame flood、慢连接 | 长度限制、增量解析、限速、超时、背压、模糊测试 |
| 恶意/损坏的 `.arb` | 伪造偏移、重复签名字段、资源解压炸弹 | 有界 Parser、签名和 hash 验证、分段校验、路径规范化 |
| 发布供应链 | 伪造新版本、签名密钥泄漏、回滚攻击 | 多密钥信任库、key rotation、最小权限、release policy |
| native 代码 | 未定义行为、越界、错误 ABI、恶意 DLL 初始化 | 只允许可信签名/审核代码；高风险插件走进程隔离 |
| 业务 Actor | 无限循环、无界邮箱、内存打爆 | 安全点预算、邮箱/内存配额、supervisor 限流 |
| 跨节点 | 重放、伪造 ActorRef、旧主继续写入 | mTLS、nonce/session、epoch fencing、授权检查 |
| 配置/赛季数据 | 不匹配 Schema、资源偷换 | 资源版本快照、Schema 校验、绑定 release id |
| 运维 API | 未授权执行 upgrade/rollback | 独立管理端口、RBAC、审核日志、双人审批可选 |

**不可忽视**：如果 `.arb` 中包含可执行原生机器码，签名不是沙箱；已签名但有漏洞或被恶意签名者提交的代码仍拥有 Runtime 进程权限。真正隔离非可信代码必须采用独立进程、WASM 沙箱或 OS 权限隔离。

### 14.2 安全原则

- 默认不允许未签名生产包；不可仅通过嵌入包内的公钥验证包本身。
- 不允许普通业务 Actor 直接读取信任密钥或调用 Upgrade Coordinator 管理 API。
- `unsafe` 代码与 FFI 在代码审核中单独标注，尽可能集中为少量封装模块。
- 操作系统代码页遵循 W^X（可写/可执行互斥）理念；使用系统 Loader 时不要绕过内存权限。
- 不将证书私钥和数据库密码明文长期固化到 `.arb`；使用环境密钥源、OS secret store 或受管理配置。
- `ucell inspect-bundle` 应仅解析元数据且不执行其中任何代码。
- Runtime、升级器和网络解析器使用 cargo-fuzz/libFuzzer 等开展持续模糊测试。

### 14.3 限额与熔断默认值

应为 Actor 数量、Mailbox 字节数、单消息大小、Pending RPC 数量、Timer 数量、解压总量、FFI 调用并发、网络发送缓冲、单发布保留版本数提供**有限且可配置**默认值。所有限额触发有确定的返回错误和可观测指标；不能静默丢弃有可靠性要求的消息。

---

### 14.4 受控故障、运行时陷阱与 FFI 隔离

#### 14.4.1 区分业务错误、受控陷阱、原生内存破坏

| 场景 | 能否保证只终止 Actor | 建议策略 |
|---|---|---|
| `Result::Err` | 可以 | 正常返回，不触发 supervisor |
| 编译器生成的类型化 `panic/abort_actor` | 在受控 handler 边界且栈清理正确时可以 | `ActorFailed` → Supervisor |
| 语言整数溢出/边界检查失败 | 如果定义为受控 trap 可以 | 捕获后安全终止当前 Actor |
| FFI 越界/UAF/数据竞争 | **不能** | 进程级故障隔离、审计 unsafe |
| OS signal/访问冲突 | **不能通用保证** | 生产默认进程崩溃/诊断，不试图在未知堆损坏后继续 |
| Rust Runtime panic | 不应自动等同 Actor panic | 明确宿主内部 bug 等级，避免跨 ABI unwind |

#### 14.4.2 错误传播与监督树约定

- 明确 `normal/shutdown/failure/bug/kill` 分类与 Monitor/Link 传播；普通 Result 错误不隐式终止 Actor。
- 进程内热代码可由可信签名加载，但安全隔离由语言规则与受控边界保证，`unsafe` 例外按严重度处理；不提供“任何原生故障都被 Actor 隔离”的承诺。
- 在 `actor_resume` ABI 边界禁止未经约定的异常穿透；Windows/Linux 需分别验证 panic runtime / LLVM unwind table 的边界；首版可以选择生成显式 `Result/Trap` 流，减少跨 ABI unwind 的复杂度。

---

### 14.5 原生代码加载的实际信任边界与不可回收插件

由于首版 `.arb` 含有 `.dll/.so`，加载器会运行平台初始化器（例如 DLL `DllMain` 或 ELF 构造器）。**签名通过仅表示发布来源可信，并不能隔离被签名代码中的漏洞。** 这也是为何包必须先验签、再加载，且生产装载权限只能授予受控运维主体。

跨版本 ABI 禁止在 V1/V2 之间共享非稳定 Rust 类型、跨版本释放未知分配器内存、把 unwinding exception 穿过 FFI 边界。`module_init()` 可发生业务逻辑但必须受生命周期/副作用约束：在 prepare 阶段应严格限制为无外部副作用的初始化，否则不具备失败后原样回退的语义。必须报告 native global constructor 的不可审计副作用风险。

对于第三方 DLL/SO 的线程、TLS、回调与静态析构无法证明已完全注销时，策略是 `unload_policy = never` 或升级插件进独立子进程。不能用一次 `FreeLibrary()`/`dlclose()` 的成功作为业务层安全证明。

## 15. 可观测性、调试与开发者体验

### 15.1 运行时指标

- `actor_count{state,supervisor}`、actor 创建/退出速度、Scheduler runnable queue 长度、worker busy/steal 比率。
- `mailbox_depth/bytes` 分位数、send reject、RPC timeout、late reply、wake-up latency。
- `io_inflight`, `io_completion_latency`, `net_bytes`, `connection_count`, `send_queue_bytes`、TLS handshake 错误。
- `code_versions_retained`, `actor_count_by_version`, `upgrade_duration_ms`, `migration_failures`, `old_code_hazards`。
- `allocator_bytes_inuse/reserved`, `actor_state_bytes`, shared buffer hold time、fragmentation。
- `node_membership`, `directory_cache_hit`, `stale_epoch_reject`, `network_retry/unknown_outcome`。

高基数 ActorId 不应默认成为 Prometheus 指标标签；细粒度 Actor 诊断通过按需 Debug API 和采样 trace。

### 15.2 追踪与性能分析

- 统一 `TraceId/SpanId` 穿透 Actor call、跨节点消息、I/O、数据库操作与升级事件。
- 结构化日志记录 `actor_id`、`supervisor_id`、`release_id`、`schema_id`、`request_id`，但必须遮蔽敏感数据。
- 支持 CPU profile、allocation profile、锁等待、调度延迟、Mailbox 热点、版本滞留原因。
- Crash report 包含可追溯 BuildId、平台符号文件定位、Actor 状态类型 ID 和最近有限事件记录。
- Debugger 显示逻辑 Actor 栈/continuation，而不是只展示 Runtime 线程栈。

### 15.3 工具链体验

| 命令（拟议） | 功能 |
|---|---|
| `ucell new name` | 创建项目 |
| `ucell fmt` | 统一格式化 |
| `ucell check` | 类型/效果/所有权检查 |
| `ucell build --release --target ...` | 原生构建 + `.arb` |
| `ucell run game.arb` | 启动 Runtime |
| `ucell run script.cer` | 直接执行源码，动态后端不要求外部 clang；1.0 计划 |
| `ucell eval "表达式或代码片段"` | 一次提交并返回求值结果；1.0 计划 |
| `ucell eval --stdin --json` | 标准输入接收源码，返回结构化结果供 AI/工具调用；1.0 计划 |
| `ucell shell` | 保留显式会话上下文的交互执行；1.0 计划 |
| `ucell test` | 单元/Actor/集成测试 |
| `ucell bench` | 性能基线和对比 |
| `ucell bundle inspect game.arb` | 读取 manifest/index/resource/schema，不执行代码 |
| `ucell bundle verify game.arb` | 内容、签名、兼容性检查 |
| `ucell upgrade prepare game-v2.arb` | 发布前装载与兼容检查 |
| `ucell upgrade activate <release-id>` | 正式发布默认版本 |
| `ucell upgrade status` | 查看 Actor 迁移、老版本引用及失败 |
| `ucell upgrade rollback <release-id>` | 请求受约束回滚 |
| `ucell inspect actor <id>` | Actor 状态/邮箱/版本诊断 |
| `ucell profile --duration ...` | 采集 Runtime 性能数据 |

工具应有 machine-readable JSON 输出、稳定错误码和取消能力，便于 CI/AI Agent 调用。

**v2.1 补充：continuation 的排障能力是 P0，不是体验加分项（ADR-021）**

上一版把“Debugger 显示逻辑 Actor 栈/continuation”写在 §15.2 的一行里。考虑到本设计的组合——stackless 状态机 + 版本 pin + 跨版本状态迁移 + 有界邮箱拒绝——排障难度显著高于普通服务；**没有逻辑栈，团队会在第一次线上事故时失去对系统的理解**。因此提升为 P0 交付物：

| 要求 | 交付标准 | 阶段 |
|---|---|---|
| 逻辑栈重建 | `ucell inspect actor <id>` 能还原“正在等什么、等谁、等了多久、属于哪个 release” | M2 |
| 崩溃可归因 | 任意 `ActorFailure` 报告包含 `schema_id`、`code_version`、`frame pc`、最近 N 条消息类型、`borrow_set`（若启用 ADR-014） | M2 |
| 升级可解释 | 每个滞留 Actor 输出滞留原因与所需 guard（§6.8.1、§11.7），不接受“未知原因”作为最终状态 | M2 |
| 词汇一致 | 日志、trace、panic 报告共用同一套 `actor_id/release_id/schema_id/request_id` 词汇（§15.2） | M2 |
| 门禁 | 上述能力缺失视为 M2 未完成，不得以“加断点就能查”替代 | §16.5 G9 |

<a id="dynamic-execution-1-0"></a>

### 15.3.1 1.0 动态执行与 AI 调用（2026-11-12 新增计划）

**2026-11-14 MIR 与远程链路增量**：Owned async 复用当前函数 pin/live-register 总账，少量 Phi 改为栈上并行转移；预算、类型、取消/截止及 CodeImage 身份检查保留。阻塞式动态服务接入节点异步直提交和批量保护，远程交替 A/B 达原来 1.84×；本地 A/B 约 20.6 万/s、基本持平，不将诊断计时下降当作本地吞吐显著提升。详见[实现](../architecture/network/远程Actor直提交与credit合并.md)与[正式结果/范围](远程Actor线程交接与MIR优化-2026-11-14.md)，新类型状态/在途帧热更新、工具链与集中验收仍继续开发。

**2026-11-13 当前动态 Actor 优化**：加载阶段准备并验证不可变 Executable，消除逐调用 Program/Plan/MIR 重验和函数克隆；阻塞 Session 执行最多 64 指令边界的空闲首片，超限/await 仍交回原调度/等待路径。保留参数形状、fuel/内存/输出/深度、取消/截止、状态提交与 CodeImage 绑定。本机同负载三次中位数由 58,139.63 升至 197,504.09/s，p99 38.7 → 8.2µs；同轮 Erlang gen_server 766,626.55/s，差距仍需继续优化。节点同步切换 Cookie 握手认证与自有 Actor TCP v6。详见[实现说明](../architecture/network/动态Actor准备缓存与原生TCP.md)和[复测/剩余瓶颈](动态Actor与原生TCP优化-2026-11-13.md)。以下按阶段保留旧源码进度；本增量不代表完整 1.0 验收。

**2026-11-13 E3 节点 Reactor 增量**：source/serve-node 默认沿用共享非阻塞 socket owner；新增 io 后端/统计元数据，--check stats 为 null、仍不启动 VM/网络。动态签名创建、多实例及 CER 调用链在新数据面下定向通过；相关库级共 17 项、CLI 静态 13 项。逻辑发送/维护、内层复制、新类型热更新与集中验收继续，见[说明](../architecture/network/节点共享Reactor与缓冲区移交.md)。

**2026-11-13 最新 E3 增量**：动态源码新增 remote_spawn/start/stop 和 remote_group_join/leave/members，返回受运行时/类型/连接隔离的 RemoteRef；serve-node 新增签名入口配置、常驻多实例执行及初始化报告，--check 验签/编译但不读取 Cookie 或启动 VM/网络。UCELRPC5，相关编译、13 项定向库级和 13 项 CLI 静态通过；不是全部 1.0 验收完成。接下来正式 Reactor/复制优化、新类型状态与在途帧热更新、工具链；详见[签名创建与进程组](../architecture/network/签名远程创建与进程组.md)。以下按时间保留原始阶段及各次增量，旧待办以本条为准。

**范围决定：直接执行源码纳入 1.0 正式交付。** AI 和开发者可以一次提交 `.cer` 文件、表达式或代码片段，取得结果或诊断，无需先执行 build、定位生成文件，再另行启动程序。以下为目标及实施进度：run/eval/stdin/JSON、serve、同步 Shell 及本地 Actor/async 与部分生命周期已有源码，尚未运行验收；完整运行时、网络/远程与热更新集成继续开发。

**执行路线**：源码仍经过解析、泛型特化、类型/效果/所有权检查和 Typed MIR 校验，之后由动态后端直接解释执行。动态执行保持强静态类型和原有语言语义，不要求用户安装外部 clang 或链接器，也不把每次生成临时 LLVM/exe 再启动的包装作为完成标准。LLVM AOT 继续承担原生构建与 `.arb` 发布；JIT、热点编译与代码缓存可以后续优化，不阻塞 1.0 动态入口。

| 1.0 交付项（源码进度见下，尚未验收） | 具体要求 |
|---|---|
| 源码运行 | `ucell run script.cer` 一次完成检查与动态执行；与 `ucell run app.arb` 区分源码和已签名发布包的加载路径 |
| 片段求值 | `ucell eval "表达式或代码片段"`；明确表达式返回、语句片段临时入口、main 返回值与进程退出码规则，结果不依赖生成临时工程 |
| 标准输入 | `ucell eval --stdin` 接收有界多行源码，支持 AI 通过管道调用，避免复杂 shell 转义 |
| 结构化结果 | `--json` 返回单个结果对象，包括成功/失败、类型化值、捕获输出、诊断和退出状态；print 内容进入输出字段，不混入协议 stdout；整数/Binary 必须无损表示。常驻 serve 使用逐行 JSON 请求报告与生命周期事件 |
| 常驻 Actor 入口 | `ucell serve FILE --actor NAME` 编译一次，逐行处理 Handler 常量调用；已提交状态与子实例跨请求保留，逐请求共享预算/截止/取消收尾，失败无法静止则关闭会话；不等同于保留词法绑定的 Shell |
| 交互会话 | `ucell shell` 支持多轮求值、查看/重置上下文；普通 eval 默认独立会话；声明和模块替换先检查后发布，执行失败不承诺回滚已发生的外部副作用 |
| 语言覆盖 | 先覆盖同步函数、String、Vec、Map、Binary、用户类型及三类推导式，随后接通模块项目、async 与 Actor；各阶段列明子集并明确诊断不支持的能力 |
| 执行控制 | 整次请求共享累计 fuel、超时/取消、调用深度、内存和输出额度；函数调用不能重置额度，大集合操作纳入预算，返回稳定的超限/取消错误 |
| 语义一致性 | 动态后端与 AOT 共用前端/MIR；检查返回值、输出、求值顺序、错误、所有权和析构的一致性，不支持的路径不得静默换语义或改调用 clang |

**首批源码（2026-11-12，未运行验收）**：新增 `ucell-nested-vm::eval`，独立验证普通函数并管理显式调用栈/返回，复用原 Actor Machine 的值操作但保持 Actor admission 原有限制；只使用纯数据 CodeImage pin，不加载原生代码。新增 `ucell-eval`，复用泛型特化、动态入口 HIR 检查、效果/所有权和 Typed MIR；`ucell/ucellc run/eval/run-project` 支持 stdin/JSON、片段尾式类型推导、四种 print 捕获及累计预算。`ucellc run-native` 保留此前自动调用 clang 的运行方式，build/build-project 仍为 AOT。

首批边界：同步闭世界函数，尚无保留绑定的 Shell、Actor/async/外部 I/O；动态 main 可返回容器/名义聚合，原生 main 的 C 入口约束仍保留。运行时限制为协作 fuel/检查点 deadline 与逻辑值内存，非 OS 沙箱/RSS 硬限制；单源码前端另有限制，语义诊断尚无精确 span 时返回空位置。API 用法及具体额度见[动态执行源码说明](../../examples/dynamic-execution/README.md)。Cargo 编译衔接与实际运行验收分开记录。

实施顺序与交付状态：

1. **E0 — 执行核（首批源码，待运行验收）**：普通函数检查/MIR、调用帧、递归上限、结果值、受控 print 和整次执行预算已接入。
2. **E1 — 单次执行入口（首批源码，待运行验收）**：run/eval/stdin 和多模块入口已接入，共用类型/所有权诊断和运行错误；同步集合/推导式复用 MIR。
3. **E2 — AI 与交互入口（部分源码）**：JSON 结果、同步/async 输出捕获、错误码已接入；--check 提供静态模式及 checkedOnly/resultType，异步输出/统计通过每次调用的 CallReport 交回，跨调用不混淆。serve 的 CER-lines/NDJSON 常驻 Actor 入口、元数据/关闭控制及只编译 --request 保留 Actor 状态。同步 Shell 的持久绑定、同步定义替换、失败提交边界、多行输入/重置和 JSON 已有并行源码，见[Shell](../guide/Shell.md)；异步交互、模块加载及独立提交布局等继续开发。
4. **E3 — 项目与运行时集成（部分源码）**：Owned Actor、async 分段/helper、Scheduler/等待/定时器与标准 I/O 已有接线；run/eval、async main/片段/调用图和独立调用报告已有源码。语言内 ActorRef<Actor> 与 await spawn/send/call、静态 Catalog 和本地控制线程接通有界多 Actor、精确类型/运行时引用栅栏、等待环拒绝与背压；动态单次入口共享 fuel/输出和总截止，处理完已接受消息后关闭组，子 Actor I/O 也检查授权。新增 resident Plan/Session 与 serve，跨请求保留 Actor 状态/子实例，串行静止边界重置报告及每请求共享配额/截止，子消息继承真实调用 options；按 ledger 清理失败请求，不能收尾则关闭会话，不回滚已提交状态/I/O。新增 self/stop 受控操作、准入封口和实例回收。监督/monitor/link、Shell、并发请求协议、远程 Actor、持久 socket/listen/accept、DNS/TLS、嵌套 await、泛型 helper 与 native Owned ABI 仍待开发，部署信号接管及新类型状态/异步帧热更新待接通。源码通过 Cargo 编译和入口静态检查，未执行程序、服务或 I/O，见[常驻服务与请求隔离](../architecture/services/常驻Actor服务与请求隔离.md)、[本地 Actor 与消息](../language/语言内本地Actor与消息调用.md)、[async 调用链](../architecture/runtime/异步调用链与输出捕获.md)及[标准库 I/O](../architecture/services/标准库异步文件与TCP.md)。

**E3 生命周期后续源码增量**：新增 ActorExit、MonitorRef 与 monitor/down/demonitor、link/unlink/exit、ChildRef 和 one-for-one 子监督，三种重启策略/每子规格窗口强度限制、父退出清理、旧引用隔离及本地 register/unregister/whereis 已接线。继续接入 trap_exit/receive_exit、ActorExitSignal 有界 FIFO、精确等待准入时消费和先取消时事件保留。源码子实例执行 Fault 退出，预算/取消保持请求帧清理；已观察/监督的 send 错误交给退出链路，call 错误仍返回调用者。serve 元数据增加生命周期统计，根异常原因保留并返回 actor_failed。以上均为编译及静态检查状态，尚未运行退出/重启；前条“监督/monitor/link 待开发”按本增量所列子集更新，组监督策略、通用 receive、启动回调/退避、远程信号与新类型热更新仍待开发，详见[生命周期说明](../architecture/runtime/Actor生命周期监视与监督.md)。

**E3 组监督源码增量（2026-11-13）**：supervision 接入 one_for_one/one_for_all/rest_for_one、固定父组滑动窗口与子规格窗口双重额度，按触发快照计算集合并整批预检；逆序关闭旧实例/子树，按序构建并统一发布替代实例，失败不发布半批。新增 child_status、terminate_child、restart_child 和 SupervisionInfo，管理重启同样计价，serve 统计区分组、批次与替代实例。新源码使用普通 on 和 Ref/receive；十个 Handler 与 Rust 嵌入仅编译/静态检查，本增量未执行重启或测试，既有集中运行记录不覆盖此增量。前述“组监督策略待开发”按此子集更新；启动/关闭回调、重启退避、远程监督与新类型热更新仍待开发，见[组监督说明](../architecture/runtime/Actor组监督与子实例管理.md)。

**E3 启动与退避源码增量（2026-11-13）**：新增 supervise_start 的类型化初始化 Handler 与保存实参，Result<bool,String> 的 Ok(true) 才开放业务准入/名字查询；child_ready、ChildInfo 与阶段计数接通启动/退避/失败等待。supervision_backoff 增加有上限指数延迟、抖动和健康重置，沿实际触发上下文累计原 ledger/deadline，启动截止与取消接入原控制路径。初始化报告投递、待重启任务及未回收实例计入逻辑 pending，取报告/关闭不会把旧输出混入后续请求。本增量仅编译及静态检查，未运行回调、重启、I/O 或测试，既有集中验证不覆盖此增量；前述“启动回调/重启退避待开发”按此子集更新，关闭回调、远程 Actor/Ref、节点故障和新类型热更新仍待开发，见[启动与退避说明](../architecture/runtime/Actor启动回调与重启退避.md)。

**E3 远程 Actor / Ref 源码增量（2026-11-13）**：新增 RemoteRef、remote/remote_request 和 node_name/nodes，远程回复复用既有 Ref/receive 邮箱；完整 Ref 与消息种类分开，地址/连接代际和精确递归类型目录一起校验，参数与返回暂拒绝所有运行时能力。节点 bootstrap 复用发现/双向握手，NodeManager 独占交出数据 lease，专用读写线程配有界队列/字节额度；VM worker 不阻塞 socket。新增 serve-node 专用常驻端点与显式 Handler 白名单，通过 typed values 直接准入，逐请求新预算/截止与静止收尾，服务输出不混入客户端报告，回复背压不重执业务。--check 不生成身份、读取 cookie、启动 VM/节点/网络。当前 CLI 固定同机显式对端，Cookie 不加密，无自动重放；Reactor、TLS/跨机、心跳/重连、远程 monitor/link/spawn/进程组及新类型热更新继续开发。工作区及相关全部目标编译、Owned Payload 与正反向静态入口通过；没有运行本批网络/服务/业务/测试，既有集中验证不覆盖此增量，见[远程 Ref 说明](../architecture/network/远程Actor与Ref请求.md)与[开发记录](远程Actor与Ref-2026-11-13.md)。前述“远程 Actor/Ref 待开发”按此子集更新。

**E3 跨机 TCP 与发送路径增量（2026-11-13）**：新增 node-listen/node-advertise/peer-discovery，分离 loopback 注册与指定对端发现；ucell-noded 显式开放远程 LOOKUP/LIST，仍拒绝远程 REGISTER，并新增无网络副作用的 --check。通配监听不直接登记，端口 0 绑定后填入真实端口，重查同时约束身份/地址/租约代际，原同机入口保留。单帧使用聚集写处理头/体与短写/中断，沿用原绝对截止和故障封口；serve-node 入站使用队列到达唤醒，尚未替换 VM 全部周期维护。跨机 IPv4/IPv6、旧入口和拒绝配置静态通过，工作区与相关全部目标编译通过；没有启动发现/节点、执行业务/测试或网络性能验收。心跳、节点事件与重连、Reactor/credit、批量收发、远程监视/链接/spawn 与新类型热更新继续开发，见[跨机说明与列表](../architecture/network/节点跨机TCP与地址发现.md)和[开发记录](跨机TCP与传输路径-2026-11-13.md)。上文固定同机限制按本增量更新。

**E3 节点心跳与维护增量（2026-11-13）**：RPC 包装升级 UCELRPC2，独立 Ping/Pong 与完整 Ref 挑战、超时、精确 session 的一次性 Up/Down 和 node_info/NodeInfo 已接入。管理线程非阻塞检测本机注册 EOF，按短 I/O 期限与上限指数延迟恢复同一 NodeIdentity/端口，不覆盖冲突条目、不重放业务。RPC 完成与新回执使用 Weak 控制句柄和合并 Wake，避免远程结果只能等待周期扫描；其他生命周期维护仍保留定期检查。resident attached_node/Session.attach_node 在 idle 和首请求门之前确认安装已有 Endpoint，serve-node Handler 可共享节点状态及已有远程请求，NDJSON 报告节点/注册事件与配置。工作区及相关全部目标编译、诊断/旧入口正向和七类拒绝静态检查通过；未运行节点、故障、业务、测试或性能验收。数据连接重建、重连退避、credit/批量/正式 Reactor、远程 monitor/link/spawn/进程组及新类型热更新仍待开发，累计会话额度仍在，完整 1.0 尚未完成。见[节点维护说明](../architecture/network/节点心跳事件与租约维护.md)及[记录](节点心跳与维护-2026-11-13.md)。

**E3 连接重建、credit 与批量增量（2026-11-13）**：UCELRPC3、请求/回复独立累计窗口与 custody、默认自动重连/角色保留/抖动退避/统一尝试截止、原地 session 替换、有界 gather batch 及完成前缀已接入。旧 Pending Drop、RemoteRef、Incoming/reply 与额度释放均隔离旧会话；VM 失效导入回收但编号不复用。常驻服务保留根状态，失败写回不重跑 Handler；NodeInfo/CLI/metadata 与显式丢失计数的有界事件日志同步。编译、16 项 CLI 静态与 8 项定向库级检查通过，包含进程内临时 registry 的真实维护线程重连；未跑全量、CER 服务、跨机/Linux 或性能验收。两端需更新 v3，旧 E3 重连/credit 待办按本条更新，继续 source 监视/远程 Actor 与热更新。见[说明](../architecture/network/节点重连流控与批量发送.md)和[记录](节点重连流控与批量-2026-11-13.md)。

**E3 可靠监视与双向链接增量（2026-11-13）**：当前 UCELRPC4 接入独立保留通知槽、monitor_node/node_down/demonitor_node、RemoteMonitorRef 和导出地址 Watch/ACK/DOWN，取消/超时/交付背压不消费通知。继续接 link_remote/unlink_remote/receive_remote_exit，真实 observer 退出快照、resident 根绑定、trap_exit 和本地退出/监督传播；NodeDown/导出撤销/ActorDown/建立失败及地址空间分别标记。控制绕过 data credit、清理项保持容量；服务先收尾 Driver、再有界尝试写终态，静默 peer 的读取消保留原进度/截止。编译、14 项 CLI 静态与 12 项定向检查通过，未跑全量、CER 服务、跨机/Linux 或性能验收。当前仍为固定 peer/显式导出，任意远程 PID、跨别名全局链接去重、签名 spawn/进程组、正式 Reactor 和新类型热更新继续开发。见[监视](../architecture/network/可靠节点监视与远程Actor监视.md)、[链接](../architecture/network/远程链接与退出信号.md)与[记录](远程链接与退出传播-2026-11-13.md)。

1.0 验收要求：在未安装外部 clang 的环境直接执行文件与 stdin 片段并返回结构化结果；相同受支持程序与 AOT 结果一致；错误、无限循环、深递归、过量内存/输出和取消都有明确有界结果。按当前用户安排优先功能开发，不每批跑全量测试；必要编译、静态 lowering 与新增高影响边界的少量定向检查随开发完成，集中调试和跨平台/性能验收留后。

---

## 16. 测试体系、形式化思路与质量门禁

### 16.1 测试金字塔

1. **前端单元测试**：lexer、parser、类型/借用/效果检查，错误信息 golden tests。
2. **编译器差分测试**：简单参考模型与 LLVM 输出比较，覆盖随机 AST 与边界值；另对 §15.3.1 的产品级动态后端执行与 AOT 的语义一致性检查，不能以参考模型代替实际动态入口验收。
3. **Runtime 结构测试**：Scheduler、MPSC、atomic state、Timer、Pending RPC；竞态模型检查。
4. **Actor 集成测试**：连接、Mailbox、监督树、进程退出、超时取消、升级全过程。
5. **网络协议一致性**：HTTP/WS/TLS 已知协议测试集、fuzz、限速、异常输入。
6. **跨平台构建测试**：Windows/Linux Debug/Release；不同 CPU 数/内存约束。
7. **故障注入测试**：网络中断、磁盘满、权限拒绝、文件占用、重复事件、进程崩溃、消息乱序。
8. **长时间稳定性测试**：24h/72h 混合负载，升级 100～1000 次，内存泄漏/滞留分析。
9. **发布兼容测试**：旧包→新包→回滚、多个老版本共存、跨版本协议与资源对照。

### 16.2 并发正确性：需要明确模型

- Scheduler ready/wait 转移：建模状态机，验证无丢唤醒和单 Actor 排他。
- Pending RPC：`Pending → Completed | TimedOut | Cancelled` 单次不可逆转换。
- Upgrade Coordinator：`Prepared → Active → Draining → Retired`，非法边必须拒绝。
- Directory fencing：过期 owner epoch 不得重新获得写权限。
- 测试工具：Rust 单元/集成、Loom 模型探索、Miri（适用受限 Rust 代码）、ASAN/TSAN/UBSAN（按语言/平台支持）、fuzz、随机化调度器。

Loom/Miri/TSAN 均有覆盖限制，不能单靠一个工具宣称“并发安全已证明”。关键锁自由结构需要建立线性化点说明和压力测试。

### 16.3 性能 benchmark 原则

- 统一硬件、OS、内核、BIOS 电源计划、CPU 频率、编译优化等级、网络链路、工作负载及请求报文。
- 每组预热后至少执行 5 次；报告中位数、波动区间、p50/p99、CPU、RSS/peak、错误率。
- 区分短连接与 keepalive、HTTP/1.1 与 HTTP/2、TLS 与明文，严禁跨不同语义只比较 QPS。
- 常规业务在 **Windows x86-64 与 Linux x86-64** 都跑；Windows 特别对比 IOCP shard 配置及 socket completion batch。
- 以最小复现实验隔离“编译器速度”“Runtime 固定开销”“系统调用开销”“协议层开销”。
- 回归门禁：同一基线、可复现、误差阈值；性能变化不足统计意义不直接宣称优化。

### 16.4 初期性能目标（实验门槛，不是承诺）

| 指标 | P1/P2 验证目标 | 失败后的路线 |
|---|---|---|
| 100 万空闲 Actor | 在选定资源充足的主机上达到，并量化 bytes/actor | 压缩 ACB、惰性 mailbox/stack/metadata，降低 actor 配额 |
| 多核调度 | 8 核下吞吐较 1 核显著增长（具体依负载和内存瓶颈） | 检查锁竞争、Cache/NUMA、队列唤醒 |
| 消息 RPC | 在同负载同机与 Erlang/其他 Rust Actor 基线对照，至少不存在灾难性退化 | 拆解 envelope、wake、hash、内存分配 |
| TCP/HTTP | 覆盖相同协议语义，争取与高性能 Rust 实现相近 | Profile I/O、协议、内存、线程局部性 |
| 热更新 | 新包准备不停止服务；Activate 不持有全局长锁 | 版本发布与迁移解耦、预先装载 |
| 旧代码回收 | 无 UAF、可解释每个保留版本的引用原因 | 增加 Guard/Callback/Timer 生命周期追踪 |

不建议用“CPU 快 3 倍、内存省 80%”当硬性结论。只有在多种真实负载上的可靠测量才有资格提出这些数值。

---

### 16.5 机器可读测试证据与发布 Gate

#### 16.5.1 首版最小兼容验收项目

| Gate | 必须提交的机器可读证据 | 失败处理 |
|---|---|---|
| G0 编译正确性 | ≥300 compiler golden + ≥100 negative type/borrow/effect tests，双平台至少 1 条完整 AOT | 不扩展语言功能 |
| G1 Actor correctness | Scheduler 排他、wake/cancel/exit 的 Loom 模型及 1h 并发随机压力日志 | 不开网路协议层 |
| G2 协程让出 | 递归/CPU/async 各 10+ 案例，禁止“预算超时却无法让出”未说明行为 | 回退显式可让出 API |
| G3 I/O 生命周期 | Windows IOCP cancel/close/reuse + Linux epoll close/fd-reuse 实际压力和 ASAN（可用时） | 不做长连接 Beta |
| G4 ARB 安全 | Parser fuzz 语料、边界/重复字段/hash/signature/cache TOCTOU case | 不允许运行时加载外部包 |
| G5 热更新 | 100 次以上 V1↔V2 / V1→V2→V3，资源与 state 迁移失败注入，保活原因可见 | 不卸载旧代码，继续修复 |
| G6 混合版本 | V1↔V2 消息兼容矩阵、旧回调、旧 continuation、新旧 schema | 不允许多版本 Activate |
| G7 数据持久 | Durable 模式 crash/restart/duplicate cmd/UnknownOutcome 测试 | 不宣称恢复/不丢业务数据 |
| G8 Benchmark | 等语义 Erlang/OTP、Rust baseline；Windows/Linux p50/p99/RSS/CPU/错误率 | 不宣传绝对加速比 |
| **G9 可用性与排障（v2.1 新增）** | ① 挂起期间可用性对照实验（§6.11.5）：纯排队 vs 候选方案 A/B 的 p99、邮箱溢出次数、业务拒绝数；② 逻辑 continuation 栈重建、崩溃归因、滞留原因输出的可运行示例 | 未选定 ADR-014 方案前不得进入 M2；排障能力缺失视为 M2 未完成 |
| **G10 生态可用性（v2.1 新增）** | 一个真实业务的“最小闭环”：TLS + HTTP/WS + Postgres 事务 + JSON + 指标导出，全部通过 §13.5 的桥接路径跑通，并给出每个能力的 `suspend_safe` 标注 | 不进入 Beta；不允许以“以后再补库”替代 |

#### 16.5.2 额外的测试策略

- 建立最小参考解释器和确定性的单线程 actor model；用随机操作序列进行差分对照。
- 对消息队列、Pending RPC、Version Registry 等并发结构建立 linearization points 文档；Loom 不等于完全证明。
- 所有 upgrade 路径都要注入 `allocation failure`、磁盘空间耗尽、签名被篡改、DLL 依赖缺失、migration timeouts、进程突然终止。
- 定期进行 24/72h soak test，至少一次 1k 次版本更新压力，跟踪 RSS、代码镜像映射数量、文件句柄和挂起回调。
- 对真实 CPU 负载、网关短报文、长连接、混合版本游戏 Actor 做代表性基准，不以 `/hello` 单接口定义项目性能。

---

### 16.6 最终 Gate 严格区分“正确性”与“性能”

- **Correctness Hard Gate**：编译器一致性、同 Actor 排他、无丢唤醒、I/O buffer pin 生命周期、ARB 校验、状态迁移原子性、旧代码 guard/析构均不允许以“性能更好”为理由豁免。
- **Security Hard Gate**：包解析 fuzz、验证前不执行、权限隔离、路径与缓存 TOCTOU、恶意负载上限必须通过。
- **Performance Evidence Gate**：每项优化提供机器指令/CPU 周期、p50/p99、吞吐、RSS、CPU 使用和误差范围；如果略低于 Erlang 但具备核心正确性，继续剖析瓶颈，不以“必须快 10 倍”的口号淘汰技术路线。
- **Release Gate**：Windows/Linux 两个平台都能以同一版本协议通过 E2E；无法安全卸载版本时可按策略保留并报警，但不得标记为“旧版全部回收成功”。

发布报告至少包括：`commit SHA`、编译器和工具链版本、target triple、OS build、CPU 核数和频率策略、负载来源、网卡与压测拓扑、并发连接、错误数、p99、版本滞留数量、升级暂停窗口、资源限制触发次数。

## 17. 发布、运维、配置与工程治理

### 17.1 生产发布流程

```text
Git commit → CI compile → tests/fuzz/bench → bundle/sign
   → Stage canary node(s) → Prepare → Activate → health gates
   → progressive rollout → migration report → Commit → old-version GC
```

- 每次发布产生固定 ReleaseId、BundleHash、SBOM、编译器版本及签名。
- `prepare` 在所有目标节点完成后才允许扩大发布范围；必要时按集群分组，不执行“部分节点无验证强推”。
- 健康门槛：错误率、p99、Actor restart storm、Memory、RPC timeout、升级失败比例、连接数异常。
- 自动回滚仅限满足状态兼容和可逆条件的发布；其他情况触发“停止扩大 / 保留双版本 / 人工确认前滚修复”。
- 数据库 schema 采用 Expand → Dual-read/write（按需）→ Backfill → Contract，Contract 延后到旧版本完全退出后。
- 资源包使用只读快照 ID，Actor 在处理一个逻辑事务时不得混用资源 V1 与 V2。

### 17.2 版本轴与兼容矩阵

| 版本轴 | 典型字段 | 是否自动对应 |
|---|---|---|
| Runtime ABI | `runtime_abi=1.2` | 否 |
| 语言/编译器 | `compiler=0.3` | 否 |
| 应用 Release | `game-server 2.3.0` | 否 |
| 状态 Schema | `PlayerState v4` | 否 |
| Wire Schema | `Message v7` | 否 |
| 游戏规则/赛季 | `S1/S2/S3 ruleset` | 否 |
| 资源配置快照 | `config hash` | 否 |

编译/发布器生成兼容矩阵，升级器依据依赖图决定能否同时存在不同 Release 的 Actor。不能把应用版本号视为数据结构和消息协议兼容的充分条件。

### 17.3 配置与部署

- `ucell serve --bundle /path/game.arb --config /path/server.toml` 支持运行时管理配置和非秘密环境变量。
- 生产管理员 API 与业务端口隔离；限定监听地址和 TLS/mTLS，避免被互联网直接访问升级接口。
- 版本包存储、缓存路径、日志/trace、崩溃 dump 与 secret 目录分开。
- 容器部署具备持久缓存策略、只读 RootFS 可选方案；只读 RootFS 时缓存应使用受控可写卷或临时目录。
- Runtime 自身升级首选**滚动节点替换 + 服务发现/连接迁移**，不是把核心调度器同普通 Actor 代码一起替换。

---

## 18. 开发计划：最小原型、技术演示版、Beta 与生产级

### 18.1 时间口径与现实约束

这是在现代 AI Coding Agent 辅助下的**激进工程规划**，不是自动实现承诺。AI 能大幅减少样板代码、测试编写和资料查阅，但对并发内存安全、Windows IOCP 生命周期、原生机器码装载、可逆状态迁移这几类问题，测试验证无法省略。

| 版本 | 激进目标范围 | 可被证明的交付 | 不保证 |
|---|---|---|---|
| **S0 Runtime Spike（v2.1 新增，可先于语言）** | 4～6 周 | Rust 版 Actor + Mailbox + 版本化 `.so/.dll` + canonical 状态迁移；活连接上 1k Actor 迁移 | 语言语法、业务可用性、性能结论 |
| **S0b 让出机制对照（A/B 并行）** | 2～3 周（与 S0 重叠） | CPS 与 fiber 的 RSS/p99/cancel/迁移复杂度对照报告 | 生产级调度器 |
| M0 最小编译原型 | 2～4 周（有 S0 基础后） | 编译/运行函数、小型 Actor 示例、双平台 AOT | 高性能/热更新成熟 |
| M1 高并发技术演示 | 4～8 周 | 多核调度、send/call、Supervisor、基本 TCP、**ADR-014 选定并落地** | 生产稳定、复杂升级 |
| M2 热更新演示 | 8～16 周 | `.arb` 单文件、DLL/SO 加载、版本切换、简单状态迁移、**G9 排障能力** | 任意 ABI 变化、所有场景回滚 |
| M3 Alpha | 9～18 个月 | 完整测试矩阵、主要协议、升级稳健性、G10 生态闭环 | OTP 级全面可靠性 |
| M4 限定生产 Beta | 18～30 个月或更久 | 单一自有业务安全上线、逐步发布、运维工具、有限生态 | 通用语言生态、可替代 Erlang 系统 |
| M5 成熟生态 | 多年持续投入 | 丰富工具链、跨平台稳定性、标准库与分布式能力 | 固定日期可承诺 |

**v2.1 口径修订**：上一版把“M3 Alpha 3～6 个月”写在表里，与 §18.5 自己承认的“无法按周完成深度验证”自相矛盾。本版统一为：

1. 时间列表示**在充足人力与测试设备下的乐观估计**，不构成交付承诺；门禁（§16.5）不通过即时间作废。
2. 语言从零到可用（HM 推导 + 单态化 + move/borrow + 效果 + MIR 状态机 + LLVM + 调试信息）本身是**多年量级**工程；本计划通过 §0.2.1 的 S0/S1 次序把“系统价值”与“语言完整度”解耦，从而让 M3 的时间只覆盖**限定语言子集 + Runtime + Loader + Upgrade**。
3. 单人/业余、缺少 Windows+Linux 双平台设备、或首版自研 PE/ELF 装载器的组合会使周期再翻倍以上，评估时应直接排除在“可交付”假设之外。

### 18.2 12 周参考滚动排程（已被 §18.5 的阶段门禁取代）

> **v2.1 注**：本节保留作为“最短可行路径”的参考，但**不再作为排期依据**。实际执行以 §18.5 的“可变工期 + Gate”为准；W8～W10 的周级承诺在缺少 S0/S0b 前置结论时不可成立。

| 周次 | 核心任务 | 验收产物 | 阶段门禁 |
|---|---|---|---|
| W1 | 规范草案、项目骨架、Lexer/Parser、基础 AST | `ucellc parse`, golden tests | 语法可重复解析、坏输入不 panic |
| W2 | 类型/模块解析、LLVM 基础 AOT、CLI | `fn main` 编译并运行 | Win/Linux 双平台 hello/native ABI |
| W3 | Actor ID/ACB、状态机、基础 MPSC | spawn/send/receive 单核 | 排他性与容量语义正确 |
| W4 | M:N Scheduler、唤醒协议、Supervisor | 100k+ Actor 压测、基础故障恢复 | 无丢唤醒/重复运行，锁竞争有指标 |
| W5 | Stackless await、RPC pending、timeout/cancel | `call.await` 与并发任务示例 | 竞态测试通过 |
| W6 | Windows IOCP / Linux epoll 基础 TCP | TCP echo、内存配额、Buffer pool | 断连/取消/完成生命周期安全 |
| W7 | `.arb` 解析器、bundle builder、校验与签名 | 单文件构建/检查/启动 | fuzz、hash、offset、大小约束 |
| W8 | DLL/SO 版本化装载、CodeVersion 注册 | V1/V2 共存和入口切换 | 旧代码引用保护检查 |
| W9 | Actor state schema、迁移器、Upgrade Coordinator | V1→V2 Actor 在线迁移 | 转换失败不破坏旧状态 |
| W10 | Epoch/Guard 回收、回滚策略、压力升级 | 连续 100+ 次升级回收测试 | UAF/旧镜像滞留诊断齐全 |
| W11 | HTTP/1.1、WebSocket 最小库、观测面 | HTTP/TCP/WS benchmark 与指标 | 错误率、p99、RSS 可重复采集 |
| W12 | 集成 hardening、Windows/Linux 双端验证、Alpha RFC | 技术演示包、测试报告、已知缺陷清单 | 性能/升级/资源安全门禁通过 |

**说明**：该排程包含高度压缩的实现与测试工作，W8～W10 尤其高风险。某一周 gate 未达标就延后下一阶段，不为保持日期而绕过安全校验。HTTP/2、QUIC、完整分布式和局部 GC 不应强行塞进前 12 周。

### 18.3 关键依赖 DAG

```text
SPEC-01 (语言/ABI/版本语义)
   ├── COMP-01 Parser/Types ── COMP-02 MIR/AOT ──────┐
   │                                                  ├── ACT-01 ActorRuntime
   └── RT-01 ACB/Mailbox ── RT-02 Scheduler ───────────┘
         │                     │
         ├── MSG-01 RPC ───────┤
         └── IO-01 Network ────┤
                               ▼
                         PKG-01 ARB v1
                               │
                         LDR-01 CodeVersion
                               │
                         HOT-01 Migration
                               │
                         HOT-02 Reclaim
                               │
                         OPS-01 Rollout
                               │
                         DIST-01 Distributed
```

**最小核心链**：`SPEC → Compiler AOT + Runtime ABI → Actor + Scheduler → Single-file package → Versioned loader → State migration → Safe reclaim`。各团队可以并行构建，但没有相同 ABI/schema 基线的并行提交不应直接合并。

### 18.4 下一阶段（M3/M4）专项

- 网络：完整 HTTP/1.1、WebSocket、HTTP/2、多路复用、TLS 与协议安全；评估 QUIC/HTTP3。
- Runtime：大量 Actor 真实业务基准、长期内存稳定、NUMA、调度公平、Timer 优化、Mailbox tag index。
- 语言：Generics、Traits、效果系统、模式穷尽、复杂所有权诊断、错误显示、IDE/LSP。
- Hot Upgrade：跨模块依赖升级、持续迁移、DB Expand/Contract、集群 canary、资源差分。
- Loader：研究 JITLink 对目标 ELF/COFF 代码形式的适用性，再决定是否做 per-module incremental native load。
- Distributed：动态 Directory、成员变更、跨节点 idempotent RPC、租约与 fencing、Actor snapshot/restore。
- 安全：签名密钥管理、供应链审计、外部插件隔离、长期 fuzz 与渗透测试。

---

### 18.5 按依赖和门禁编排的实施节奏

原 W1～W12 具有激进价值，但存在明显依赖压缩：W2 LLVM + ABI + 两平台、W4 调度正确性、W5 协程、W6 双平台网络、W8 原生加载、W9/W10 状态迁移/回收，很难仅按周完成深度验证。调整为**可变工期 + 可验收 Gate**：

| 工作流 | 必须先冻结 | 可并行工作 | 通过门槛 |
|---|---|---|---|
| Compiler | SPEC-01, state/continuation ABI | Lexer、测试、诊断 | G0 + G2 |
| Runtime | Actor state + Mailbox linearization | ACB、Supervisor、Timer | G1 |
| Network | OpToken/Buffer lifetime | Win IOCP、Linux epoll | G3 |
| ARB/Loader | ARB canonical signed format、guest ABI | Parser、packager、签名、cache | G4 |
| Upgrade | State+wire schema, version guard, no active continuation | Shadow migrate、CodeVersion、reclaim | G5 + G6 |
| Persistence | Store protocol, durable commit point | Postgres adapters、snapshot/event log | G7 |
| Distributed | Wire schema + Actor ID, fencing | Directory、membership、transport | 独立 D Gate |

建议 **4 个技术阶段而不是固定 12 周承诺**：

1. **Spike（1～3 周目标）**：两平台原生 AOT、一次最小版本化 DLL/SO 替换、一个 Actor；明确实现障碍。
2. **Core（4～8 周目标）**：Actor + mailbox + RPC + 受限 stackless continuation + bounded resources；通过 G0～G2。
3. **Hot Upgrade（6～12 周目标）**：ARB、安全加载、双版本 schema/资源、状态迁移与可靠旧代码保留；通过 G4～G6。
4. **Network Alpha（并行/后续）**：Windows/Linux 网络、TLS/HTTP、持续负载和性能/稳定性验证，通过 G3/G8。

时间均为**AI 辅助、测试设备齐全条件下的尝试目标，不是可靠交付时间预测**。任何 Gate 卡住都应延长该阶段而不绕过测试。不要把 1 周写完的示例误判为生产级实现。

---

### 18.6 关键路径优先于“每周必须开发某个模块”

- **第一个不可绕过的集成门槛**：`Source → LLVM AOT → load guest image → Host ABI → one Actor`，且两平台 smoke test 真运行。
- **第二个不可绕过的集成门槛**：`bounded mailbox → single-consumer dispatch → may_suspend continuation → cancel/timeout`，在 Loom 与负载下无丢唤醒。
- **第三个不可绕过的集成门槛**：`v1.arb → verify → stage → activate → quiescent actor migration via canonical state → v2.arb`，旧版闭包/drop 不产生 UAF。
- **第四个不可绕过的集成门槛**：Linux epoll/Windows IOCP 的取消与 close 安全、真实 TCP 长连接跨版本保持、有限负载下 p99 可量化。

项目允许多 Agent 并行：Compiler、Runtime、Loader/ARB、Network、Verifier/Testing 具有独立代码所有权。所有 Agent 必须以仓库内 RFC 和 CI golden artifacts 为唯一契约，不允许各自创造 ActorId、错误码、header、SchemaId 格式后临时对接。每个阶段必须有整合分支、端到端脚本和运行日志；只提交生成代码不算完成。

## 19. 细粒度工作包（可直接创建 Issue）

> 标准任务定义：每个 Issue 必须有 **输入规范、预期代码位置、测试、性能/资源影响、文档、完成判据、阻塞依赖**；不允许只写“优化性能”“完善热更新”。以下任务 ID 可直接作为 GitHub/Gitea Issue 标题前缀。

### 19.1 SPEC / COMP：语言和编译器

| ID | 任务 | 实现要点与交付验收 |
|---|---|---|
| SPEC-01 | 语言 v0.1 RFC | 固定类型、actor、消息、await、错误、作用域、顺序、升级语义；20+ 示例 golden tests |
| SPEC-02 | Runtime ABI v1 | 定义所有句柄、所有权、错误码、Calling Convention；双平台 C ABI smoke test |
| SPEC-03 | Schema / Wire v1 | TypeId/SchemaId hash、默认值、兼容规则、编译期升级拒绝用例 |
| COMP-01 | Lexer / Parser | 错误恢复、源码 span、AST、fuzz，≥200 语法用例 |
| COMP-02 | Module / Resolver | import/export、可见性、循环检测、依赖 DAG |
| COMP-03 | Type/Effect checker | 静态类型、Option/Result、Actor Message、`async/unsafe/upgrade_pure` |
| COMP-04 | Ownership checker | move/borrow、跨 await、跨 send、Shared 限定及负面编译测试 |
| COMP-05 | MIR & State machine | async lowering、Phi、作用域清理、错误传播、safe-point 插入 |
| COMP-06 | LLVM AOT | x64 Windows/Linux obj、PDB/DWARF、call ABI、优化选项 |
| COMP-07 | Incremental compiler | 依赖哈希、ABI Hash、compile cache 与 release reproducibility |

### 19.2 RT / MSG：运行时与消息

| ID | 任务 | 实现要点与交付验收 |
|---|---|---|
| RT-01 | ActorId / ACB | generation、生命周期、状态机、不变量单元测试 |
| RT-02 | M:N Scheduler | Work stealing、park/wake、预算、公平性、CPU affinity |
| RT-03 | Handler continuation | stackless resume、取消点、阻塞探测和调试呈现 |
| RT-04 | Supervisor | one_for_one/all/rest、restart budget、Monitor/Link |
| RT-05 | Allocator | Slab/Arena/SharedBytes/Buffer pool，内存计量与故障注入 |
| RT-06 | Timer service | cancel race、periodic timers、time wheel/heap 对比 |
| MSG-01 | Bounded MPSC | 单消费者、多生产者、capacity、lost wakeup 模型检查 |
| MSG-02 | RPC slots | Pending map、completion CAS、timeout/cancel/late-reply 测试 |
| MSG-03 | Binary ownership | inline/slice/owned transfer、不允许非法共享 |
| MSG-04 | Selective receive | 顺序正确性、tag-index 方案评估、回归 benchmark |

### 19.3 IO / PKG / LDR / HOT：网络、单文件与热更新

| ID | 任务 | 实现要点与交付验收 |
|---|---|---|
| IO-01 | Windows IOCP | submit/complete/cancel、OpToken generation、Socket close race |
| IO-02 | Linux epoll | nonblocking、EAGAIN、fd recycling、ET/LT 策略 |
| IO-03 | BufferPool | 固定/分桶缓冲、pin/unpin、send scatter/gather |
| IO-04 | TCP/TLS | connection state、backpressure、TLS smoke/fuzz |
| IO-05 | HTTP/WS | 解析、Header/Body 限额、测试服务器和 benchmark |
| PKG-01 | ARB parser | 规范化字段、有界 offset、hash/签名、fuzz |
| PKG-02 | Bundle builder | 单文件、资源/代码/schema 汇总、可复现 hash |
| PKG-03 | Cache FS | temp+rename、Windows 文件占用、权限、崩溃恢复 |
| LDR-01 | Versioned OS loader | `.dll/.so` 独立版本加载/卸载和绝对路径依赖 |
| LDR-02 | Registry / Guards | Active pointer、Arc/epoch、生命周期不变量 |
| HOT-01 | Migration graph | Schema matcher、无副作用迁移、shadow state/rollback |
| HOT-02 | Upgrade FSM | Verify/Prepare/Activate/Migrate/Commit/Abort 完整状态机 |
| HOT-03 | Old code reclaim | callbacks/timers/frames epoch 保护、泄漏诊断 |
| HOT-04 | Upgrade torture tests | 100～1000 次升级、协议变化、Socket 保持、失败注入 |

### 19.4 DIST / OPS / SEC：后续工作

| ID | 任务 | 实现要点与交付验收 |
|---|---|---|
| DIST-01 | Actor Wire protocol | 帧、Schema、TLS、过载与断线错误 |
| DIST-02 | Directory | 路由缓存、owner_epoch、fencing、节点故障用例 |
| DIST-03 | Snapshot / Restore | Schema、版本化存储、重放/去重策略 |
| OPS-01 | CLI & Admin API | start/inspect/upgrade/status/rollback，RBAC、JSON output |
| OPS-02 | Metrics / Tracing | OpenTelemetry 适配、Actor/Version 诊断 |
| OPS-03 | CI Release | Windows/Linux build、签名、兼容报告、SBOM |
| SEC-01 | ARB verifier fuzz | 偏移/整数/重叠/压缩炸弹/路径/签名破坏 |
| SEC-02 | Unsafe/FFI audit | 逐 unsafe 边界审计、panic/unwind、资源释放 |
| PERF-01 | Cross-platform Bench | workload/基线、p99、内存、CI 统计报表 |

### 19.5 所有工作包的 Definition of Done

- 源码/实现已提交，构建通过且无非预期 warning。
- 单元、集成或故障测试至少覆盖成功、失败、边界与竞态。
- 有可复现的最小运行示例和 README/接口文档。
- 跨模块变更更新 ABI/Schema Manifest 与依赖测试。
- 对热路径提供 benchmark 记录（没有变化也记录）和稳定性风险说明。
- 对 `unsafe`、原子、裸指针、动态加载必须提供不变量注释与安全审查。

---

### 19.6 RFC/ADR、源码级验收与交付依赖

#### 19.6.1 必须新增/更新的 RFC

| 编号 | 标题 | 批准前不允许做什么 |
|---|---|---|
| RFC-0001-r1 | Actor `await`/非重入/死锁/升级边界 | 不得宣称 Waiting Actor 可无损跨版迁移 |
| RFC-0002-r1 | Stackless continuation + Yield/Destroy ABI | 不得用普通 `poll_budget` 宣称抢占全部同步代码 |
| RFC-0003-r1 | CodeImage/State/Destructor/Callback/Reclaim | 不得在无全套生命周期跟踪情况下 unload DLL/SO |
| RFC-0004-r1 | State Schema + Wire Schema + Version Adapter | 不得开启不兼容混合版本调用 |
| RFC-0005-r1 | ARB Canonical Signing / Runtime Loader | 不得在生产加载未验证的代码包 |
| RFC-0006 | Actor 持久化与 UnknownOutcome | 不得承诺进程故障后消息/数据不丢 |
| RFC-0007-r1 | Trap/Panic/FFI/Runtime bug 隔离边界 | 不得声称 native access violation 可单 Actor 安全恢复 |
| RFC-0008-r1 | IOCP/epoll OpToken + Buffer 生命周期 | 不得在取消后直接释放 overlapped Buffer |

#### 19.6.2 推荐代码目录增加

```text
crates/
  ucell-abi/                  # 生成 C 头文件与 ABI 验证
  ucell-coro/                 # MIR continuation layout / resume / destroy
  ucell-code-lifetime/        # CodeImage strong handles + hazard guards
  ucell-schema/               # State/Wire schema, adapters, diff
  ucell-store/                # Durable Actor optional state backends
  ucell-compat-testkit/       # mixed-version, migration, wire test harness
rfc/
  0001-actor-scheduling.md
  0002-continuation-abi.md
  0003-code-lifetime.md
  0004-schema-compat.md
  0005-arb-canonical-format.md
  0006-actor-durability.md
```

#### 19.6.3 最小端到端场景（必须同时成功）

```text
构建 V1 → 单文件 game-v1.arb → 启动 Runtime
→ 创建玩家 Actor、连接 TCP、完成 100 次消息操作
→ 构建 V2（仅改变部分模块 + 业务状态布局）
→ 签名/加载 game-v2.arb，旧版仍运行
→ V1 Actor 在无活动旧 continuation 的边界进行状态迁移
→ V1→V2/V2→V1 协议 adapter 按兼容规则处理旧消息
→ V2 处理新消息，原 TCP 连接仍在
→ 旧版所有 destructor/callback/资源守卫都释放后才尝试卸载
→ 若无法确认引用为零，则保留旧版并提供精确阻塞原因
→ 注入迁移失败/网络关闭/IO cancel/超时，确认无混合布局/UAF
```

**实施结论**：v1.0 已具有较完整的方向、子系统拆分及测试计划；不建议推翻方案。必须在正式编码前解决的 P0 是：**栈无关模型如何真正让出 CPU、挂起 handler 与热更新的互斥语义、旧代码析构和回调生命期、双版本 Schema 与协议适配、受控异常边界**。上述问题落地后，`.arb` 单文件部署 + 原生编译 + 多版本 Actor 热更新方案才有稳定的工程基础。

#### 19.6.4 官方核对资料（v1.1 增补）

- LLVM Coroutines：https://llvm.org/docs/Coroutines.html （可挂起函数的堆帧、resume/destroy 与不同 lowering 形式）
- LLVM Statepoints：https://llvm.org/docs/Statepoints.html （GC safepoint 与 statepoint 不是自动抢占）
- Linux `dlopen`/`dlclose`：https://man7.org/linux/man-pages/man3/dlopen.3.html
- Microsoft `FreeLibrary`：https://learn.microsoft.com/en-us/windows/win32/api/libloaderapi/nf-libloaderapi-freelibrary

### 19.7 最终开工任务依赖清单（不可跳级）

| 任务 | 输入 | 代码产物 | 可执行验收 | 阻塞 |
|---|---|---|---|---|
| SPEC-SEM | v0.1 语法/求值/错误模型 | `spec/language-v0.1.md` 与 golden | 30 个正例 + 30 个拒绝例 | 所有编译器模块 |
| SPEC-ABI | Host/Guest 方法表、句柄、调用约定 | `abi.h`, `ucell-abi` | 两平台 C guest smoke、size/align/ABI hash | Guest loader |
| COMP-YIELD | may_suspend 传播、MIR continuation | `ucellc-mir` + lowering | 深链 Yield、cancel、drop 各 1 次 | 公平调度宣称 |
| RT-WAKE | Actor CAS 状态机、MPSC 限额 | `ucell-runtime` | lost wake/ABA/排他模型测试 | 业务 Actor |
| CODE-LIFE | ImageGuard、CodeOwnedValue、drop glue | `ucell-code-lifetime` | V1 handler/callback/continuation 在途时不 unload | 实际 hot upgrade |
| SCHEMA-MOVE | canonical State/Wire codec + migrator | `ucell-schema` | V1↔V2 消息、失败不改旧 state | 新旧版混合运行 |
| ARB-BIN | Signed ContentRoot、Offset/Size 检查 | `ucell-bundle` | 字节级 fixtures、fuzz、签名篡改测试 | 任何生产热装载 |
| HOT-COMMIT | ActorExecutionContext 事务切换 | `ucell-upgrade` | 故障注入、迁移 CPU/内存限额、状态一致 | 显式运行中升级 |
| IO-LIFE | IOCP/epoll cancel+fd/OpToken generation | `ucell-net` | close/cancel/reuse 竞态与连接保持 | 生产长连接 |
| VERIFY-E2E | Win/Linux 全链路 + 100 次连续升级 | `ucell-testkit` | E2E 报告、无泄漏、可解释旧版保留 | Alpha |

**Issue 模板**：前置 RFC、输入/输出 ABI、所有权和生命周期、故障模式、测试种类、性能证据、Windows/Linux 执行脚本、已知不支持、DoD（Definition of Done）。

## 20. 推荐仓库结构与开发流程

### 20.1 Monorepo 初始目录

```text
ucell/
├── Cargo.toml
├── rust-toolchain.toml
├── README.md
├── LICENSE
├── docs/
│   ├── architecture.md
│   ├── language-spec.md
│   ├── runtime-abi.md
│   ├── arb-format.md
│   ├── hot-upgrade.md
│   ├── security.md
│   ├── benchmarks.md
│   ├── plan.md
│   └── adr/
├── crates/
│   ├── ucellc-lexer/
│   ├── ucellc-parser/
│   ├── ucellc-hir/
│   ├── ucellc-mir/
│   ├── ucellc-llvm/
│   ├── ucell-abi/
│   ├── ucell-runtime/
│   ├── ucell-scheduler/
│   ├── ucell-mailbox/
│   ├── ucell-net/
│   ├── ucell-arb/
│   ├── ucell-loader/
│   ├── ucell-upgrade/
│   ├── ucell-cli/
│   └── ucell-testkit/
├── stdlib/
├── examples/
│   ├── hello/
│   ├── actor-counter/
│   ├── tcp-echo/
│   ├── http-hello/
│   ├── supervisor/
│   └── hot-upgrade-player/
├── tests/
│   ├── compiler-golden/
│   ├── runtime-concurrency/
│   ├── hot-upgrade/
│   ├── fuzz/
│   └── integration/
├── benches/
│   ├── actor/
│   ├── mailbox/
│   ├── rpc/
│   ├── tcp/
│   ├── http/
│   ├── alloc/
│   └── upgrade/
└── scripts/
    ├── build-windows.ps1
    ├── build-linux.sh
    └── benchmark-report.py
```

### 20.2 分支/协作方式

- `main` 始终通过核心测试；每个 Epic 仅开一个活跃开发分支（`feature/compiler`、`feature/runtime`、`feature/upgrade` 等），避免长期并行分支互相覆盖。
- 架构级变更先提交短 ADR，再调整代码。接口公共层由 `SPEC/ABI owner` 审查；AI Agent 不能同时悄悄改同一接口。
- 合并前要求 `fmt + lint + unit + integration + benchmark smoke`；性能密集工作在专门的可重复测试节点执行。
- 使用 Issue ID、验收标准、回归日志、提交 hash 维持跨会话连续性，不依赖聊天记忆。

### 20.3 AI 多 Agent 协同建议

| Agent/角色 | 负责范围 | 不可越权 |
|---|---|---|
| Language Architect | SPEC、类型、升级语义、兼容矩阵 | 不能只凭生成代码改变 ABI |
| Compiler Engineer | Parser/HIR/MIR/LLVM | 不能假设 Runtime 未定义的 safepoint 语义 |
| Runtime Engineer | Scheduler、Actor、Mailbox、Memory | 不得改变已冻结消息顺序 |
| Native Loader Engineer | ARB/Loader/Upgrade/Epoch | 不得无 Guard 卸载旧镜像 |
| Network Engineer | IOCP/epoll、TLS、Protocol | 不得复用已释放 Buffer 或忽略取消完成 |
| Security/Verifier | fuzz、unsafe 审核、compat tests | 无权以“跑通”为由跳过验证 |
| Benchmark Engineer | baseline、profile、统计和差分 | 不得只跑 Hello QPS 宣称全面优化 |

多 Agent 并行前先冻结 `runtime-abi.md`、`message-semantics.md`、`arb-format.md` 三个核心契约；每个分支产生机器可读变更摘要。最终合并由一个负责整体一致性的 Integration Owner 审核。

---

## 21. 风险登记册、备选路线与停止条件

| 风险 ID | 等级 | 核心风险 | 缓解措施 / Kill Criteria |
|---|---|---|---|
| R-01 | **P0** | 抢占与异步 continuation 组合导致无丢唤醒无法保证 | 先设计状态机、Loom 验证；无法证明则退回简化单线程 executor |
| R-02 | **P0** | code version 提前卸载导致 UAF | 强句柄 + Epoch/Callback 登记；无法验证安全则保留镜像直到进程结束 |
| R-03 | **P0** | 状态迁移半途失败导致混合数据布局 | shadow state + 原子 commit；禁止原地副作用迁移 |
| R-04 | **P0** | Windows overlapped I/O 提前释放 Buffer | 把操作状态、取消、完成设计为单次释放协议；专项压力测试 |
| R-05 | **P0** | `.arb` 非可信二进制导致 RCE/磁盘耗尽 | 严格签名、可信发布方、限制 untrusted load、fuzz parser |
| R-06 | P1 | 所有权系统开发难度超过语言原型收益 | 缩减 borrow 功能、MVP 使用 owned types 和受限引用 |
| R-07 | P1 | LLVM 优化破坏升级边界 / layout | Versioned entry 与 LTO 边界检查、反汇编验证 |
| R-08 | P1 | 多版本共存导致内存增长 | retention cap、滞留原因指标、drain/重启策略 |
| R-09 | P1 | Windows/Linux 性能差异巨大 | 双平台基线，I/O 配置可调，剥离 OS 与应用瓶颈 |
| R-10 | P1 | 分布式旧主双写 | Epoch fencing、租约/一致目录、存储端验证 |
| R-11 | P1 | 数据库升级不支持回滚 | Expand/Contract、双写/补偿、停推而非盲目回滚 |
| R-12 | P2 | 过早扩大语言功能拖慢 Runtime 成熟 | 收敛 v0.1 语法，所有扩展需 RFC 和收益依据 |
| R-13 | P2 | Bench 结果过拟合 | 多工作负载、跨平台、独立复测、统计回归门禁 |
| R-14 | P2 | 生态及调试不足使语言难以采用 | 优先 LSP、错误诊断、stdlib、Erlang/Rust 互操作 |
| **R-15** | **P0** | **次序风险**：先做语言、后验证热更新语义，导致系统价值被编译器进度绑架 | ADR-013：S0 用 Rust 直写业务先行；`ucellc` 与 Runtime 验收解耦（§0.2.1） |
| **R-16** | **P0** | **可用性风险**：挂起期间业务冻结 + 邮箱拒绝 + 版本滞留，导致“Erlang 思维方式”不成立 | ADR-014 + §6.11 候选方案；G9 对照实验为 M2 前置门禁 |
| **R-17** | **P1** | **驻留风险**：整镜像 + 永不卸载 + 周级发版 ⇒ RSS 与映像数单调增长 | ADR-017/019：稳态 ≤2 release、驻留预算、滚动重启为合法手段、soak 必测斜率 |
| **R-18** | **P1** | **排障风险**：stackless + 版本 pin 使线上根因分析不可行 | ADR-021：逻辑栈/崩溃归因/滞留原因列为 M2 交付物与 G9 |
| **R-19** | **P2** | **命名风险**：ucell/`.cer`/`.arb` 与现有商标、包名、文件格式冲突（如 Eclipse ucell 项目） | 发布前完成 crates.io/npm/PyPI/商标/扩展名检索；命名集中定义，冲突时一次脚本完成全局重命名 |

### 21.1 关键 Stop/Go 决策点

- **Gate A（W2）**：编译器/ABI 在两平台运行最小原生程序；失败则调整后端，不继续写升级器。
  - **v2.1 前置替换**：Gate A 之前新增 **Gate S0**——在不引入新语言的前提下，用 Rust 直写业务完成“活 Actor 在线迁移 + 长连接保持 + 旧镜像可回收或可解释”；S0 失败则直接进入下面的“重要备选”，而不是继续投入编译器。
- **Gate B（W5）**：Actor 单次执行、无丢唤醒、bounded mailbox 语义可证明且可测；失败则停做网络。
  - **v2.1 追加**：Gate B 同时要求 **ADR-014 已选定**（挂起期可用性方案）；若脱期则 M1 不算通过（§6.11.5）。
- **Gate C（W8）**：能够可靠加载两个原生版本并安全调用；失败先缩小热更新粒度。
- **Gate D（W10）**：连续在线迁移/失败回退/旧代码回收测试通过；无法保证回收时，允许“延迟卸载至进程退出”的安全降级，不允许强制 UAF。
  - **v2.1 追加**：安全降级必须带**驻留预算与滚动重启预案**（§11.7），不接受“无限期保留”作为终态。
- **Gate E（W12）**：网络、稳定性和升级行为优于或有明确差异化价值，决定继续完善 Alpha 还是转为 Rust Actor Runtime 库。

**重要备选（v2.1 升级为 Plan A 的平行方案，而非退路）**：若新语言编译器与所有权系统的成本远超收益，可保留 `.arb`、Actor Runtime、热更新版本管理，先作为可被 Rust/C ABI 使用的 Runtime；核心知识产权在 Runtime、Loader 和 Upgrade 语义，不必为了“必须是新语言”牺牲可靠性。**S0 阶段本身就是该方案的最小实现，因此它不是“失败后的退路”，而是默认起点（§0.2.1）。**

---

## 22. 第一批可直接开发的验收用例与参考代码

### 22.1 最小完整示例

`examples/hot-upgrade-player/src/main.cer`（拟议语法）：

```rust
module game;

actor Player(id: u64) {
    state {
        gold: i64 = 0
    }

    on Deposit(amount: i64) -> Result<i64, Error> {
        ensure(amount >= 0, Error.InvalidInput)?;
        state.gold += amount;
        Ok(state.gold)
    }

    on GetGold -> i64 { state.gold }
}

async fn main() -> Result<(), Error> {
    let player = spawn Player(10001) with { mailbox: bounded(1024) };
    let v = player.call Deposit(100).timeout(1.seconds()).await?;
    assert(v == 100);
    print("gold={}", v);
    Ok(())
}
```

v2 代码：

```rust
@state_version(2)
actor Player(id: u64) {
    state {
        gold: i64 = 0,
        energy: u32 = 100
    }

    upgrade from 1 to 2 (old: PlayerStateV1) -> Result<State, UpgradeError> {
        Ok(State { gold: old.gold, energy: 100 })
    }

    on Deposit(amount: i64) -> Result<i64, Error> {
        ensure(amount >= 0, Error.InvalidInput)?;
        state.gold += amount;
        Ok(state.gold)
    }

    on GetGold -> i64 { state.gold }
}
```

验收：以 V1 启动，客户端保持 TCP 连接；创建 10000 个 Actor，分别充值；通过 `ucell upgrade prepare/activate game-v2.arb` 升级；确认之前已确认到账的 gold 不丢，新字段 energy=100；继续调用、再发消息、断言无连接重建；单个故意损坏的状态迁移能被发现并隔离，不影响其他 Actor。

### 22.2 自动化 smoke 测试命令（拟议）

```bash
ucell check ./examples/hot-upgrade-player
ucell build --release ./examples/hot-upgrade-player
ucell bundle inspect ./target/release/game.arb
ucell bundle verify ./target/release/game.arb
ucell run ./target/release/game.arb

# 在另一个终端：
ucell upgrade prepare ./target/release/game-v2.arb
ucell upgrade activate --release game-v2
ucell upgrade status --json
ucell inspect actor 10001 --json
```

正式 CLI 的命令名/参数、认证与管理端点需在 `OPS-01` RFC 冻结。示例仅供开发目标验证，不表示当前已有实现。

### 22.3 代表性发布验收报告模板

```text
Release ID: ...
Build hash / Target / Runtime ABI: ...
Compiler version: ...
State schema diff: ...
Wire schema diff: ...
Loaded V1 / V2 actor count: ... / ...
Prepare duration: ... ms
Activate blocking time: ... ms
Migration success / fail / pending: ...
Outstanding old-code guards / callbacks: ...
Connections before / after: ... / ...
RPC p50 / p99 before / during / after: ...
RSS before / peak / after: ...
Failed requests / timeouts / restarts: ...
Safe rollback? yes/no + reason
Test report / benchmark artifact: ...
```

---

## 23. 官方参考资料及后续 RFC 阅读列表

> 资料用于核对**已有机制**，本计划中关于 ucell 的方案均为新的工程设计选择，不等于这些官方项目已经实现 ucell。参考文档校核时间：2026-10-28。

1. Erlang/OTP 29 `code` 模块（current/old 版本、原子加载语义）：https://www.erlang.org/doc/apps/kernel/code.html
2. Erlang 代码加载及替换原理：https://www.erlang.org/doc/system/code_loading.html
3. Erlang binary/refc binary 内存行为：https://www.erlang.org/doc/system/binaryhandling.html
4. LLVM JITLink / ORC ObjectLinkingLayer（内存目标文件链接、重定位、平台支持）：https://llvm.org/docs/JITLink.html
5. LLVM `gc.statepoint` / Safepoints：https://llvm.org/docs/Statepoints.html
6. LLVM GC 总览：https://llvm.org/docs/GarbageCollection.html
7. Microsoft I/O Completion Ports：https://learn.microsoft.com/en-us/windows/win32/fileio/i-o-completion-ports
8. Microsoft `FreeLibrary` 与 DLL 引用计数：https://learn.microsoft.com/en-us/windows/win32/api/libloaderapi/nf-libloaderapi-freelibrary
9. Rust Nomicon — FFI / unwind 边界：https://doc.rust-lang.org/nomicon/ffi.html
10. Linux epoll man page：https://man7.org/linux/man-pages/man7/epoll.7.html
11. Linux io_uring man page：https://man7.org/linux/man-pages/man7/io_uring.7.html
12. LLVM Language Reference：https://llvm.org/docs/LangRef.html
13. Rust API Design Guidelines：https://rust-lang.github.io/api-guidelines/
14. Erlang System Principles / Supervision：https://www.erlang.org/doc/system/sup_princ.html
15. OWASP Web Security Testing Guide：https://owasp.org/www-project-web-security-testing-guide/

### 23.1 需要优先撰写的 RFC

- RFC-0001：Actor 执行/消息语义（尤其 `await` 是否允许重入）。
- RFC-0002：Runtime ABI v1、ActorId/ResourceHandle/CodeVersion 生命周期。
- RFC-0003：`.arb` 容器二进制格式、签名、校验、资源寻址与限制。
- RFC-0004：升级边界与 Prepare/Activate/Migrate/Commit/Rollback 正式状态机。
- RFC-0005：所有权系统和可选 Actor 局部 GC 路线。
- RFC-0006：分布式消息与 Directory 的交付/一致性保证。
- RFC-0007：Windows/Linux 网络 I/O 抽象与取消完成协议。
- RFC-0008：赛季规则、配置快照与发布版本三轴兼容性。

---

### 23.2 最终版核对的官方技术文档（2026-10-28）

- LLVM ORCv2 资源跟踪与移除：https://llvm.org/docs/ORCv2.html 。`ResourceTracker::remove` 是链接器的资源操作，不保证外部业务回调/旧指针已不可访问，必须依赖 ucell 自己的 CodeImage guard。
- LLVM StackMaps 与 Patchpoints：https://llvm.org/docs/StackMaps.html 。stack map 记录活值位置，不能把它误当成现成的 Actor coroutine/热更新系统；实验性接口须锁定 LLVM 版本。
- LLVM Statepoints：https://llvm.org/docs/Statepoints.html 。主要针对精确 GC statepoint，而非无条件抢占任意原生同步函数。
- Microsoft DLL 初始化锁：https://learn.microsoft.com/en-us/windows/win32/dlls/dllmain 。在 `DllMain` 下不得做可能造成 Loader Lock 死锁的复杂工作。
- Microsoft `CancelIoEx`：https://learn.microsoft.com/en-us/windows/win32/api/ioapiset/nf-ioapiset-cancelioex 。取消是异步请求，不能立即复用 `OVERLAPPED`。
- Microsoft `LoadLibraryExW`：https://learn.microsoft.com/en-us/windows/win32/api/libloaderapi/nf-libloaderapi-loadlibraryexw 。使用绝对路径与受限搜索策略，依赖加载仍需单独审计。
- Tokio `select!` 取消安全：https://docs.rs/tokio/latest/tokio/macro.select.html 。用于核查丢弃未完成 Future 是否会损失已消费的数据。

## 24. 最终技术评审结论与决策记录

**v2.1 结论修订**：上一版的“五件事”把语言语义冻结排在第一位，与它的目标（验证热更新）不匹配。本版重排为**先证系统、后做语言**：

| 顺序 | 事项 | 判定方式 | 失败后的动作 |
|---|---|---|---|
| 1 | **S0：不写新语言的 Runtime 验证**（Rust 直写业务 + 版本化 `.so/.dll` + canonical 状态迁移 + 活连接） | 1k Actor 在线迁移、连接不断、旧镜像可回收或原因可解释、无 UAF | 进入 Runtime 化路线（§21.1 重要备选），暂停语言投入 |
| 2 | **S0b：让出机制 A/B 对照**（CPS vs fiber） | RSS/p99/cancel/迁移复杂度/调试可读性的可复现对照报告 | 选定其一并冻结 RFC-0002；两者皆不合格则退到“显式可让出 + 进程级替换” |
| 3 | **ADR-014：挂起期可用性方案冻结** | §6.11.5 的对照实验 + 业务可用性断言 | 采用保守方案 B，并在 SDK 层兜住漏标 |
| 4 | **冻结最小语言语义与 Runtime ABI** | 30 正例 + 30 反例 golden、双平台 C ABI smoke | 不扩展语法；缩小语言子集 |
| 5 | **实现多核 Actor Runtime、Mailbox、RPC、Supervisor** | G1 门禁 | 停做网络层 |
| 6 | **单文件 `.arb` + 版本化装载 + 静默点迁移 + 效应回收** | G4～G6 门禁 | 缩小题粒度或改为滚动重启 |
| 7 | **Windows/Linux 长连接 + 连续升级压力测试 + G9/G10** | 可重复的机器可读报告 | 以数据决定优化或调整方案 |

**最终愿景（不变）**：用 Erlang 的思维编写高并发、容错服务，以原生语言的方式执行高性能计算，以单文件形式部署完整应用，并让在线代码与状态升级成为语言和 Runtime 的**正式、可验证、受约束的系统语义**。

> **立项底线**：宁可让旧版本代码多驻留一段时间，也不为了“立即卸载”制造 UAF；宁可拒绝一次不兼容升级，也不制造混合版本状态；宁可承认网络调用可能出现 UnknownOutcome，也不承诺无法实现的 exactly-once。这三条是该语言能否最终用于真实服务器的关键。
>
> **v2.1 追加底线**：宁可先交付一个可用的 Runtime 与热更新语义，也不让“语言必须自己写”成为项目成败的单点；宁可承认挂起会让 Actor 短时不可用并显式暴露该限制，也不宣称拿到 Erlang 级可用性。

---

## 25. 变更记录（v2.0 → v2.2）

### 25.1 命名沿革

| 项 | v2.0 | v2.1（中间态） | **v2.2（现行）** | 说明 |
|---|---|---|---|---|
| 语言名 | Aster | Saros | **ucell** | 已按定名收敛，见 §25.2 |
| 源码后缀 | `.aster` | `.saros` | **`.cer`** | 定名指定 |
| 应用包后缀 | `.asb` | `.arb` | **`.arb`** | 保持语言中立（ADR-016），不随语言名再变 |
| Header magic | `ASTRBNDL` | `ARBBNDL1` | **`ARBBNDL1`** | 与语言名解耦 |
| 编译器 | `asterc` | `sarosc` | **`ucellc`** | 与语言名一致，`rustc`/`kotlinc` 习惯 |
| crate / CLI 前缀 | `aster-*` | `saros-*` | **`ucell-*`** | `ucell-runtime`、`ucell-loader`、`ucell-schema`、`ucell-arb` … |
| 清单 / 锁 | `aster.toml` / `aster.lock` | `saros.toml` / `saros.lock` | **`ucell.toml`** / **`ucell.lock`** | 与工具名一致 |
| 签名域字符串 | `ASTER-ASB-v1-*` | `SAROS-ARB-v1-*` | **`ARB-v1-CONTENT\0`** / **`ARB-v1-RELEASE\0`** | **去掉语言前缀**：容器语言中立，签名域不应随语言改名而失效 |
| C ABI 符号 | `AsterRuntime_*` | `SarosRuntime_*` | **`UcellRuntime_*`** / `UcellHostApi_*` / `UcellGuestExports_*` | 与语言名一致 |
| 环境变量 / 目录 | `ASTER_*` / `~/.aster` | `SAROS_*` / `~/.saros` | **`UCELL_*` / `~/.ucell`** | — |

> **收敛原则**：自 v2.2 起，凡是"与语言绑定"的标识符一律使用 `ucell`；凡是"与容器/运行语义绑定"的标识符（`.arb`、`ARBBNDL1`、`ARB-v1-*`、`runtime_abi_v1`）**永久不含语言名**。这样即使语言名再变，已签署的发布包仍然有效。

### 25.2 定名说明与 `.cer` 的已知冲突缓解（v2.2）

**语言名 `ucell`**：短、可作 CLI 与 crate 前缀（`ucellc`、`ucell build`）；语义上不作过度承诺（不再像 Aster/Saros 那样暗示天文隐喻），把叙事留给系统能力本身。已知同名主体：UCell（西班牙移动虚拟运营商品牌）。二者商品类别不同，但**发布前仍须做商标与包注册表检索**（清单见 `docs/NAMING.md` §6）。

**源码后缀 `.cer`**：已按要求采用。必须同时承认它的代价并做工程缓解，否则会在日常开发里持续摩擦：

| 冲突 | 现象 | 缓解措施（必须落地） |
|---|---|---|
| X.509 证书扩展名 | Windows/浏览器把 `.cer` 关联到证书查看器；双击源码会打开证书 UI | 文档与脚手架规定"证书文件一律用 `.crt`/`.pem`，本项目不使用 `.cer` 存证书"；开发统一用 IDE 打开源码 |
| MIME / 语言识别 | freedesktop、GitHub Linguist 把 `.cer` 映射为 `application/x-x509-ca-cert`，编辑器不给高亮 | 编辑器插件注册 file type；仓库 `.gitattributes` 加 `*.cer linguist-language=ucell`；VSCode `files.associations` 内置到模板 |
| 安全扫描误报 | secrets/cert 巡检工具会扫 `**/*.cer`，源码被当成证书告警 | CI 白名单：`src/**/*.cer`、`examples/**/*.cer` 排除证书类扫描规则 |
| 自身语义冲突 | 本语言卖点是**包签名**，`.cer` 恰是证书后缀，`main.cer`（源码）与 `release.crt`（证书）容易在运维对话中混淆 | 所有文档、日志、CLI 输出统一"源码＝`.cer`，证书＝`.crt`"；装载器**永不**依据扩展名判断类型，只认 `ARBBNDL1` magic + 清单 |
| 不可逆性 | 一旦有外部项目采用 `.cer`，再改扩展名成本高 | 在 M0 冻结前确认是否需要改用 `.ucl`；决策点见 §25.5 |

### 25.3 技术条款（v2.1 引入，现行有效）

| 编号 | 修订 | 位置 |
|---|---|---|
| 1 | 新增实施次序：Runtime/Loader 优先，语言为体验层；`ucellc` 不阻塞热更新验收 | §0.2.1、§18.1 S0、§21.1 Gate S0、§24 |
| 2 | 不变量新增第 9 条“静默不等于不可用” | §0.3 |
| 3 | 挂起期可用性升级为 P0 开放问题，给出 A/B/C 三方案、字段级借用依据与验收门禁 | §4.3、**§6.11**、§16.5 G9 |
| 4 | `receive` 在 handler 内的作用域与跨版本可见性补齐（此前未定义，与状态独占冲突） | §4.5 |
| 5 | 跨独立 CodeImage 的共享内存 `Shared<T>` ABI 限制 POD，避免旧 `CodeImage` 长期 pin；本地 cell 接口按 §4.6 的 2026-11-16 实现范围更新 | §4.6、§11.7 |
| 6 | stackful fiber 从“P2 后续研究”改为**与 CPS 同期 POC**，并明确 ABI 冻结前置条件 | §5.6.1 |
| 7 | `Exit(killed)` 明确为协作式；Running 且不让出的代码只能靠 Worker 隔离/进程重启 | §6.6 |
| 8 | 迁移必须有 `migration_deadline` 与超时强制动作，禁止“默默继续等” | §6.8.1 |
| 9 | 并存 release 上限 = 2，超出拒绝 Activate；适配只需相邻版本对 | §7.8 |
| 10 | 容器章节去“关键创新点”定位，改为语言中立的交付机制，字节规范延后冻结 | §10.1 |
| 11 | 长跑驻留预算、发版节奏公式、滚动重启为合法回收手段 | §11.7 |
| 12 | 新增生态来源策略（桥接优先）与 G10 生态门禁 | §13.5、§16.5 |
| 13 | continuation 排障能力（逻辑栈/崩溃归因/滞留原因）升为 M2 交付物 | §15.3、§16.5 G9 |
| 14 | 排期去掉“3～6 个月 Alpha”，改为 S0/S0b 前置 + 阶段门禁口径 | §18.1、§18.2 |
| 15 | 风险册新增 R-15…R-19；Gate 序列新增 Gate S0 与附加条件 | §21、§21.1 |
| 16 | 签名域去掉语言前缀（`ARB-v1-*`），使已签署发布包不因语言改名失效（v2.2） | §10.9 |

### 25.4 未变更但需强调的既有结论

- `.arb` 的签名信息流（ContentRoot、stored/logical hash 分离、先验签后装载、防 TOCTOU）保持 v2.0 设计，仅签名域前缀去语言化。
- 状态迁移仍是“旧版 canonical 编码 → 新版解码构造 → 校验 → 单次发布 `ActorExecutionContext` → 旧版析构”，不允许跨版本裸内存布局。
- 热更新不替代持久化；跨节点不承诺 exactly-once。

### 25.5 命名冻结点（v2.2 新增）

| 时点 | 允许变更 | 不允许变更 |
|---|---|---|
| M0 冻结前 | 语言名、`.cer` 源码后缀可再调整（成本＝一次脚本重跑） | — |
| 首次对外发布（含任何外部签署包）后 | 可在文档层加别名 | **禁止**修改 `.arb` magic、`ARB-v1-*` 签名域、`runtime_abi_v1`；语言名的修改只能以“新 CLI 名 + 旧名兼容期”方式进行 |
| M2 之后 | 增加新后缀别名（如 `.ucl` 与 `.cer` 并存） | 禁止移除已发布的扩展名映射 |

## 附录 A：第二轮审核最终问题清单（均已归入正文）

| 风险 ID | 风险级别 | 定稿规则位置 | 当前状态 |
|---|---|---|---|
| R-01 | P0 | 5.6～5.7 | `poll_budget` 不等于对同步机器码强制抢占；may_suspend 必须降低为 continuation |
| R-02 | P0 | 6.8～6.10 | Suspended≠Quiescent；不允许 await 隐式状态重入 |
| R-03 | P0 | 11.11～11.12 | code + drop glue + callbacks + old state 全链路强引用；先构造再发布整份 ActorExecutionContext |
| R-04 | P0 | 7.7～7.8 | 稳定 TypeId/字段 ID，双版本 Codec 与 Adapter，回滚也需要逆向兼容 |
| R-05 | P0 | 10.8～10.9 | 唯一 canonical Signed ContentRoot、防自引用/TOCTOU，先验签后装载 |
| R-06 | P0 | 9.6～9.7 | Windows 取消不等于完成；缓冲区 pin 直到 completion |
| R-07 | P0 | 14.4～14.5 | 受控 trap vs native fault，不能用 Actor 级隔离覆盖未知内存破坏 |
| R-08 | P1 | 4.9～4.10 | 求值/溢出/Drop/UTF-8/trait 等都需要 golden/negative 规则 |
| R-09 | P1 | 12.7～12.8 | 热升级与掉电恢复是不同保证；Durable Actor 单独事务协议 |
| R-10 | P1 | 6.9、16.5～16.6 | 层级资源预算、Correctness Hard Gate 与可测性能证据 |
| R-11 | P1 | 18.5～18.6、19.6～19.7 | 拆解为可验收任务依赖；不拿日历取代真实 Gate |

### 附录 A.1 当前仍需原型或 RFC 证据的开放问题

以下不是被“文档完成”就解决的问题，不应作为正式上线已验收事项：

1. **性能最优的公平让出机制**：M0 选 CPS/stackless，但 stackful fiber 是否在深度同步计算更好需要单独 POC。
2. **原生镜像卸载策略**：不同编译器/CRT/FFI/TLS/异常展开组合可能使 `.dll/.so` 永久保留更安全；必须做平台级 soak。
3. **跨版本状态快速路径**：M0 先使用 canonical codec；未来保守布局匹配可优化但必须保持等价语义。
4. **Actor 局部 GC**：先测试所有权/Arena/Shared 的真实业务开发复杂度和延迟，再决定是否引入精确根映射与 GC。
5. **细粒度 `.arb` 代码装载**：MVP 使用整镜像映射；ORC/JITLink 的跨平台对象卸载、符号重定位和调试要用真实试验验证。
6. **分布式真实交付保证**：Cluster membership、Directory、fencing、持久消息与 Idempotency 均是单独的 D 阶段工作。
7. **时限**：AI 可显著缩短样板代码工作，但不能替代负载测试和安全证明。工程排期须随 Gate 实测调整。
8. **挂起期可用性（ADR-014，v2.1 新增，最高优先级）**：`await` 期间是否允许受限并发派发，直接决定业务可用性、邮箱拒绝率与版本滞留集合；必须由 §6.11.5 的实验数据决定，不能在文档层拍板。
9. **让出机制选型（S0b，v2.1 前置）**：CPS 与 fiber 的对照结论必须早于 `ContinuationFrame` ABI 冻结，否则构成不可逆返工。
10. **驻留与回收的长期平衡（v2.1 新增）**：在“永不卸载最安全”与“周级发版必然累积”之间只能靠实测的驻留字节数、drain 时间分布与滚动重启成本来定，不可用文档承诺替代。
11. **命名终检（v2.2 更新）**：`ucell`/`ucellc`/`.cer`/`.arb` 的商标、包名、MIME 注册与扩展名占用需在法律与注册表层面实际检索。`.cer` 已知与 X.509 证书冲突，缓解措施见 `docs/NAMING.md` §4；**若 M0 冻结前无法接受该摩擦，应改用 `.ucl`**。本文的命名评估仅是工程视角初筛。

### 附录 A.2 最终验收场景（必须执行而非只写文档）

```text
[Build]     源码 → 编译 → game-v1.arb → 离线校验 → Runtime 启动
[Actor]     1000 个玩家 Actor，收发 RPC、计时器、Supervisor 重启
[Network]   Windows IOCP / Linux epoll TCP，连续连接保持
[Upgrade]   同一进程 Verify→Prepare→Activate→Quiescent Migrate→Commit
[Schema]    V1↔V2 消息转换，旧版 state 由 V1 codec 序列化再由 V2 migrator 构造
[Memory]    故障注入、Drop/Callback/Continuation 归属正确；旧版保留可解释
[Rollback]  不可逆外部副作用场景拒绝声称无损回滚
[Soak]      100 次及更多升级，资源/代码镜像/文件句柄数持续观测
[Evidence]  Golden tests + 竞态测试 + 模糊测试 + Win/Linux benchmark 机器可读报告
```

**最终结论**：采用**独立 Runtime + 单文件 `.arb` 原生应用包 + 可恢复 Actor 状态机 + 版本化 CodeImage + 双版本 Schema 适配 + 静默点事务迁移**。不选择“任意机器指令时刻换代码”，不允许跨版本裸内存布局假设，也不以热升级代替持久化。只要上述 Gate 未经源码级实证，通过文档评审不等于通过生产验收。
