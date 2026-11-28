# 性能测试与对照

这些 PowerShell 脚本从仓库根目录执行。Rust 侧测量程序由 Cargo 构建为 Release。部分对照需要 Erlang 的 `erl` 和 `erlc`。

| 场景 | 入口 |
| --- | --- |
| Rust、Erlang、ucell、C++ 四语言基础与端到端对照 | `node tests/performance/four-language/run.cjs` |
| 普通 VM 启用取消和截止时间时的吞吐量与实际取消延迟 | `cargo run --release --locked -p ucell-eval --example vm_control_bench` |
| 常驻 Actor 中的 VM、签名原生和 Erlang 延迟 | `pwsh -File tests/performance/hosted/run-windows.ps1` |
| 单节点和节点间 Actor 请求、TCP、延迟与吞吐 | `pwsh -File tests/performance/node-performance-windows.ps1` |
| ucell / Rust / Erlang 计数器与 TCP 工作负载 | `pwsh -File tests/performance/language-performance-comparison.ps1` |
| ucell / Rust / Erlang 集合遍历、构建和求和 | `pwsh -File tests/performance/collection-comparison-windows.ps1` |
| 两份构建交替 A/B | `pwsh -File tests/performance/actor-handoff-ab.ps1 -BeforeExecutable OLD -AfterExecutable NEW` |
| 同一 Handler 的普通 JIT、可恢复 JIT、256 步 Actor、Tokio 和 Erlang | [测试说明、重跑命令和逐请求原始数据](handler-jit/README.md) |
| Actor 等待策略对照 | `pwsh -File tests/performance/actor-wait-comparison.ps1 -OutputDirectory target/actor-wait` |
| 10 万 Actor 多载荷并发调度与内存统计（含 Erlang 对照） | `cargo run --release --locked -p ucell-eval --example actor_scale_bench -- --workers 4 --actors 100000` |
| P0/P2：内部 `send` 洪峰、100 万 Actor 密度、5,000 深度精确 `Ref` 与 200 持表者崩溃风暴（含 Erlang 对照） | `cargo run --release --locked -p ucell-eval --example p0_p2_bench -- --workers 4 --million 1000000` |
| P1：满载重计算公平抢占 P99 与 64 KiB / 256 KiB 大载荷跨 Actor 移交（含 Erlang 对照） | `cargo run --release --locked -p ucell-eval --example p1_bench -- --workers 4` |

跑分程序位于 [ucell-eval 的 Actor 基准](../../src/ucell-eval/examples/actor_bench.rs)、[ucell-distributed 的网络基准](../../src/ucell-distributed/examples/)和 [Erlang 对照源码](erlang/)。脚本支持调整预热、测量时长和重复次数。比较时保持这些设置和工作负载一致，并保留脚本输出的版本、协议配置和原始数据。[历史对照结果](../../docs/工程记录/Rust-Erlang-ucell性能对照-2026-11-13.md)

## 四语言基准

入口构建 Rust、Erlang、ucell 和 C++ 的实现，并依次运行，避免四种运行时互相争用 CPU。Windows 上需要 Node.js、Cargo、`rustc`、`erl`、`erlc` 和带链接工具链的 `clang++`。可用 `CXX` 指定兼容 Clang/GCC 命令行的 C++ 编译器。Rust 使用 `-O` 和 ThinLTO，C++ 使用 C++20 `-O3`，ucell 的进程内测试由 Release VM 执行 `.cer`，端到端场景走 `ucell run`。Erlang 进程内测试用单调度器，四工作者场景用四个调度器。

```powershell
node tests/performance/four-language/run.cjs
node tests/performance/four-language/run.cjs --quick
node tests/performance/four-language/run.cjs --with-native
node tests/performance/four-language/run.cjs --case indexed_update --case map_updates --seed 83
node tests/performance/four-language/run.cjs --case tcp_echo --samples 100 --output target/four-language-tcp
node tests/performance/four-language/run.cjs --baseline target/four-language-previous
```

