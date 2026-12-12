# 同一 Handler 在普通 JIT、可恢复 JIT 和 Actor 中的执行成本

这组测试回答两个问题。对同一份已降级的 Handler MIR，支持暂停和恢复要多花多少时间？在长请求打满工作线程时，独立短 Actor 要等多久才能执行？

业务输入取自 [Worker 的 `.cer` 源码](../hosted/worker.cer)。每个长请求执行 8,192 次整数迭代，短请求执行 8 次，种子在 37 到 59 之间轮换。普通和可恢复两条路径都断言实际后端是 Cranelift JIT、fuel 已开启，并用 Rust 参考实现逐次校验返回值。

## 先看已有结论

2026-11-26 在 Windows 11 Pro、Ryzen 9 7950X 上，8 轮交替实测得到下表。先取每轮 300 个已预热请求的中位数，再取各轮中位数。单位为 µs/请求。

| 同一 Handler 的执行方式 | 优化前 | 优化后 |
| --- | ---: | ---: |
| 普通 JIT，原生调用栈 | 47.15 | 47.38 |
| 可恢复 JIT，一次 poll 完成 | 154.40 | 77.45 |
| 可恢复 JIT，每片最多 16,384 步 | 155.05 | 79.00 |
| 可恢复 JIT，256 步，调用方直接连续 poll | 183.55 | 132.38 |
| 完整 Actor，256 步，单个在途请求 | 213.53 | 164.15 |
| Rust 参考计算 | 50.80 | 48.95 |

普通 JIT 与可恢复 JIT 单片之间的差距从 **107.25 µs 缩至 30.08 µs**。首次从同一份已降级 MIR 生成可恢复机器码的耗时从 **8.20 ms 增至 9.83 ms**。

| 满载工作线程 | cel 长请求/秒，前 → 后 | cel 邮箱排队 P99，前 → 后 | Erlang 默认，长请求/秒 | Tokio 每 256 次迭代让出，长请求/秒 |
| --- | ---: | ---: | ---: | ---: |
| 1 | 4,880 → 7,396 | 4.55 → 5.45 µs | 20,982 | 18,132 |
| 4 | 18,129 → 24,630 | 1.60 → 1.40 µs | 65,093 | 67,004 |

单线程另跑 16 对，邮箱排队 P99 为 **4.45 → 5.00 µs**，13 对上升。逐对差值的中位数为 **+0.50 µs**，按轮次重采样的 95% 区间为 **[+0.10, +0.80] µs**。跨语言比较请同时看公共派发 P99 和主动让出频率。4 线程下，Erlang 和 Tokio 每 8 次业务迭代让出时分别为 **20,463** 和 **18,404** 长请求/秒。完整表包含各对照的延迟、步骤和编译成本。[测量报告](history/2026-11-26/report.md)

## 怎么跑

**仅复核已发布的数字**，需要 Node.js 22.2 或更高版本。在仓库根目录运行以下命令。即使只有本目录，也可以进入本目录运行 `node analyze.mjs`。分析器校验归档 SHA-256，从原始样本重算发布的中位数、P99 和配对区间，遇到文件不全或结果不符会报错。

```powershell
node tests/performance/handler-jit/analyze.mjs
node tests/performance/handler-jit/analyze.mjs --json
```

**重新测当前代码**，需要完整 Git 工作区、Node.js、可用的 Rust release 链接工具链、`erl` 和 `erlc`。历史机器使用 rustc 1.90.0、OTP 29，Tokio 由本目录的 Cargo.lock 固定为 1.54.1。示例使用 PowerShell，按实际机器选择空间充足的盘。

```powershell
$bench = 'tests/performance/handler-jit'
$work = Join-Path 'D:\' ('cel-handler-' + [guid]::NewGuid())
node "$bench/build.mjs" --out "$work/bin"

# 冒烟验证：所有场景各一轮，保留原始请求规模、预热和正确性检查
node "$bench/run.mjs" --bin "$work/bin" --out "$work/smoke" --quick
node "$bench/analyze.mjs" "$work/smoke"

# 正式跑分：串行运行分层、编译、混合负载和 1 线程独立复核
node "$bench/run.mjs" --bin "$work/bin" --out "$work/full"
node "$bench/analyze.mjs" "$work/full"
```

单跑可加 `--suite layers`、`--suite prepare`、`--suite mixed` 或 `--suite single`。每次选择新的空输出目录。每个构建从当前工作区复制编译输入，包含未提交的运行时源码，用 `actor-profile` 功能启用运行时提供的请求时间戳。编译、可执行文件和原始样本均写入指定的输出盘。构建目录中的 `build.json` 记录 Git HEAD、实际源码摘要、工具版本和二进制摘要。测量驱动对 Cel 子进程设置 `CEL_EXPERIMENTAL_ACTOR_NATIVE_JIT=0`，保留可恢复 JIT 的比较口径。测量目录中的 `run.json` 记录负载摘要、构建环境和完成状态。做独立 A/B 时可在两份工作区分别运行同一入口。

混合场景启动时，Guest 服务端先在标准输出打印 `budget,<请求值>,<实际生效值>`，再打印端口。驱动校验两者相等，任何静默钳制都会让整轮失败，而不是把错误的步数标签写进样本。

## 每项在测什么

