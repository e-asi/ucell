# Rust / Erlang / ucell 性能对照

2026-11-14 后续：[逻辑值校验与串行优化](../../工程记录/远程Actor逻辑值校验与串行优化-2026-11-14.md)。原 24 项业务源文件、协议、窗口、宿主分配器与时长保持，新增 logical-validation.json。最终仅调整 sum_layout 的逻辑校验和布局临时分配；小包合并写入试验撤回。交替 A/B、poll 回退前正确基线及三语言轮换分别核对哈希，固定顺序矩阵的低值完整保留。

2026-11-14 后续：[临时分配与跨线程缓冲优化](../../工程记录/远程Actor临时分配与跨线程缓冲优化-2026-11-14.md)。ucell 与 Rust 参考同步使用 RuntimeAllocator（≤512 字节 MiMalloc v2，更大 System），源码/宿主/可执行文件哈希记入原矩阵。新增 buffer reuse/owned materialization 配置；完成槽缓存实验已撤回。原负载、协议和窗口不变，新旧交替与三语言轮换另列。

2026-11-14 后续：[协议收发与分配优化](../../工程记录/远程Actor协议收发与分配优化-2026-11-14.md)。Rust 参考与 ucell 基准共同使用 MiMalloc v2，新增 io-configuration.json、Cargo.lock/宿主源码哈希；同源码 System/v2 对照另列。actor_alloc_cost 必须使用 allocation-profile feature，仅作抽样诊断；原矩阵负载及 Actor 源文件保持。

2026-11-14 后续：[VM 固定开销与 Release 优化](../../工程记录/远程Actor固定开销与Release优化-2026-11-14.md)。原 24×3 负载保持；Cargo.toml 哈希及 codegen-configuration.json 记录 ThinLTO/单 codegen unit，Rust 参考程序同步使用。actor_path_cost/socket_cost 为独立诊断，不能当作正式矩阵成绩。

2026-11-14 后续：[回复托管与 Ref 匹配](../../工程记录/远程Actor回复托管与单条提交优化-2026-11-14.md)。原矩阵与阻塞/默认 A/B 分列；额外轮换测量不覆盖原矩阵，撤回的栈数组方案及负样本另存。配置新增 custody-configuration.json，保持原协议与负载。

2026-11-14 后续：[阻塞路径与单连接尾延迟优化](../../工程记录/远程Actor阻塞路径与单连接尾延迟优化-2026-11-14.md)。原 24×3 参数及 poll 客户端保持；`actor-handoff-ab.ps1 -BlockingOnly -Trials 5` 单独比较新旧阻塞接口。回退前单连接追加至 15 轮，首批不利样本也计入；跨语言轮换补充与同 exe 等待对照分开保存，不覆盖原矩阵的波动结果。新增 Receipt 源码哈希及接收边界/回执配置；103 项定向及 CLI 构建通过，无全量测试。

2026-11-14 后续：[结果等待、VM 和编码优化](../../工程记录/远程Actor结果等待与VM编码优化-2026-11-14.md)。原 24×3 矩阵继续原 poll 客户端及 Pending 生命周期，新增 `--blocking-only` 模式单独保存；`scripts/actor-wait-comparison.ps1` 在同一个最终 exe 上交替比较等待 API。完整规范性/checksum 检查保留，配置和 Schema/MIR/Wire 源码哈希已加入记录。

2026-11-14 后续：[协作接收与串行调用优化](../../工程记录/远程Actor协作接收与串行调用优化-2026-11-14.md)。原矩阵 24×3、Actor 配对 5 轮，新增 Driver 源码哈希及协作接收配置。最终五轮远程 +6.64%，流水线保护后单连接基本持平；通知探针在独立 target 构建，和正式无探针结果分开保存。

2026-11-14 后续：[交接、唤醒与请求开销优化](../../工程记录/远程Actor交接唤醒与请求开销优化-2026-11-14.md)。原矩阵 24×3，Actor 配对增加至 5 轮；新增接收队列/节点名源码哈希和配置记录。正式 after 与矩阵哈希一致，短测、探针与原生诊断单独保存。串行 Actor 最终 +0.33%、基本持平，不以短测替代最终结论。

2026-11-14 后续：[接收与生命周期优化](../../工程记录/远程Actor接收与生命周期优化-2026-11-14.md)。同一最终构建复跑原矩阵、新旧交替 A/B，另对比回退前单连接构建；原生加法诊断仍单独列出。新增完成对象/心跳源码哈希及接收分派配置，所有正式 after exe 与矩阵逐一核对哈希。