| 计时口径 | 场景 | 同一份工作定义 |
| --- | --- | --- |
| 进程内 | `integer_branch`、`float_accumulate` | 有数据依赖的整数分支，以及浮点累加和比较 |
| 进程内 | `insertion_sort`、`binary_search` | 插入排序的完整有序结果，以及二分查找的命中和未命中 |
| 进程内 | `filter_map`、`indexed_update`、`map_updates` | 构建和筛选集合、对每个下标更新一次、Map 插入/覆盖/删除/查找 |
| 进程内 | `text_search`、`records_result`、`binary_roundtrip` | ASCII 拼接与搜索、记录分配与 `Result` 成功/失败、16 位大端编码解码 |
| 进程内 | `recursion`、`alloc_churn` | 朴素递归的调用总数（浅深度），以及分批创建、遍历、丢弃记录对象的分配压力 |
| 进程内 | `list_recursion`、`bitmix` | 递归堆类型的构建与求和，32 位混合运算加字节缓冲扫描 |
| 进程内 | `ok_path`、`error_path` | 同一校验函数在全成功与半数失败下的成本差，两侧计算量相同 |
| 端到端 | `startup`、`startup_medium`、`startup_large` | 启动新进程、返回正确值、退出。三档只改变源码体量，用于观察前端编译成本 |
| 端到端 | `file_pipeline` | 读取四块确定性输入，按序添加标记、拼接并写文件。驱动逐字节核对输出 |
| 端到端 | `worker_fanout` | 启动四个工作者、分发同样的四份计算并按请求顺序校验结果 |
| 端到端 | `tcp_echo` | 同一个本机 TCP 服务，连接、发送、关闭写端并读取到 EOF。服务与客户端都校验字节 |

进程内场景使用同一组规模、起始种子和每轮调用数。计时包含场景内的数据构建、计算和结果摘要，并由驱动用参考算法校验每一轮摘要。各语言使用自己的容器，例如 Rust/C++ 的动态数组和哈希表、Erlang 的 `array` 与 `maps`、ucell 的 `Vec` 与 `Map`，所以集合结果同时反映实现和容器。端到端场景计时包含进程创建、运行和退出，重复使用同一份文件，TCP 服务在计时前启动。

默认每个进程内场景三档规模，每档预热 2 轮、测量 7 轮、每轮 16 次调用。`--quick` 跑各场景的最小档，预热 1 轮、测量 3 轮。`--case` 可重复传入，`--batch`、`--warmup`、`--samples` 和 `--seed` 可覆盖相应参数。端到端场景每轮启动一次进程。至少 20 轮输出 p95，至少 100 轮输出 p99，均针对测量轮次。

结果保存在 `target/four-language-*`。`comparison.csv` 按场景并排给出四种实现的中位数，`samples.csv` 保留每轮原始计时和校验值，`summary.csv` 汇总范围、每单位开销及 ucell 的燃料和逻辑内存峰值，`environment.json` 记录工具、机器、种子及文件哈希。[四种实现与驱动](four-language/)

`--with-native` 给进程内场景增加 `ucell_native_us`。它把同一个 `.cer` 内核库用 LLVM 和 `-O3` 编译，再与 C++ 共用计时驱动和同一批种子。该列测量的是编译完成后的原生函数调用。端到端场景继续按原来的 CLI 与进程口径测量。内核库用到 `Heap` 等原生原语时，驱动构建并链接 Release 值运行库。可用 `UCELL_VALUE_RUNTIME_LIBRARY` 显式指定旧库，复现历史配置。`environment.json` 保存实际链接的静态库路径及哈希。`list_recursion` 的运行时间包含 Heap 载荷的编解码，比较历史结果时需核对运行库的构建配置。

`list_recursion` 每轮构建并遍历一条 64 节点的链，重复 `n / 64 + 1` 轮（整数除法）。例如 2,048 档实际创建 2,112 个节点。该组规模改变的是建链次数，测量链长增长时的开销需要单独改变链长。

`Heap` 用于跨边界自包含的便携堆节点：独立 AOT 与解释器均默认启用进程内惰性节点（$O(1)$ 打包/解包，跨 wire/JSON/边界时按需递归物化为逐字节一致的 28 字节头 + 128 位摘要便携格式；可用 `UCELL_HEAP_FAST=0` 关闭 AOT 惰性路径做对照）。进程内高频递归数据结构（链表、树、AST）推荐优先使用 `Owned<T>`（见 `owned_recursion`，AOT 性能与 Rust/C++ 同档）。

`--baseline DIR` 读取上一轮目录里的 `comparison.csv`，写出 `comparison-delta.csv`，并打印变化超过 5% 的格子，用于确认一次优化的收益没有被其他场景的退化抵消。

四种实现的编译参数对齐：Rust 用 `-C target-cpu=native`，C++ 与 ucell 原生路径共用 `-march=native`，都关闭浮点收缩（`-ffp-contract=off`）。