| 入口或模式 | 计时边界和检查 |
| --- | --- |
| `layers / ordinary` | 从已编译 Actor Plan 提取 Handler 函数，直接调用普通 JIT。校验回复和下一状态，断言 `native-stack`。 |
| `layers / one` | 创建可恢复帧，给 300,000 步并断言一次 `poll` 完成。这个预算仅在诊断构建生效。 |
| `layers / cap` | 相同的帧与输入，每次 `poll` 使用生产上限 16,384 步，直到完成。 |
| `layers / frame` | 每次 4,096 reductions，调用线程在每次让出后立即恢复。与 `one` 的差值包含跨片和部分基本块执行等共同成本。 |
| `layers / actor` | 4,096 reductions，从 `try_call` 计到调用方收到回复并读取统计，包括邮箱、调度、恢复和回复传递。 |
| `layers / rust` | 原生 Rust 只执行同一递推计算，用 `black_box` 传入参数。 |
| `prepare` | 每轮新进程先解析并降级 Handler，然后只计 `Executable::prepare`。22 次各创建一份新的机器码。第 0 次是进程首次，第 2–21 次用于计算编译器已热时的中位数。 |
| `mixed` | 1 和 4 个工作线程。每线程 4 个长 Actor，每 Actor 保持 4 个在途请求。独立进程每 2 ms 按计划投递短请求，可在上一请求未返回时继续发送。 |
| `single` | 仅 cel、1 个工作线程，同一混合负载重复 16 轮，专门观察独立短 Actor 的排队尾延迟。 |

`layers` 每种模式每轮启动新进程，预热 60 次，测 300 次，每轮轮换顺序。计时含该路径的入口、返回处理及路径内断言。预热前的计划构建和机器码准备单独测量。正式 `mixed` 中，每种线程数测 cel 12 轮、每种 Erlang/Tokio 配置 6 轮。每轮发 850 个短请求，排除前 150 个。长吞吐按 300 ms 预热后的 1.4 s 窗口内完成数计算。

### 数据列的口径

- **`steps / fuel / polls`** 分别为加权 reductions 步数、逻辑计费和帧 poll 次数。比较同一种子时，四条可恢复路径的总 steps 和 fuel 必须一致。当前 4,096 reductions 场景每次长请求 poll 5 次（与普通 JIT 共享同一套 `jit_fuel::Schedule` reductions 口径，约 16,390–16,402）；历史归档数据对应旧版 256 VM 步口径（989–996 次 poll）。
- **`q99`** 对 cel 为真实入队到 Handler 接手的等待。Tokio、Erlang 在这列记录服务端投递到接手的间隔，比较不同运行时请统一取 **`dispatch99`**。cel 的时间戳带有取时和锁操作的测量开销。
- **`due99`** 从客户端计划发送到收到响应，包含晚发和回环传输。原始记录另有实际发送到收包的 `rtt_ns`、生产者晚发 `producer_late_ns`、服务端投递至回复的 `reply_ns`。
- **P99 和吞吐** 每轮独立计算。700 条有效短请求按升序取第 693 条作为 P99，再报告各轮 P99 的中位数。吞吐为每轮所有长 Actor 完成数除以 1.4 秒。各 Actor 的原始完成数另存，能用来检查负载分布。
- **调度参数** cel 的 4,096 指加权 reductions（对齐 BEAM 4,000 reductions 模型，按循环头/入口与动态操作加权计费），Tokio 的 8 或 256 指业务循环迭代数。Erlang 分默认 reductions 和每 8 次迭代主动让出两组。cel 和 Tokio 有宿主生产线程，Erlang 的生产进程也占用 BEAM 调度器。单次切片上限为 16,384（`cel_nested_vm::MAX_SLICE_BUDGET`），所有入口共用同一次钳制。

## 给复核者的文件索引

| 要核查的问题 | 对应文件 |
| --- | --- |
| 各执行层是否真跑 JIT、结果和状态是否正确 | [layers.rs](layers.rs)、[worker.cer](../hosted/worker.cer) |
| 首次编译计时是否包含解析或提前编译 | [prepare.rs](prepare.rs) |
| 长短 Actor 是否独立、三种运行时是否在做同一份工作 | [cel/Tokio 服务端](server.rs)、[Erlang 服务端](handler_bench.erl)、[公共开环客户端](client.rs) |
| 诊断探针改在哪里、如何控制预热与采样 | [构建脚本](build.mjs)、[测量驱动](run.mjs) |
| P99、配对区间和样本完整性如何复核 | [分析脚本](analyze.mjs)、[CSV 与分位数函数](data.mjs) |
| 如何查到某一条原始请求 | [历史数据目录](history/2026-11-26/) 中的 `layer-samples`、`ablation-samples`、`ref-mixed-samples`、`single-check-samples`，大文件用 gzip 压缩。耗时原始列为 ns，第一行给出字段名。 |

历史数据中的 `before` 对应当时已做跨片优化的工作区，`after` 是本轮最终优化，编译表的 `coldbefore` 对应同一基线。历史基线含未提交改动，单独检出 `af9b9b4` 无法还原该数字。`ablation` 保存中间实验的测量数据和阶段名，当前构建入口只编译最终工作区。报告里的阶段耗时差也包含代码布局变化，各项不能直接当作独立 CPU 开销相加。

暂停、取消、算术错误和 fuel 边界的语义还有逐次让出的正确性测试，可从同一仓库运行。

```powershell
cargo test --locked -p cel-nested-vm --lib scalar_batches_match_the_single_step_jit_at_every_yield
cargo test --locked -p cel-nested-vm --lib funded_nested_loops_preserve_each_resume_and_fault_prefix
```