2026-11-14 后续：[远程 Actor 空闲写优化](../../工程记录/远程Actor空闲写优化-2026-11-14.md)。正式矩阵保持原来的动态 CER Counter；`actor_bench --native-only 1` 是保留 typed 协议而用原生加法替换服务端 VM 的额外诊断，使用独立名称，不计入正式 CER 成绩。JSON 的 `idle_socket_completions` 表示客户端累计完整即时写，计数含预热/lookup。当前读 I/O/排队写由 Reactor 执行，空闲小帧可由提交线程进行一次非阻塞写。

2026-11-14：[远程 Actor 线程交接与 MIR 优化](../../工程记录/远程Actor线程交接与MIR优化-2026-11-14.md)，同一 v6/认证/窗口下交替测冻结前后构建，并保留完整三语言矩阵。Actor 配对用 `scripts/actor-handoff-ab.ps1 -BeforeExecutable <旧 actor_bench.exe>`；网络配对指定旧/新 rpc_bench.exe 并加 `-BenchmarkCase 4`。计时特性在正式成绩中关闭，原始 JSON 带开关及直提交次数，计数范围含预热。

[实测结果、范围和原始数据](../../工程记录/Rust-Erlang-ucell性能对照-2026-11-13.md)。

最新复测：[动态 Actor 与原生 TCP 优化](../../工程记录/动态Actor与原生TCP优化-2026-11-13.md)。ucell 改用 `ucell-actor-tcp-v6` / Cookie 握手认证，数据帧不再附带 MAC；Rust/Erlang 的普通 TCP 与逐帧 HMAC 两种参考继续保留。三方业务及采样参数保持，ucell 自身协议版本/保障变化在数据的 `ucell-transport.json` 中注明。

复跑：

```powershell
pwsh -File scripts/language-performance-comparison.ps1
```

默认 Release、预热 300ms / 测量约 2 秒 / 3 次，输出到新的 target/language-perf-* 目录，不覆盖历史结果。需要 PATH 上的 erl、erlc（本次为 OTP29 / ERTS17.0 / JIT），不安装依赖或修改主机配置。

包含：

- Rust std 线程/通道计数器、简化 TCP 计数器及逐帧 HMAC 变体。
- Erlang 手写 receive 计数器、标准 gen_server:call 的本地/分布式计数器。
- ucell 当前动态常驻 VM 的本地/远程计数器，及节点 Actor TCP 三个 1KiB 场景。历史工具文件名和 JSON 字段 `rpc_per_second` 保留，表示完成的请求/回复数。
- Rust 和 Erlang 共同协议的 TCP echo：4 字节大端长度，业务体前 8 字节为序号，其余为 0x5a。可选尾部 HMAC-SHA256，覆盖长度头及业务体；两端都验证并重新计算发送 MAC。固定测试 key 不用于生产认证。

共同 echo 使用**同一个 Rust Mio 客户端**，固定 1KiB、batch8，连接数/每连接在途分别为 1/16、4/8、16/8；服务器独立进程，Rust 为每连接线程，Erlang 为每连接进程。普通/HMAC 分别测，服务启动和停止不计时，Rust/Erlang 的顺序逐轮交替。

共同 echo 没有 ucell 的整套 hello、完整 Ref、类型目录、显式双 credit、监视/链接/生命周期。这不是三方完全同协议实现；可以严格比较这两个共同协议服务器，ucell Actor TCP 行仅是同数据量/并发的参考。

分布式 Erlang 使用两个独立 BEAM VM、普通 distribution 业务消息；peer 的 standard_io 只用于启动/停止，gen_server 创建也在计时外。脚本在私有 loopback epmd 端口运行并清理，不碰已有节点和默认 epmd。Cookie 是测试常量，未读取用户 Cookie。

Windows 本机 erlang:monotonic_time(nanosecond) 的 used_resolution 约 102µs，会使微秒请求出现“0 延迟”；这里明确使用 os:perf_counter(nanosecond)，与 Rust Instant 一样取高精度性能计数器。

所有响应都校验值/序号/内容。共同 TCP 每连接最多保留前 100 万个延迟样本，实际正式 HMAC 场景覆盖全部；较快的 Rust 单连接非 HMAC 场景有截断，吞吐仍计所有完成请求。基准不等于生产服务器、全功能 Actor 系统或任何语言的速度上限。