`startup`、`startup_medium`、`startup_large` 三档的返回值都是 42。后两档分别增加约 150 行带 trait、泛型和 `impl` 的源码，以及七个标准库模块的依赖闭包。Rust、C++ 和 Erlang 侧只做进程启动，因此这一组衡量的是"启动到能返回结果"的总成本，其中包含 ucell 的前端编译时间，不宜按算法成本解读。

已知限制：峰值内存目前只采集 ucell 的 VM 逻辑字节（`vm_peak_logical_bytes`），尚未采集各语言的 RSS 峰值；进程内场景不覆盖消息传递成本，Actor 的请求延迟与吞吐见常驻 Actor 基准。内核源码里逻辑运算符写 `andalso` / `orelse`，位运算写 `band` / `bor` / `bxor` / `bsl` / `bsr` / `bnot`。

## 普通 VM 字节码与调用帧

字节码覆盖 bool、i64、u64、f32、f64、分支、普通调用、标量打印和聚合读写。算术指令占 8 字节。加载时解析常量、分支目标和传参槽位。常规运行对支持的入口使用连续帧。执行器在 span 之间处理分支和标量 Phi，遇到调用、构造、打印或需要移动聚合值的 Phi 时回到外层。

字段读、变体判断、序列长度、序列取元素和 sum 取值可按静态类型编成 span 内指令，直接读取寄存器槽。普通字节码 VM 在预算宽裕时预检最多 32 个 span。启用取消或 deadline 时，执行器累计跨帧执行步数，在达到检查间隔后的下一批边界检查，打印和需要复制聚合值的操作也会先检查。预算紧张时逐 span 检查，用整个 span 作为最小计费单位。故障所在 span 的计数可以包含未执行的指令，逻辑内存峰值也可以包含为整批预留的临时空间。含不支持的指令或调用目标的入口在执行前选择 MIR 路径。

普通字节码把含一至四个 `i64`、`u64`、`bool`、`f32` 或 `f64` 字段的 struct 内联到寄存器槽，`Vec<Struct>` 使用连续的 32 字节记录。追加时可移动的向量复用原有缓冲，快照保留自己的内容。一次执行最多缓存一个已释放的记录缓冲，上限 64 KiB，内存紧张时释放。宿主边界按需转换为公共 `Value`。长记录向量的复制和边界转换分批检查取消与 deadline。

四语言运行后可用 `node tests/performance/four-language/vm-engines.cjs <结果目录>` 复测。用同一份 `kernels.cer` 交替跑 MIR、独立帧字节码和连续帧字节码，另跑 Erlang。每种方式取 20 个正式样本的中位数，校验结果摘要，并记录各自的 ATP 和逻辑内存峰值。两种字节码方式共用执行器和计量逻辑。脚本要求测试入口实际进入字节码。

## 普通 VM 的取消与截止时间

`cargo run --release --locked -p ucell-eval --example vm_control_bench` 在同一进程中交替测量三种配置。分别关闭控制选项、设置始终为 `false` 的取消标志、设置足够远的 deadline。每种配置预热 2 轮，取 9 轮中位数，并核对返回值、输出、燃料、步数和逻辑内存。

取消延迟用独立线程给正在执行的标量循环设置取消标志，从发送标志计时到 VM 返回 `E_CANCELLED`。报告 100 次有效样本的 p50、p95、p99 和最大值，同时核对取消前输出。样本受操作系统调度影响，单个 Rust 集合原语的取消延迟需要另测。

## 常驻 Actor 基准

Windows 脚本以单个 Actor、一条在途请求测量整数分支 Handler。ucell 分别使用 VM、签名 stackless 原生和签名同步原生 Handler，Erlang 使用常驻进程与邮箱。每条回复和完成计数都会校验。两条原生路径都会切换到第二个签名版本，检查同一个 Actor 地址、累积状态及切换前提交的回复。

```powershell
pwsh -File tests/performance/hosted/run-windows.ps1 -Items 8192 -Calls 1024
```

在 PowerShell 中可对同一批签名包比较调度片大小。`-BeforeStackless` 接收上一轮的结果目录，从中加载原来的 `worker-v1.arb` 和 `worker-v2.arb`，使用同一个宿主复测。

```powershell
& ./tests/performance/hosted/run-windows.ps1 -SchedulerBudgets 16,256,16384 `
    -BeforeStackless target/hosted-previous
