# UCell 统一研发执行计划（基于 01–04 文档与源码核验）

* **基准分支与提交**：`opt/actor-runtime-performance-20261129`（`HEAD = 595d8d2`，已完成 Linux 原生 AOT 链接修复、`compiler-native-linux.sh`、`native-linux` CI 门禁、Rust 1.100 警告与 Clippy 清零）

* **规划来源**：整合 `UCell_01`（RV-00\~16）、`UCell_02`（LC-00\~30）、`UCell_03`（MEM-01\~18）、`UCell_04`（AUD-01\~32 / EX-01\~30）及源码交叉核验补充的 4 项遗漏隐患

* **范围决策**：

  * **品牌更名（`Cel_05` / `Ucel_05`）暂缓**：本计划全程沿用现有 `ucell` / `.cer` / `.ucm` / `.ucp` / `.arb` / `ucell.config` / `ucell.lock` 命名体系，避免与安全修复和编译器改造交叉返工。

  * **执行原则**：正确性与内存安全 > 资源有界 > 数据驱动的性能优化 > 语法扩张；每个批次必须附带自动化回归测试，Linux + Windows 双平台 `cargo clippy --workspace --all-targets --all-features --locked -- -D warnings` 与原生 AOT 门禁保持绿灯。

## 总体路线图（5 阶段 · 18 批次）

| 阶段 | 核心主题 | 对应原文档编号 | 目标与退出门禁 | 
| ----- | ----- | ----- | ----- | 
| **Phase 1** | **语法完善与语法级性能优化（当前第一步）** | `LC-00~09`, `LC-11(子集)`, `LC-13`, `AUD-29` | 修齐前端语义缺陷、收敛共享 Typed HIR、落地推导式零无用分配与单缓冲格式化、统一多子句/模式决策 | 
| **Phase 2** | **无 GC 内存管理与硬泄漏止血** | `MEM-01~05`, `MEM-07~09`, `MEM-11`, `MEM-15~17`, `AUD-08/09` | 修齐 RC 边界与 `heap_fast.rs` 隐患、清理孤立模块、冷态缓存驱逐与 `CodeImage` 解 pin、MIR Last-use/RC 消除、大对象异步回收 | 
| **Phase 3** | **并发语义与锁竞争优化** | `RV-01~04`, `MEM-03`, `AUD-03~06`, `AUD-14`, `AUD-32` | 消除 `close_locked` 泄漏、分片/epoch Gate 准入、去 `Owner::state.actors` 全局锁双写、`CellTable` 分片、去 MPSC 持锁自旋、锁外 Drop | 
| **Phase 4** | **数据驱动的运行时性能优化** | `RV-06~15`, `MEM-06/10/12~14`（数据门控） | 5 轮同机 profiling 基线 → 整数路由、标量状态布局、deadline 定时器、百万 Actor 冷热分离；高复杂度项无实测证据不立项 | 
| **Phase 5** | **全仓功能审核、安全加固与双平台终验** | `AUD-10~28`, `AUD-30~31`, `EX-04/05/10~21/30` | 包/CLI/发布计数器/依赖锁/文件 TOCTOU/mTLS/标准库确定性修复、架构去重收口、跨子系统组合测试与长稳验收 | 

## Phase 1：语法完善与语法级性能优化（第一步）

> **策略**：先止血已有语法 Bug 并补齐缺失的共享 Typed HIR 中间层（避免 `ucellc-mir` 与 `ucellc-async-mir` 双份维护），再优先收割“高 ROI、低多后端冲突”的语法优化（推导式 Discard 消除、单缓冲字符串格式化、多子句与模式决策），将高复杂度语言扩张（`LC-16~26`）移出本阶段。

### P1-B1：前端语义缺陷修复与五后端支持矩阵（`LC-00` + `LC-01`）

