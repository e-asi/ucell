# Rust / Erlang / ucell 同机性能对照（2026-11-13）

**实测显示 ucell 当前实现还有明显差距，动态 Actor 调用路径尤为突出。** 同样“计数器加一并返回”、串行在途 1：Rust std 线程/通道约 90.64 万次/s，Erlang 标准 gen_server 约 77.47 万次/s，ucell 动态常驻 VM 约 5.81 万次/s。

这不是三种语言完全同保证的实现排名。Rust 没有在本次测试中使用 Actor 框架，而是简单 std 基线；Erlang 同时测消息原语和 OTP 服务接口；ucell 包括现有请求预算、类型检查/编码、报告与收尾。差距需要 profile 拆分，不能直接归因于某一条算术指令或编译器。

## 环境与方法

- 同一台 Ryzen 9 7950X / Windows 11、16 核 32 逻辑处理器；未绑核，仍有平时运行的其他应用。
- Rust rustc 1.90.0 Release；Erlang/OTP29、ERTS17.0、JIT、32 online schedulers，均为本机已有安装。
- 每组预热 300ms，正式约 2 秒，3 次重复，报告吞吐及 p99 的三次中位数。构建/启动/握手/lookup/关闭排除在计时外，测量中每次请求的应答都验证。
- 原完整对照 22 组，另补标准 gen_server 本地/远程两组，同样采样参数，共 24 组 × 3 次、核对 **72,878,979 次请求/回复**。补测基准与其源码哈希已在环境记录中单列。
- Erlang 本机 monotonic_time 的纳秒单位不等于纳秒实际分辨率，查询 used_resolution 为每秒约 9765 tick，约 102µs。正式 Erlang 数据使用 os:perf_counter(nanosecond)，Rust 使用 Instant；最初显示零延迟的探测不计入数据。
- ucell 只复跑已有基准，生产 runtime 没有为这次对照修改。没有跑全量测试。

## 同样加一业务：本地

| 实现 | 完成调用/s | p50 | p99 |
|---|---:|---:|---:|
| Rust std 两线程、同步通道 | 906,351.96 | 1.2µs | 2.1µs |
| Erlang 手写进程消息 + Ref 回执 | 1,159,405.49 | 0.6µs | 1.1µs |
| Erlang gen_server:call | 774,693.39 | 1.0µs | 2.0µs |
| ucell 动态常驻 Counter.Add | 58,139.63 | 15.9µs | 38.7µs |

每个服务保存自己的 total，客户端传入 1 并检查跨请求累加结果，超时上限均为 10 秒。Rust/Erlang 有自己的调用关联和接收等待，ucell 额外经过动态服务执行/管理链；不包含 CLI JSON/stdout 或业务 I/O，也没有测 LLVM AOT。

ucell 吞吐约为本例 gen_server 的 1/13.3、Rust std 通道的 1/15.6。这个本地差距不能用跨机网络解释，需要优先定位动态 Actor 的完整调用路径。手写消息原语比 gen_server 更快，也说明 API 和保障选择会影响“某语言多少次/s”。

## 同样加一业务：本机 TCP 远程

| 实现 | 完成调用/s | p50 | p99 |
|---|---:|---:|---:|
| Rust 简化固定帧 TCP | 75,007.14 | 12.4µs | 27.5µs |
| Rust 简化 TCP + 每帧 HMAC | 58,550.19 | 15.6µs | 38.8µs |
| Erlang 普通分布式消息 + Ref | 26,299.41 | 34.8µs | 83.0µs |
| Erlang 分布式 gen_server:call | 19,035.49 | 48.0µs | 114.1µs |
| ucell typed RPC → CER VM | 10,697.11 | 71.9µs | 185.1µs |

三方业务及在途数相同，内部协议并不相同。Rust 为基准专用的 16 字节 request/response（序号与数值），可选固定测试 key 的 HMAC；Erlang 使用两个独立 BEAM、普通 distribution 与测试 Cookie；ucell 使用自身 typed wire、Cookie/session HMAC、双 credit 和动态 VM 服务。