```

CSV 的 `scheduler_budget` 列记录解释和 stackless 路径每个调度片最多可执行的 MIR 步数，默认 16。同步原生和 Erlang 的行留空。运行日志提供每次请求实际使用的调度片数。

结果包含请求速率、p50、p95 和 p99。编译和进程启动在计时区间之外。Erlang 时钟信息随结果保存，在单次延迟接近时钟分辨率时，优先比较整批请求的速率。这个用例用于测量实际托管路径的单 Actor 成本。高并发、网络流量和生产尾延迟需要另外加压验证。

对计算密集型 stackless Actor，可用 `CooperativeVmActor::set_native_slice_budget` 单独配置步数，上限为创建 Actor 时指定的 `quantum`。传入 `None` 恢复调度器预算。下面的命令固定调度器预算，比较四档原生步数，其中 0 代表沿用调度器预算。

```powershell
& ./tests/performance/hosted/run-windows.ps1 -SchedulerBudgets 16 -NativeSliceBudgets 0,256,1024,16384
```

`native-slices.csv` 记录单 Actor 吞吐和往返延迟。`mixed-slices.csv` 用一个工作线程运行两个计算 Actor 和一个短消息 Actor。每轮向两个计算 Actor 各发一条请求，观测到第一个开始执行后发送短消息，从发送前计时到短消息 Handler 入口，记录 p50、p95、p99 和长请求吞吐。

## 集合回归基准

三种实现读取 512、2,048 和 8,192 个连续整数，保留偶数并计算 `x * 3 + 1`。生成集合的两种写法分别为推导式（Rust 用迭代器链）和手写循环（Erlang 用尾递归和反转结果）。另测只求和的遍历。各实现都核对输出元素的顺序和值，求和基准核对总和。[.cer 工作负载](collections/workload.cer) · [Rust](collections/rust_bench.rs) · [Erlang](erlang/collection_compare.erl)

ucell 有两条测量路径。普通 Typed MIR VM 使用发行版分配器，计时包含入口参数验证与复制。LLVM 原生路径由 Clang 以 `-O2` 构建，计时只包括内核调用。Rust 用优化的原生程序和 `Vec<u64>`，Erlang 用单调度器和链表。各实现都在计时前准备输入并预热，报告 7 轮的中位数。Rust 和 Erlang 每轮聚合 2,000 次调用，结果释放或垃圾回收计入各自运行成本。两条 ucell 路径每轮计时一次执行，结果核对和调用方释放在计时后。耗时比较针对同样的业务操作和各语言常用容器，燃料仅用于 VM 的版本间回归。

脚本需要 `clang`、`erl` 和 `erlc`，将原始 CSV、汇总、工具版本以及 `ucell-bench.exe`、`ucell-native-bench.exe` 保存到 `target/collection-comparison-*`。保留这两个可执行文件即可在下一次测量时重跑基线。

```powershell
pwsh -File tests/performance/collection-comparison-windows.ps1 `
    -BeforeExecutable target/previous/ucell-bench.exe `
    -BeforeNativeExecutable target/previous/ucell-native-bench.exe
```

## 百万 Actor 并发调度与 Erlang OTP 对照（P0 / P1 / P2）

用于验证单 VM 一套 Actor 系统、无全局 STW `Shared GC`、无锁 MPSC 直投邮箱、内联同步 `send` 与写时复制 `SharedBytes`（Refc Binary）在高并发与百万 Actor 密度下的真实表现，并与 Erlang OTP（同为 4 调度器线程 `+S 4:4`）进行同口径对照。

源码位置：
- UCell VM 压测程序：[actor_scale_bench.rs](../../src/ucell-eval/examples/actor_scale_bench.rs) · [p0_p2_bench.rs](../../src/ucell-eval/examples/p0_p2_bench.rs) · [p1_bench.rs](../../src/ucell-eval/examples/p1_bench.rs)
- Erlang OTP 对照程序：[scale_compare.erl](erlang/scale_compare.erl) · [p0_p2_compare.erl](erlang/p0_p2_compare.erl) · [p1_compare.erl](erlang/p1_compare.erl)

### 复现命令（PowerShell）

```powershell
# 1. P0 + P2：内部 send 洪峰、100 万 Actor 创建/RSS/随机唤醒、5,000 深度精确 Ref、200 持表者崩溃风暴
cargo run --release --locked -p ucell-eval --example p0_p2_bench -- --workers 4 --million 1000000

# 2. P1：4 线程满载重计算下短 Actor 公平抢占 P99，以及 64 KiB / 256 KiB 大载荷跨 Actor 移交
cargo run --release --locked -p ucell-eval --example p1_bench -- --workers 4