* **改动位置**：

  * `src/ucellc-parser/src/syntax_sugar.rs`（35-36, 77-78, 99-140 行）：修正区间 `for` 的求值顺序（先求 start 再求 end）；补齐字符串插值转义（`\x` / `\u`）并修复插值降级缺陷。

  * `src/ucellc-parser/src/lib.rs`（568-695 行）：修复多子句函数参数类型被后续子句覆盖（L644）及返回类型仅取首个非空（L647）的校验缺口。

  * `docs/language/语法审计.md`、`docs/language/泛型Shared载荷.md`：同步已实现的 `for i in 0..n` / `..=` 并清理过时 `Shared<T>` 描述。

* **门禁**：建立覆盖 **Sync 解释器 / Cranelift JIT / Resumable JIT / LLVM AOT / Async Actor** 5 条执行管线的自动化差分支持矩阵测试。

### P1-B2：共享 Typed HIR 收敛与 `ResultDemand` / 效果分析（`LC-02` + 整合 `ucellc-effects`）

* **改动位置**：

  * `src/ucellc-hir/src/lib.rs`、`src/ucellc-effects/src/lib.rs`：将当前仅挂在 AST 上的校验器收敛为可共享的 Typed HIR 视图（携带解析后类型、基础效果标记与 `ResultDemand`：Value / Discard / LenOnly / Fold），供 `src/ucellc-mir/src/nested.rs` 与 `src/ucellc-async-mir/` 共同消费，消除双份 AST 重复推断。

* **门禁**：同步/异步前端对同一表达式产出一致的类型与效果判定，全量编译器单元测试绿灯。

### P1-B3：推导式无用结果消除 + 单缓冲字符串格式化（`LC-03` + `LC-09` + `AUD-29`）

* **改动位置**：

  * `src/ucellc-mir/src/nested.rs`（764-812, 2307-2311 行）与 `src/ucellc-async-mir/src/control_propagation.rs`（76-106 行）：当推导式处于 `ResultDemand::Discard`（表达式语句丢弃结果）时，直接生成循环体而不构造 `VecNew`/`MapNew`/`BinaryNew` 临时容器。

  * `src/ucellc-hir/src/lib.rs`（1034-1065 行）与字符串降级路径：将字符串插值从链式 `str_concat` 升级为单缓冲 `StringBuilder`/预估容量追加，支持标量与常见类型格式化。

* **门禁**：同步、异步、VM、Cranelift JIT、LLVM AOT 差分输出 100% 一致；微基准验证 Discard 推导式与多段插值的堆分配次数降为 0 / 单次。

### P1-B4：统一模式决策 IR、多子句与 `name/arity` 重载 + 推导式融合（`LC-05` + `LC-04`）

* **改动位置**：

  * `src/ucellc-parser/src/lib.rs`、`src/ucellc-hir/`、`src/ucellc-mir/`：统一 `case`/`if`/多子句函数的模式决策树降级，完善多参多子句与 `name/arity` 重载分派。

  * `src/ucellc-mir/src/nested.rs`：基于 `ResultDemand` 落地推导式容量推导（已知长度来源预分配）与 `sum`/`count`/`any`/`all` 等内建归约融合（暂不新增 `reduce` 关键字）。

* **门禁**：多子句常量表 O(1) / 动态二分树行为不回退；推导式归约中间容器分配归零。

### P1-B5：核心表达力补齐与低风险原地优化（`LC-06` + `LC-07` + `LC-08` + `LC-11(安全子集)` + `LC-13`）

* **范围**：

  * `LC-06`：`maybe`、`is`、`in` 表达式降级；

  * `LC-07`：显式 `: _` 返回类型推导、安全数值转换；

  * `LC-08`：结构体默认值与更新语法（命名/默认参数可按需拆分）；

  * `LC-11`（安全子集）：扩展 `src/ucellc-mir/src/vector_liveness.rs` 的最后使用 Move 与原地更新，引入只读 `&` 与 `move` 遍历（**暂不开放通用 `&mut` 借用**，等待 Phase 5/独立轨道的 Typed MIR 借用证明）；

  * `LC-13`：Actor 调用糖与统一 `std_gen_server::CallError` 映射。