Erlang 的 Cookie 用于分布式握手，默认分布式协议在握手后不继续做逐条消息认证，这和 ucell 的逐帧 HMAC 不等价。[Erlang 官方协议说明](https://www.erlang.org/doc/apps/erts/erl_dist_protocol.html#distribution-handshake)

因此不能说这些是完全相同网络保障的 A/B。不过在本例服务层，ucell 仍明显落后于两种简单实现；吞吐约为分布式 gen_server 的 56%、Rust TCP+HMAC 的 18.3%。

## 相同客户端、相同 TCP 协议：网络 echo

这组 Rust/Erlang 对照使用同一个 Rust Mio load generator、完全相同的长度/业务序号/可选 MAC 格式。服务器各为独立进程、TCP_NODELAY 开启、64KiB 读缓冲、最多聚集 8 帧；Rust 每连接线程，Erlang 每连接轻量进程。业务体固定 1KiB，请求与响应等长，所有内容及 MAC 均核对。

| 连接 / 每连接在途 | Rust 普通 TCP | Erlang 普通 TCP | Rust 逐帧 HMAC | Erlang 逐帧 HMAC |
|---|---:|---:|---:|---:|
| 1 / 16 | 599,902.63/s | 468,519.28/s | 333,258.61/s | 162,609.78/s |
| 4 / 8 | 996,319.22/s | 645,258.03/s | 673,224.59/s | 319,466.70/s |
| 16 / 8 | 1,506,368.94/s | 947,382.28/s | 1,310,660.23/s | 564,775.98/s |

同数据量/并发的 **ucell 完整 RPC 参考**：

| 连接 / 每连接在途 | 完成调用/s | p99 |
|---|---:|---:|
| 1 / 16 | 129,243.38 | 282.9µs |
| 4 / 8 | 150,743.04 | 330.4µs |
| 16 / 8 | 266,115.61 | 677.3µs |

16 连接 HMAC echo 的 p99：Rust 115.6µs、Erlang 375.6µs。相对这两个共同简化协议服务器，ucell 完整 RPC 吞吐分别约为 20.3%、47.1%。

ucell 行来自原来同进程的多个 Endpoint，且由自己的 RPC load generator 驱动；Rust/Erlang 共同协议行是客户端和服务器两个进程。ucell 还包含更大的头、完整 Ref/目录、独立信用流控、session/生命周期等逻辑。故 Rust/Erlang 共同协议可以直接互比，ucell 行仅是相同业务体/并发的参考，不能用比值独立推出“语言执行速度差多少”。

共同客户端也可能限制最终吞吐；这是这几种具体实现的结果，不是 Rust、Erlang、ucell 的理论极限。Erlang 此处用默认 gen_tcp 后端，没有遍历所有网络后端或调度参数。

## 怎么看当前水平

上一轮 ucell 多 peer 优化的 26 万 RPC/s 可以复现，本轮为 26.61 万/s；本地/远程 CER 也保持约 5.8 万/1.07 万/s。之前数据本身没有把百万成绩误写成几万，但它不足以证明性能已接近成熟运行时。

从这组对照看，下一步应优先 profile：

1. 动态 Actor 调用的调度、类型编解码、预算/报告/收尾各占多少时间，本地案例有约一个数量级差距。
2. RPC 的逻辑生产线程/owner/业务消费者之间的交接、全局索引和分片利用，网络层仍有差距。
3. 在相同功能范围下逐项移除或缓存开销做对照，不能把额外保障直接当作全部差距的解释，更不应仅为分数取消功能。

这些是由测量指出的优化方向，尚未通过 CPU profile 确认某一个函数就是根因。比较也没有覆盖跨机器、故障、长期尾延迟、不同工作负载或 AOT。

## 数据与复跑

- [环境、源码/BEAM SHA256](语言性能对照数据-2026-11-13/environment.json)、[汇总 JSON](语言性能对照数据-2026-11-13/summary.json)、[CSV](语言性能对照数据-2026-11-13/summary.csv)。
- [Rust 计数器](语言性能对照数据-2026-11-13/rust-actor.jsonl)、[Erlang 原语本地](语言性能对照数据-2026-11-13/erlang-local.jsonl)、[原语远程](语言性能对照数据-2026-11-13/erlang-remote.jsonl)、[gen_server 本地](语言性能对照数据-2026-11-13/erlang-gen-local.jsonl)、[gen_server 远程](语言性能对照数据-2026-11-13/erlang-gen-remote.jsonl)。
- [共同 TCP Rust](语言性能对照数据-2026-11-13/rust-tcp.jsonl)、[共同 TCP Erlang](语言性能对照数据-2026-11-13/erlang-tcp.jsonl)、[ucell Actor](语言性能对照数据-2026-11-13/ucell-actor.jsonl)、[ucell RPC](语言性能对照数据-2026-11-13/ucell-rpc.jsonl)。
- 原始 Erlang 远程启动日志另外保留，包含本机 hosts 文件解析 INFO，发生在启动阶段；未修改该文件。使用临时私有 epmd，测试后关闭，已有 Erlang 服务和默认 epmd 保持。
- 所有响应均验证；HMAC 网络场景的延迟样本覆盖全部完成请求。Rust 单连接普通 TCP 超过每连接 100 万个延迟样本上限，其 p99 仅来自前 100 万样本，吞吐仍包含全部请求。
- 一键复跑：`pwsh -File scripts/language-performance-comparison.ps1`。扩展后的 24 组脚本另外以 200ms/一次做过快速执行校验，不混入正式数据。

实现与口径见[对照示例](../../tests/performance/README.md)。本次新增比较基准和记录，没有调整生产 runtime 或跑全量测试。
