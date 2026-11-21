# 性能测试与对照

这些 PowerShell 脚本从仓库根目录执行。Rust 侧测量程序由 Cargo 构建为 Release。部分对照需要 Erlang 的 `erl` 和 `erlc`。

| 场景 | 入口 |
| --- | --- |
| Rust、Erlang、ucell、C++ 四语言基础与端到端对照 | `node tests/performance/four-language/run.cjs` |
| 常驻 Actor 中的 VM、签名原生和 Erlang 延迟 | `pwsh -File tests/performance/hosted/run-windows.ps1` |
| 单节点和节点间 Actor 请求、TCP、延迟与吞吐 | `pwsh -File tests/performance/node-performance-windows.ps1` |
| ucell / Rust / Erlang 计数器与 TCP 工作负载 | `pwsh -File tests/performance/language-performance-comparison.ps1` |
| ucell / Rust / Erlang 集合遍历、构建和求和 | `pwsh -File tests/performance/collection-comparison-windows.ps1` |
| 两份构建交替 A/B | `pwsh -File tests/performance/actor-handoff-ab.ps1 -BeforeExecutable OLD -AfterExecutable NEW` |
| Actor 等待策略对照 | `pwsh -File tests/performance/actor-wait-comparison.ps1 -OutputDirectory target/actor-wait` |

跑分程序位于 [ucell-eval 的 Actor 基准](../../src/ucell-eval/examples/actor_bench.rs)、[ucell-distributed 的网络基准](../../src/ucell-distributed/examples/)和 [Erlang 对照源码](erlang/)。脚本支持调整预热、测量时长和重复次数。比较时保持这些设置和工作负载一致，并保留脚本输出的版本、协议配置和原始数据。[历史对照结果](../../docs/工程记录/Rust-Erlang-ucell性能对照-2026-11-13.md)

## 四语言基准

入口构建 Rust、Erlang、ucell 和 C++ 的实现，并依次运行，避免四种运行时互相争用 CPU。Windows 上需要 Node.js、Cargo、`rustc`、`erl`、`erlc` 和带链接工具链的 `clang++`。可用 `CXX` 指定兼容 Clang/GCC 命令行的 C++ 编译器。Rust 使用 `-O` 和 ThinLTO，C++ 使用 C++20 `-O3`，ucell 的进程内测试由 Release VM 执行 `.cer`，端到端场景走 `ucell run`。Erlang 进程内测试用单调度器，四工作者场景用四个调度器。

```powershell
node tests/performance/four-language/run.cjs
node tests/performance/four-language/run.cjs --quick
node tests/performance/four-language/run.cjs --with-native
node tests/performance/four-language/run.cjs --case indexed_update --case map_updates --seed 83
node tests/performance/four-language/run.cjs --case tcp_echo --samples 100 --output target/four-language-tcp
```

| 计时口径 | 场景 | 同一份工作定义 |
| --- | --- | --- |
| 进程内 | `integer_branch`、`float_accumulate` | 有数据依赖的整数分支，以及浮点累加和比较 |
| 进程内 | `insertion_sort`、`binary_search` | 插入排序的完整有序结果，以及二分查找的命中和未命中 |
| 进程内 | `filter_map`、`indexed_update`、`map_updates` | 构建和筛选集合、对每个下标更新一次、Map 插入/覆盖/删除/查找 |
| 进程内 | `text_search`、`records_result`、`binary_roundtrip` | ASCII 拼接与搜索、记录分配与 `Result` 成功/失败、16 位大端编码解码 |
| 端到端 | `startup` | 启动新进程、返回正确值、退出 |
| 端到端 | `file_pipeline` | 读取四块确定性输入，按序添加标记、拼接并写文件。驱动逐字节核对输出 |
| 端到端 | `worker_fanout` | 启动四个工作者、分发同样的四份计算并按请求顺序校验结果 |
| 端到端 | `tcp_echo` | 同一个本机 TCP 服务，连接、发送、关闭写端并读取到 EOF。服务与客户端都校验字节 |

进程内场景使用同一组规模、起始种子和每轮调用数。计时包含场景内的数据构建、计算和结果摘要，并由驱动用参考算法校验每一轮摘要。各语言使用自己的容器，例如 Rust/C++ 的动态数组和哈希表、Erlang 的 `array` 与 `maps`、ucell 的 `Vec` 与 `Map`，所以集合结果同时反映实现和容器。端到端场景计时包含进程创建、运行和退出，重复使用同一份文件，TCP 服务在计时前启动。

默认每个进程内场景三档规模，每档预热 2 轮、测量 7 轮、每轮 16 次调用。`--quick` 跑各场景的最小档，预热 1 轮、测量 3 轮。`--case` 可重复传入，`--batch`、`--warmup`、`--samples` 和 `--seed` 可覆盖相应参数。端到端场景每轮启动一次进程。至少 20 轮输出 p95，至少 100 轮输出 p99，均针对测量轮次。

结果保存在 `target/four-language-*`。`comparison.csv` 按场景并排给出四种实现的中位数，`samples.csv` 保留每轮原始计时和校验值，`summary.csv` 汇总范围、每单位开销及 ucell 的燃料和逻辑内存峰值，`environment.json` 记录工具、机器、种子及文件哈希。[四种实现与驱动](four-language/)

`--with-native` 给进程内场景增加 `ucell_native_us`。它把同一个 `.cer` 内核库用 LLVM 和 `-O3` 编译，再与 C++ 共用计时驱动和同一批种子。该列测量的是编译完成后的原生函数调用。端到端场景继续按原来的 CLI 与进程口径测量。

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

## 集合回归基准

三种实现读取 512、2,048 和 8,192 个连续整数，保留偶数并计算 `x * 3 + 1`。生成集合的两种写法分别为推导式（Rust 用迭代器链）和手写循环（Erlang 用尾递归和反转结果）。另测只求和的遍历。各实现都核对输出元素的顺序和值，求和基准核对总和。[.cer 工作负载](collections/workload.cer) · [Rust](collections/rust_bench.rs) · [Erlang](erlang/collection_compare.erl)

ucell 有两条测量路径。普通 Typed MIR VM 使用发行版分配器，计时包含入口参数验证与复制。LLVM 原生路径由 Clang 以 `-O2` 构建，计时只包括内核调用。Rust 用优化的原生程序和 `Vec<u64>`，Erlang 用单调度器和链表。各实现都在计时前准备输入并预热，报告 7 轮的中位数。Rust 和 Erlang 每轮聚合 2,000 次调用，结果释放或垃圾回收计入各自运行成本。两条 ucell 路径每轮计时一次执行，结果核对和调用方释放在计时后。耗时比较针对同样的业务操作和各语言常用容器，燃料仅用于 VM 的版本间回归。

脚本需要 `clang`、`erl` 和 `erlc`，将原始 CSV、汇总、工具版本以及 `ucell-bench.exe`、`ucell-native-bench.exe` 保存到 `target/collection-comparison-*`。保留这两个可执行文件即可在下一次测量时重跑基线。

```powershell
pwsh -File tests/performance/collection-comparison-windows.ps1 `
    -BeforeExecutable target/previous/ucell-bench.exe `
    -BeforeNativeExecutable target/previous/ucell-native-bench.exe
```