* **明确移出 Phase 1（延后按 RFC 评估）**：`LC-12` 单位字面量、`LC-14` 异步可取消 `defer`、`LC-15` 完整 Actor Protocol 事务、`LC-16~26`（Const 泛型、值域类型、SoA/SIMD、Stream、卫生宏、`Frozen<T>` 完整语法）。

## Phase 2：无 GC 内存管理与硬泄漏止血

> **策略**：先堵住 `heap_codec.rs` 和 `heap_fast.rs` 的高危安全与永久泄漏，再解决冷态 Actor pin 死旧代码镜像的问题，随后吃掉 MIR 层与 `Owned` 的确定性内存红利。

### P2-B1：RC 安全、非原子竞态与永久泄漏止血（`MEM-02` + `AUD-08/09` + 核验补充）

* **改动位置**：

  * `src/ucellc-mir/src/heap_codec.rs`（248-571 行）：为 RC 加减增加上溢/下溢检查；修复 `OwnedHandle::clone` 静默忽略 `owned_retain_raw` 返回值；将 30 位 generation 回绕改为安全退休/隔离；为 `shape_cache()` 增加容量上界或版本绑定淘汰。

  * `src/ucell-value-runtime/src/heap_fast.rs`（134-136, 157-199 行）：审定并加固 native snapshot refcount 的跨线程原子性边界（禁止非原子 RC 句柄跨线程传递）；消除 `PLANS` 的 `Box::leak` 永久驻留，改为绑定 `CodeImage` 生命周期或有界缓存。

  * `src/ucell-memory/src/lib.rs`：明确处置当前全仓 0 引用的孤立 crate（合并 `SharedBytes` 定义或下线隔离，消除与 `ucellc-mir/src/sum_layout.rs` 的双份分叉）。

### P2-B2：最小内存观测基线与冷态缓存驱逐（`MEM-16` + `MEM-07` + `MEM-15`）

* **改动位置**：

  * 分片内存观测计数器（区分 live、pool、retired、RSS 与 `meter` 开关差异）。

  * `src/ucell-nested-vm/src/async_actor.rs`（199-201, 831-870 行）：为 `hot_state`、`cached_burst`（内含 `Frame -> Arc<CodeImage>`）、`spare_buffers` 增加空闲驱逐策略，既压低百万空闲 Actor RSS，又防止冷态 Actor 无限期 pin 住旧版 `CodeImage` 导致热更新无法卸载。

  * `src/ucell-nested-vm/src/shared_session.rs`（87-97 行，`MEM-01`）：核对并清理遗留的 Shell `Shared` 可达性图遍历死代码。

### P2-B3：消除 `Owned` 冗余复制、MIR Last-use/RC 消除与大对象异步回收（`MEM-05` + `MEM-08/09` + `MEM-11`）

* **改动位置**：

  * `src/ucellc-mir/src/heap_codec.rs`（493, 545 行）：消除 `cell_alloc_shared` / `cell_read` 的无条件 `value.clone()`，改为所有权转移与只读视图。

  * `src/ucellc-mir/src/heap_ownership.rs` + `vector_liveness.rs`：实现跨基本块 Last-use 提前释放与冗余 Retain/Release 对消除。

  * 复用 `src/ucell-nested-vm/src/concurrent/reclaim.rs` 的有界后台回收模式，扩展至深层 `Owned` 链与大型 Vec/Map，确保**析构前继续计入配额**且**所有异步回收任务持有 `CodeImage` pin**。

## Phase 3：并发语义与各种锁的优化

> **策略**：先修 `close_locked` 泄漏和 Gate/锁序正确性，再去全局大锁与持锁自旋，确保多核吞吐与热更新排空语义同时成立。

### P3-B1：关闭取消泄漏修复与热更新 Gate 无热点准入（`RV-01` + `AUD-03` + 核验补充）