# 3. 10 万 Actor 多载荷（标量 / Struct / Binary / Map）并发调度与内存统计
cargo run --release --locked -p ucell-eval --example actor_scale_bench -- --workers 4 --actors 100000

# 4. Erlang OTP 同口径对照（需已安装 erlc 与 erl，输出至 target/erl-bench）
New-Item -ItemType Directory -Force target/erl-bench | Out-Null
erlc -o target/erl-bench tests/performance/erlang/p0_p2_compare.erl tests/performance/erlang/p1_compare.erl tests/performance/erlang/scale_compare.erl
erl -noshell +S 4:4 +P 2000000 -pa target/erl-bench -eval "p0_p2_compare:main(), init:stop()."
erl -noshell +S 4:4 -pa target/erl-bench -eval "p1_compare:main(), init:stop()."
erl -noshell +S 4:4 -pa target/erl-bench -eval "scale_compare:main(), init:stop()."
```

### 覆盖场景说明

| 编号 | 场景 | 关注指标 |
| --- | --- | --- |
| `P0-1` | `p0_internal_send_burst` | 8 对 Actor 在 4 工作线程下执行 160,000 条纯内部 `send(target, Sink::Push(1))` 的总吞吐与发送端耗时 |
| `P0-2` | `p0_million_actors` | 单 VM 连续创建 1,000,000 个真实 Actor 的总耗时、RSS 增量（每 Actor 字节数）及随机唤醒 10,000 个耗时 |
| `P0-3` | `p0_deep_ref_selective` | 5,000 条无关消息积压下按精确 `Ref` 选择性接收 2,000 次的吞吐与 P50/P95/P99 |
| `P1-1` | `p1_preemption_p99` | 8 个重计算 Actor（8,192 步 LCG 循环）打满 4 线程时，独立短 Actor 的 P50/P95/P99 与长请求吞吐 |
| `P1-2` | `p1_large_payload_64k` / `256k` | 4 对 Actor 高频跨边界移交 64 KiB（4,000 次）与 256 KiB（2,000 次）`Binary` 的吞吐、有效带宽与 RSS 增量 |
| `P2-1` | `p2_table_crash_storm` | 200 个持表 Actor 并发创建/写表/崩溃回收风暴期间，独立玩家 Actor 的 P50/P95/P99 |

### 实测基线参考（Windows x86_64，4 工作线程，以 UCell VM = `1.00x` 为基准）

| 场景 | UCell VM (`1.00x`) | Erlang OTP | Erlang 相对 VM 消耗倍数 |
| --- | ---: | ---: | ---: |
| `P0-1` 内部 16 万条 `send` 洪峰 | **2,787,223 msgs/s** (57.4 ms，发送端 23.1 ms) | 23,674,242 msgs/s (6.76 ms) | **0.12x** |
| `P0-2` 100 万 Actor 创建耗时 | **846.8 ms** (118.1 万/s) | 1,068.9 ms (93.6 万/s) | **1.26x**（UCell 更快） |
| `P0-2` 100 万 Actor 内存增量 | **944.7 MiB** (990.6 B/个，结构 800 B) | 2,542.7 MiB (2,666 B/个) | **2.69x**（UCell 省 62.8%） |
| `P0-2` 100 万池随机唤醒 1 万个 | **6.90 ms** | 8.50 ms | **1.23x**（UCell 更快） |
| `P0-3` 5,000 深度邮箱精确 `Ref` | **4,133,085 ops/s** (P99 0.20 µs) | 2,790,179 ops/s | **1.48x**（UCell 更快） |
| `P1-1` 满载重计算下短 Actor P99 | **26.1 µs** (P50 8.9 / P95 18.9 µs) | 204.8 µs *(注：Windows 时钟量化)* | **7.85x**（UCell 尾延迟极稳） |
| `P1-2` 64 KiB 大载荷跨 Actor | **56,670 ops/s** (**3,542 MiB/s**，RSS +244 KiB) | 4,882,812 ops/s | **0.012x** |
| `P1-2` 256 KiB 大载荷跨 Actor | **55,611 ops/s** (**13,903 MiB/s**，RSS +928 KiB) | 4,882,812 ops/s | **0.011x** *(64K/256K 恒定 O(1) 零拷贝)* |
| `P2-1` 200 持表者崩溃风暴玩家 P99 | **3.1 µs** (P50 2.1 / P95 2.4 µs) | — | 零抖动 |
