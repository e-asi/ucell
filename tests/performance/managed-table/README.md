# T2.4 托管表逐请求基准

日常开发在 Windows x64 仓库根目录执行 `node tests/performance/managed-table/run.mjs`。默认测当前版本的 `set`、单核、热点键、50% 写入。每次只测一种负载，所有线程合计精确执行 **2000 个计时读写请求**，随后校验表内容。没有额外预热轮、按时长补足或自动加测。建表、预填、操作探针和终态核对不计入这 2000 次。可指定表类型、核数、键分布和写占比，例如 `node tests/performance/managed-table/run.mjs duplicate_bag 2 uniform 10`。默认使用开发构建，首个参数加 `--release` 可用优化构建。单次 P99 只用于排查，不单凭它作性能放行决定。

### 定位双核 `duplicate_bag` 的尾延迟

用启用了 `actor-profile` 的 release 程序运行定向对照。同一可执行文件可比较常规排队和有界内联调用，每个进程执行 2000 次计时请求。命令中的 `--trace` 保留逐请求分段时间。省略它可查看没有逐请求计时的吞吐和 P99。

```powershell
cargo build --release --offline --locked -p cel-eval --features actor-profile --example t24_managed_table
$exe = 'target/release/examples/t24_managed_table.exe'
node tests/performance/managed-table/tail.mjs target/t24-tail.json "queued|$exe|--trace" "inline|$exe|--inline|--trace"
```

### 按 Windows 调度事件拆分普通异步回包

在带 MSVC 和 Windows SDK 的 PowerShell 中编译事件读取器。采集步骤需要启动 WPR 的权限，使用独立会话。它运行一轮普通异步请求，随后关闭会话。ETL 保存在 `target`。分析只提取基准调用线程和 VM 的相关事件。

```powershell
cl.exe /nologo /EHsc tests/performance/managed-table/reply-events.cpp /Fe:target/reply-events.exe /Fo:target/reply-events.obj advapi32.lib
$exe = 'target/release/examples/t24_managed_table.exe'
./tests/performance/managed-table/capture-reply.ps1 -Executable $exe -Prefix target/t24-queued-reply
node tests/performance/managed-table/reply-scheduler.mjs target/t24-queued-reply.json target/t24-queued-reply.etl target/reply-events.exe target/t24-queued-reply-analysis.json
```

### 历史矩阵复现

以下长测仅在明确要求复现时运行。构建和结果分别使用全新目录。

```powershell
node tests/performance/managed-table/build.mjs target/t24-build
node tests/performance/managed-table/run.mjs --matrix target/t24-build target/t24-results
node tests/performance/managed-table/summarize.mjs target/t24-results
node tests/performance/managed-table/by-operation.mjs target/t24-results
```

`run.mjs` 的最后一个可选参数选择表类型，默认 `set`。使用同一对二进制为 `ordered_set`、`bag`、`duplicate_bag` 分别指定新的结果目录。依次运行以避免基准竞争同一组核心。

复测三种表时可执行以下命令。汇总脚本会用同级的 `t24-managed-point/manifest.json` 核对原 Set 试验的 CPU 序列和目录版本。

```powershell
$out = 'tests/performance/measure/history/2026-12-04/t24-table-families-rerun'
foreach ($kind in 'ordered_set','bag','duplicate_bag') {
    node tests/performance/managed-table/run.mjs --matrix target/t24-build "$out/$kind" $kind
    if ($LASTEXITCODE -ne 0) { throw "$kind failed" }
}
node tests/performance/managed-table/families-report.mjs $out
```

构建脚本把工作区输入复制到私有目录。两次构建使用同一份 Cargo.lock、release 参数和 Actor 程序。基线采用 T2.2 留存的强引用目录，仅加一个适配当前方法名的内联转调。候选采用第 8 节通过回归的生产源码。两个目录文件都按该节清单核对 SHA-256。工作区的 VM 文件不会被替换。原型 EBR 不参与本试验。

**负载。** 一个所有者 Actor 创建同一张公开的 Set 表，预填 1 或 1024 个键。每个物理核有一个非所有者 Actor 和一个闭环调用线程，每个线程最多一个未完成请求。一个请求只执行一次 `std::table::get` 或 `std::table::put`。键和值在托管 handler 内编码为 8 字节大端数，读回复解码为整数，写入更新已存在的键。读值校验键和写者标记，最终逐键核对胜出写者最后一次确认的值及总行数。构造、预填和最终核对均在计时窗外。

**其他三种表。** `ordered_set` 使用同一组 get/put handler，调用有序表模块。预填时逆序提交键的分块，收尾校验首键、末键、每一步后继以及末尾的空结果。两种 bag 每键预填两个固定对象。读请求对其中一个对象执行 `contains`。每个调用者在每个键上使用自己独有的对象值，三次写请求依次执行首次插入、重复插入、删除该对象，每个请求只调用一个表原语。普通 bag 的第二次插入应返回 false，随后应恰好删除一个对象。duplicate_bag 的第二次插入应返回 true，随后应恰好删除两个对象。每个键最多有两个固定对象和每个调用者的一份或两份对象。计时后对每键执行完整 lookup，逐项核对对象值与精确重数，并验证全表对象总数。`bag_write_steps` 记录正式采样期间三个写步骤各自的执行次数。bag 的写 P99 汇总这三类请求，`contains` 与 set 的取值请求也有不同的回复语义。

**绑核。** 复用 T2.2 正式矩阵的处理器、缓存域和核心序列。先固定整个进程亲和掩码，再在 `Vm::new` 前后枚举本进程的线程，要求差集恰好是 N 个新建调度线程。每个调度线程固定一个不同物理核并回读掩码，每个调用线程也固定一个所选核。服务辅助线程仅能使用该进程掩码。客户端与服务端共用这 N 个核。

**计时。** 编译的托管 Actor 经本地邮箱调度并回复。关闭实验原生 Actor JIT，保留默认请求预算和权限检查。每轮记录各类操作的执行报告及 fuel。每组按固定种子产生键序列和精确读写比例，各端独立进程预热 4 次，每次 20 ms。正式采样至少 240 ms 且全体调用者合计至少完成 10000 个请求，各线程完成当前 100 个请求后退出。分母取共同起点到最后一个调用线程结束的实际墙钟时长。

每个请求都记录从构造调用参数到收到回复并完成本地调用收尾的耗时。按原始纳秒值归并频数，不分桶、不截断，每行直方图分别保留读和写的计数。对一轮中所有已完成请求使用 nearest-rank P99，取升序第 `ceil(0.99 × N)` 项，包含该请求的入队、等待调度、表操作和回包。汇总先在同轮比较两端，再取各轮吞吐比和 P99 比的中位数及范围。`by-operation.json` 另列同一负载内读请求和写请求各自的 P99。闭环延迟适用于此并发度，不能代表固定到达率下的过载排队延迟。

**验收与加测。** 关键非目标指标沿用中位每请求耗时退化不超过 5%、请求 P99 退化不超过 10% 的参考线。每组先做 8 轮配对，均衡两端先后次序。若任一退化参考线落在该组的配对比值范围内，再做 8 轮，全部有效轮次一起报告。若结果仍跨线，不声称该负载存在稳定收益。报告单核纯读每请求墙钟成本及 8 核两实现的纯读比，另列此前独立句柄查找数据。请求范围为本机 Actor API，不含网络或磁盘。