* **改动位置**：

  * `src/ucell-nested-vm/src/scheduled_actor.rs:733`：`close_locked` 清理 `direct_refs` 时改为 `drain()` 并逐条调用 `DirectRefEntry::cancel()`，修复调用方关闭导致目标请求挂起泄漏。

  * `src/ucell-nested-vm/src/scheduled_actor_release.rs`（10-26, 88-111 行）：为 `Gate::admit` 引入**分片/per-worker 或 epoch 准入计数**（直接规避单全局原子计数在多核下的 cache-line 弹跳），并统一全入口锁序，消除 `active == false` 时的排空竞态。

### P3-B2：全局大锁拆解与 MPSC 无阻塞折叠（`RV-04` + `MEM-03` + 核验补充）

* **改动位置**：

  * `src/ucell-nested-vm/src/scheduled_actor.rs`（196, 280, 153, 193, 304, 349 行）：评估并移除 `Owner::state.actors` 在 `ActorDirectory` 之外的 `BTreeMap` 双份存储与全局 `Mutex` 争用。

  * `src/ucellc-mir/src/heap_codec.rs`（`MEM-03`）：按实测争用将全局 `Mutex<CellTable>` 改为分片表。

  * `src/ucell-nested-vm/src/scheduled_actor.rs`（626, 639, 811, 1420-1425 行）与 `mpsc_inbox.rs`（176-192, 217-247 行）：消除普通 call 持 `self.state` 锁时调用 `fold_directs_for_ordering` 触发的自旋/yield；补齐 `close()` 与 `push()` 的 seal/retire 握手。

### P3-B3：等待分类、直接 RPC 字节配额与 FFI/Table 锁边界（`RV-02` + `RV-03` + `AUD-04/05/14/32`）

* **改动位置**：

  * `src/ucell-nested-vm/src/scheduled_actor.rs`（1039, 1448 行）与 `scheduled_actor_release.rs:39`：统一逻辑 `WaitSource` 分类（区分标准库 I/O 与 RPC），对齐 `drive_locked` 停驻与 `settled()` 判定。

  * `src/ucell-nested-vm/src/scheduled_actor.rs`（893, 1288 行）与 `wait_registry.rs`：直接 Ref 回复接入统一 `reply_budget` 字节配额（不再仅限 4096 条目数）。

  * `src/ucell-nested-vm/src/nif.rs`（67-100, 152-155 行）：NIF 表改为按 VM/`CodeImage` 隔离，将旧 `Arc<LoadedNif>` 的析构移出写锁；收敛 `src/ucell-table/src/lib.rs` 的 `with`/`update` 锁内回调重入风险。

## Phase 4：数据驱动的运行时性能优化

> **硬规则**：必须先完成 P4-B1 的同机 5 轮 A/B 基线与 profiling 归因，后续每个优化项必须以真实吞吐/尾延迟/RSS 数据验证收益；收益不达标或引入高复杂度的项直接回退或冻结。

### P4-B1：正式同机性能基线与热点归因（`RV-06` + `EX-22`）

* 基于现有 `src/ucell-eval/examples/{actor_profile,actor_bench,actor_scale_bench,p0_p2_bench,p1_bench}.rs` 建立同机 5 轮独立进程交替运行脚本，分离真实单请求 RTT 与聚合 `wall/ops`，分别记录 Linux RSS/PSS 与 Windows Private Bytes。

### P4-B2：高确定性热路径优化（`RV-08` + `RV-09(A/B)` + `RV-10(前半)` + `RV-12`）

* **整数路由替换指针缓存（`RV-08`）**：用编译期/JIT 整数 `HandlerId` 替代 `scheduled_actor.rs`（1212-1285, 1352-1363 行）脆弱的 `callee.as_ptr()` 字符串路由缓存。

* **标量原生状态布局（`RV-09` Phase A/B）**：落地纯标量 Actor 状态的紧凑原生槽布局（暂不引入复杂 Owned 原地回滚）。

* **定时器按 next deadline 休眠（`RV-10`）**：改造 `src/ucell-nested-vm/src/wait_timer.rs`（消除固定 5ms tick 与硬编码 `limit=256` 吞吐天花板，及时清理 stale entries）。

* **Actor 冷热分离（`RV-12`）**：将低频调试/升级/统计字段从 `ScheduledActor` 拆出按需分配，压低百万 Actor 常驻内存。

### P4-B3：强数据门控项（仅当 P4-B1/B2 证明仍为 Top 瓶颈时才立项）

* `RV-07`（分段 MPSC 队列）、`MEM-06`（仅先试同步不逃逸 POD Arena，慎碰跨 `await` 通用 Arena）、`MEM-12/13`（在 MiMalloc + `mpsc_inbox` 两级池之后评估是否自研分级池）、`RV-11`（调度器亲和性）、`RV-13`（网络 scatter/gather + `IoData`）、`RV-14`（百万 Actor 渐进式热更新）、`RV-15`（JIT 磁盘缓存）。

## Phase 5：全仓功能审核、安全加固与双平台终验

> **策略**：收口 `UCell_04` 审计中剩余的工程安全、发布持久化、网络/分布式、标准库确定性与多代组件去重，并行推进 Typed MIR 借用检查（shadow checker），最终完成全仓验收。

### P5-B1：包格式、CLI、发布持久化与依赖锁安全加固（`AUD-12/16/18/19`）

* `src/ucellc-project/src/bundle.rs`（303, 326-328 行）与 `src/ucell-cli/src/main.rs`（43, 62, 73, 90 行）：`.ucp` 解包改为流式有界读取、checked `count`、校验重复模块/未知 flag/尾部字节；收紧 CLI 文件大小与递归深度限制。

* `src/ucell-eval/src/release_journal.rs`（33, 46-50 行）：临时文件增加原子递增 nonce（`tmp.<pid>.<nonce>`），改为平台原子替换（去除 `remove_file` 回退），并评估与 `src/ucell-counter/src/lib.rs` 合并。

* `src/ucellc-project/src/deps.rs`（69-108 行）：真正读取并校验 `ucell.lock`，不再吞掉子依赖配置解析错误。

### P5-B2：文件/缓存边界、Native ABI 重入与分布式传输安全（`AUD-10/11/13/15/20`）

* `src/ucell-nested-vm/src/std_io.rs`（477-521 行）与 `src/ucell-cache/src/lib.rs`（36-38 行）：收紧根目录文件打开防 TOCTOU；`ucell-cache` 改为在 `canonicalize()` 之前检查并拒绝 symlink。

* `src/ucell-native-adapter/src/lib.rs`（27-58 行）：明确并验证 `BufferTooSmall` 下的无副作用重入契约。

* `src/ucell-tls/src/lib.rs` 与 `src/ucell-distributed/src/transport.rs`：补齐 mTLS 客户端证书校验与生产强制 TLS profile；为 `src/ucell-wire/src/lib.rs` 补齐 Schema 退休窗口。

### P5-B3：标准库确定性修复、架构去重与长周期验证（`AUD-22/24/25/26/27/28/31` + `AUD-02` + `EX-30`）

* `stdlib/std/lists.cer`（107-132 行）：修复 `seq`/`seq_step` 末尾 `cur += incr` 溢出；`stdlib/std/rand.cer`（28, 33, 54 行）：修复全宽范围溢出与取模偏差；`src/ucellc-mir/src/codecs/zip.rs` & `stdlib/std/zip.cer`：累计解压预算前移与按需定位。

* 架构收敛：基于 `cargo metadata` 依赖图清理/归档无用原型 crate，合并重复 HTTP 解析器（`ucell-protocol` vs `ucellc-mir/http.rs`）。

* 独立轨道推进 Typed MIR 借用检查器（`AUD-02` / `EX-06`），先以 shadow checker 模式全仓差分验证。

* 终验门禁：补齐 Linux 侧 `stdout-checks`/`dynamic-checks`/`vm-native-upgrade` 集成脚本，双平台跑通全仓 `cargo test --workspace --all-features --locked`、AOT 门禁与跨子系统组合测试（X-01\~X-15）。