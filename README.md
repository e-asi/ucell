# ucell

一门实验性的原生 Actor 语言，配套签名单文件打包与版本化热升级运行时。设计依据：仓库根目录的 v2.2 中文计划书。

状态：早期原型，未生产就绪。2026-11-08 当天，工作区 `cargo test --workspace --all-features` 通过 **1060 个测试、0 失败**，`cargo clippy --workspace --all-targets --all-features -- -D warnings` 无告警；并且在 Windows 上装了 clang 23.1.4 之后，原生链路真的能跑：`compiler-native-windows.ps1` 在 O0/O2 下执行 25 个用例，26 个带 `main` 的示例与 3 个多文件项目全部构建并运行，9 个验证脚本全部退出码 0 —— 包括同一条 TCP 连接上的签名原生 Actor V1→V2 升级，以及原生 GuestAsyncV1 await/恢复（结果 43）。语言**第一次能产出真实输出**：`String`、`print`、`print_i64`、`print_u64` 与 `print_bool` 下沉为模块级 NUL 结尾常量与 libc `printf`（[记录](工程记录/文本输出实施-2026-11-08.md)）。Linux、基准测试、TLS、用户自定义 `struct`/`enum` 与完整 VM 验收仍待完成。下面"仅源码"的历史小节描述的是更早的检查点。

手动复验：`./scripts/gate-windows.ps1` 一键跑完 CI 的全部内容（`-SkipNative` 只跑测试与 lint，不需要 clang）。
CI 现在在 push/PR 时自动执行测试、`clippy -D warnings` 与 8 个原生脚本，见 `.github/workflows/runtime-s0.yml`。
改动与验证边界见 [本轮 workspace + 原生验证记录](工程记录/工作区验证-2026-11-08.md) 与 [编译器验证记录](工程记录/编译器验证-2026-11-08.md)。

## 文档结构

文档按性质分三处，全部使用中文文件名：

| 目录 | 内容 | 入口 |
|---|---|---|
| `docs/` | **语言设计**：语法、类型系统、编译器与 MIR、LLVM 代码生成、异步与续延、Actor 运行时、热升级、原生 ABI 与打包 | [文档索引](docs/README.md) |
| `工程记录/` | 开发进度、验证结果、代码审查与单次实施记录（不作为设计依据） | [工程记录](工程记录/README.md) |
| `基础设施实现/` | 与语言语义无关的实现细节：通信协议与传输、平台 IO 驱动、持久化归档 | [基础设施实现](基础设施实现/README.md) |

上层设计依据仍是仓库根目录的 `ucell_新编程语言_技术设计与开发计划书_v2.2.md`。

## 当前开发方向：编程语言本体优先（2026-11-02）

**开发路线：[工程记录/核心路线图.md](工程记录/核心路线图.md)**

当前按顺序推进：**.cer 编译器（语法、泛型、类型系统、错误处理、LLVM）→ Actor 运行时与高并发 → 单文件热更新 → 系统性能优化 → 标准库生态**。

已删除 `ucell-postgres-authority` 与 `ucell-provider-sql` 两个 SQL 特化包（以及对应配置、测试和文档）。**ucell 语言核心、Actor 默认运行、消息传递和热更新不依赖 PostgreSQL、SQL 或远端数据库**；数据库未来只作为可选的标准库驱动。早期强持久化/日志对账实验不再阻塞核心语言开发。

本次的核心源码变化包括均摊 O(1) 的带标签选择性接收邮箱、非 unit 函数全路径返回校验、checked 数字字面量解析；另外增加同步标量 `fn id<T>` 类型推断/LLVM 单态化，以及通过 `ucellc check-project`、`ucellc build-project` 构建的多文件 `module/import`。对应示例见 `examples/generic-scalar/` 和 `examples/module-project/`。所有这些仍是未运行验收的源码原型。



## 模块

- `ucell-runtime`：类型化 Actor ID/地址、有界 FIFO 邮箱与协作式 worker 线程。
- `ucell-schema`：带稳定编号字段的规范有界状态值。
- `ucell-code-lifetime`：已钉住 CodeImage 注册表与带守卫的回收。
- `ucell-upgrade`：影子状态迁移与最小发布协调器。
- `ucell-release`：带 prepare/activate/migrate/retire 的已验证原生发布管理器。
- `ucell-abi`：原生 handler/迁移用的临时 C ABI。
- `ucell-loader`：带 SHA256 校验与代码钉住的可信原生 `.dll`/`.so` 加载器。
- `ucell-arb`：确定性签名 ARB 原型，**不是**已冻结的规范 CBOR v1。
- `ucellc-lexer/parser/hir/effects/ownership/mir/llvm/cli`：保守的静态语义、CFG MIR 与受限标量 LLVM AOT。
- `examples/hello/main.cer`：LLVM 标量子集演示。
- `examples/hot-upgrade-player/main.cer`：Actor 语法演示（仅语法）。
- `examples/native-guest`：V1/V2 Rust cdylib C ABI 模块。
- `examples/native-hot-upgrade`：签名 ARB + 原生加载器 + 同一条 TCP 连接上的迁移（仅源码）。
- `examples/actor-counter`：Rust Actor 运行时演示。

原生 clang 构建示例：

    cargo run -p ucellc -- check examples/hello/main.cer
    cargo run -p ucellc -- emit-llvm examples/hello/main.cer
    cargo run -p ucellc -- build examples/hello/main.cer
    cargo run -p ucellc -- run examples/hello/main.cer

待完成：工作窃取、异步、监督、原生回调生命周期、完整的官方 ARB v1、安全暂存、IOCP/epoll、完整 Actor 代码生成、wire 适配器、分布式运行时、模糊与基准门禁。参见 `工程记录/编译器状态.md` 与 `docs/架构决策-0001-运行时原型.md`。在验证通过之前，所有工作都留在 `feature/runtime-s0` 上。

## 原生热升级 S0 原型

源码级的 Linux 与 Windows 脚本，尚未执行：

    bash scripts/native-spike-linux.sh
    ./scripts/native-spike-windows.ps1

该示例使用一个**故意不安全**的内嵌开发签名密钥。**绝不要**把它部署成生产签名方。

编译器部分 MIR 工具：

    cargo run -p ucellc -- emit-mir examples/hello/main.cer

精确的实现边界与剩余 P0 工作见 `工程记录/开发检查点.md`。自动化 CI 运行已推迟到最终验证门时手动触发。

## 原生 .cer Actor 引导（仅源码）

编译器现在包含一个受限的同步原生 Actor guest 后端。
它产出一个实现临时 GuestV1 C ABI 的 Rust cdylib 项目。
状态字段与 handler 需要显式的稳定 `@id` 标注。

    cargo run -p ucellc -- actor-check-upgrade examples/cer-player/v1.cer examples/cer-player/v2.cer Player 1 2
    cargo run -p ucellc -- actor-build examples/cer-player/v1.cer Player 1 target/cer-player-v1
    cargo run -p ucellc -- actor-build examples/cer-player/v2.cer Player 2 target/cer-player-v2

完整的升级演示包含单条活 TCP 连接、已签名实验性 ARB 包、
版本化操作系统动态加载与规范状态转换。预定的脚本：

    bash scripts/cer-native-spike-linux.sh
    ./scripts/cer-native-spike-windows.ps1

在本检查点**未执行**任何编译出的二进制或测试。生成代码、ABI 与 ARB 文件布局仍是临时性的。
参见 `docs/Actor兼容性.md`、`基础设施实现/网络通信/Actor通信-总览.md`、`docs/原生ABI-v1.md` 与 `基础设施实现/持久化归档/计数器日志.md`。

## 版本化消息与异步续延（实验性）

v0.1 源码现在包含：
- `ucell-wire`：有界、规范的版本化 Actor 消息帧；
  确定性 handler 目录与增量式 schema 适配器。
- `ucellc actor-build`：从 `.cer` Actor handler 声明生成 `message-catalog.bin`，
  与原生 guest、`initial-state.bin` 并列。
- `ucell-release`：在 prepare 期间从已验证 ARB 加载已签名目录条目，
  校验新旧消息并原子更新一个共享的版本目录。
- `ucell-app`：在与派发/迁移**相同的** Actor 锁下应用入站 wire 适配器，
  有界的请求 ID 去重在就地热升级之间保持有效。
- `ucellc-continuation` 与 `ucell-async-vm`：受限的顶层 await 状态机计划，
  以及一个使用 `ucell-coro::Frame` 与 CodeImage pin 的非阻塞、自有 Value 的源码级执行器。
- `ucellc-llvm`：真正生效的有限循环预算检查，而不是一条惰性的 safe point 注释。

仅源码的示例与预定命令：

    cargo run -p ucellc -- emit-async examples/continuations/async.cer
    cargo run -p async-frame-demo
    bash scripts/cer-native-spike-linux.sh
    ./scripts/cer-native-spike-windows.ps1

以上命令**尚未运行或验证**。该异步执行器**不是**原生 GuestV1 异步后端；
真正的无栈 Actor 调度、直接的 LLVM 异步下沉与受支持的 I/O 完成仍待完成。
源码级实现检查点见 `工程记录/开发检查点.md`。

## 新的原生异步里程碑（实验性）

代码库现在包含 `ucell-async-host`、`ucell-native-async` 与 `ucellc-native-async`。
运行时**同时**支持解释执行与可信原生异步 Guest 帧的有界 Actor 邮箱恢复。
独立的 GuestAsyncV1 扩展跨 DLL/SO 边界传递规范字节状态帧；
CodeImage 钉住保护被挂起的旧版本。

编译器现在能生成受限的原生异步 guest 项目：

    cargo run -p ucellc -- async-generate examples/continuations/native-source.cer Work 1 target/cer-async-work
    cargo run -p ucellc -- async-build examples/continuations/native-source.cer Work 1 target/cer-async-work

源码级原生端到端脚本（**未执行**）：

    bash scripts/cer-generated-async-linux.sh
    ./scripts/cer-generated-async-windows.ps1

此外还有一个手写的、可选的原生异步 ABI 示例：

    bash scripts/native-async-spike-linux.sh
    ./scripts/native-async-spike-windows.ps1

编译器产出的原生 crate 仍然是一个在受限 `ContinuationPlan` 之上的 AOT 打包解释器。
直接的 LLVM 异步生成、真实的操作系统 IOCP/epoll 集成与完整的异步 Actor 状态迁移
**尚未实现**。测试、编译与基准均推迟。

临时的 C/C++ 原生 guest 互操作接口在 `include/ucell_guest_abi.h`；
参见 `docs/原生ABI-C互操作.md`。该头文件**尚未**做过跨工具链的一致性测试。


## 直接异步原生编译器与持久化 Effect 日志（原型）

新的 `ucellc-async-mir` pass 产出类型化的、显式的帧/await 迁移。
直接原生标量后端生成编译后的 Rust 状态机 GuestAsyncV1 代码，
而不是更早的 AOT 打包解释器：

    cargo run -p ucellc -- emit-async-mir examples/continuations/native-source.cer
    cargo run -p ucellc -- async-direct-generate examples/continuations/native-source.cer Work 1 target/cer-direct-work

最终门示例脚本（未执行）：

    bash scripts/cer-direct-async-linux.sh
    ./scripts/cer-direct-async-windows.ps1

新的 `ucell-inbox` 提供持久化的每请求 `Prepared -> IntentLogged -> Committed` 记录。
Actor 异步 Host 的检查点屏障在**执行**外部副作用之前刷新等待帧与意图，
并在 Guest 恢复**之前**持久化响应。重启之后它重放已提交响应，
而不是重新派发副作用。没有响应的 `IntentLogged` 请求属于不确定状态，
**必须**在外部对账。

`ReleaseManager` 为源码续延与原生续延分别暴露了持久化"新建 spawn"与
"旧发布恢复"入口。持久化 Actor ID 必须稳定且带 fencing；
Runtime 本地的 ActorId 槽位**不是**持久化键。

重要：这**不是**全局精确一次，也**不能**防磁盘回滚，更不是一个完成的原生 LLVM 后端。
**未运行**任何中间构建/测试。


## 直接 LLVM 原生异步编译器（实验性）

类型化标量 `.cer` 异步编译器现在产出一个 LLVM 状态机执行核心，
外加一层 Rust C ABI 的 GuestAsyncV1 帧/编组 shim。
编译出的 Guest 在原生标量执行路径上**没有**解析器/解释器。

    cargo run -p ucellc -- emit-async-llvm examples/continuations/native-scalar-llvm.cer Work target/work.ll
    cargo run -p ucellc -- async-llvm-generate examples/continuations/native-source.cer Work 1 target/cer-llvm-work
    cargo run -p ucellc -- async-llvm-build examples/continuations/native-source.cer Work 1 target/cer-llvm-work

仅限最终门的示例脚本（**未执行**）：

    bash scripts/cer-llvm-async-linux.sh
    ./scripts/cer-llvm-async-windows.ps1

参见 `docs/LLVM异步原生访客.md`。这个受限后端仍缺完整的语言/ABI 一致性与生产性能验证。


## 有界外部副作用与 Actor 异步状态 fencing

新 crate `ucell-effects-executor` 提供一个固定 worker 池 + 有界工作队列。
可选的 `ucell-async-host` 与 `ReleaseManager` API 把阻塞回调卸载出去，
而不是在 M:N Actor 调度器 worker 上跑。已排队/正在运行的回调各自持有
自己的已签名 CodeImage 守卫，即便它们所属的 Actor 已被取消。

`ucell-app` 的 `StateTicket`/`CommitReceipt` API 支持乐观的异步 Actor 状态更新，
不会静默覆盖被并发消息或热迁移改过的状态。CAS 提交与正常 Guest handler 一样，
经由同一个 Actor 邮箱与状态锁串行化。新示例 `examples/async-ticket-demo`
演示了用新 ticket 完成"旧版本完成"与"成功"两条路径且不冲突：

    cargo run -p async-ticket-demo

这些示例与回归测试**尚未运行**。可靠的编译器所有权、原生资源/drop 生命周期验证
与生产级网络 I/O 仍需大量工程工作。


## 共享 Mio 原生钉住的多套接字 TCP 写（原型）

`ucell-net` 现在提供 `write_reactor`：一个就绪驱动的轮询线程服务多个套接字、
一个有界写队列、带代数标记的 `OpToken`、Callback/NativeIo 两类 CodeImage pin，
以及每连接字节公平预算。`WriteHandle.send_pinned` 返回 `WriteReceipt`；
`WriteHandle.send_to_actor` 把完成投递到类型化 Actor 邮箱，
**不需要**每个 I/O 一个线程。

`ucell-io` 使用不可变的稳定 `Arc` 字节缓冲区与 RAII `BufferLease` 检查计数：
过早的 `complete()` 会返回 `Busy`，而不是释放仍在一个同步非阻塞套接字调用里的字节。
源码 VM 现在使用确定性的、版本化 `ContinuationPlan` 指纹。

最终门命令（**未运行**）：
    cargo test -p ucell-io -p ucell-net
    cargo test -p ucellc-continuation -p ucell-async-vm

这还**不是**完整的 IOCP-overlapped 或生产级 TCP/TLS 驱动，
也不是"已测得高 QPS 吞吐"的证据。


## Actor 感知的 TCP 读 + Wire 入口（实验性源码）

`ucell-net/read_reactor` 是一个非阻塞 Mio TCP accept/read 驱动。
它把 Accepted/Data/Closed 事件投递进有界 Actor 邮箱。
可选的手动 credit 模式会在投递事件之后、读下一块之前
等待 `ReadHandle::resume(id)`。

`ucell-net/wire_frames` 从任意 TCP 分片/合并中重建带长度前缀的
`ucell-wire` 信封。当下游 Actor 邮箱满时，`WireIngress` 会限制已入队的
已解码消息数量并停止发放读 credit。版本化 Actor 适配器会保留被拒的
`WireEnvelope` 以便重试，并且只在 Actor 执行回合、持有迁移锁时做 schema 适配。

仅在最终验证阶段（**未运行**）：
    cargo test -p ucell-net -p ucell-app -p ucell-wire
新增源码测试包含一条连续 TCP 流，跨越一次活的 Actor v1→v2 升级，
并验证旧消息兼容性正确。

这不是带 TLS 认证、也没有基准数据的生产网络栈。


## Host 管理的 Actor Wire TCP 入口（源码原型）

新增的 `ucell-net::wire_service::ActorWireServer` 把真实的 Mio 套接字、
Actor 读 credit、有界增量式 Wire 解码、直接 `VersionedActorRef` 派发
与一个共享的条件重试 worker 拼在一起。监听器启动被门控，
直到路由状态发布完成。

`InboundLimits` 定义有限的已解码/未完成帧预算、最大连接数、命令数、
读块大小、重试间隔与远端明文策略。默认只允许 loopback 监听。
`IngressStats` 与 `RetryStats` 暴露资源上限与背压情况。

仅最终验收（**未执行**）：

    cargo test -p ucell-net -p ucell-app -p ucell-wire

相关笔记见 `基础设施实现/网络通信/宿主Actor通信服务端.md`、
`基础设施实现/网络通信/Actor通信-内存预算.md`、
`基础设施实现/网络通信/Actor通信-不完整预算.md` 与
`基础设施实现/平台IO/反应器停止准入栅栏.md`。


## 近期源码工作：连接生命周期、Actor 关停、LLVM 帧 v2

`ActorWireServer` 现在对部分 Wire 帧、以及接受对端之后的首个完整帧
都强制绝对截止时间。每 IP 连接限制与固定的 accept 尝试预算，
保护既有 Mio 套接字不被不公平的连接洪泛打垮。
Host 启动会等待内核监听注册的确认。

Actor 运行时现在支持显式地址关闭、在邮箱锁**之外**丢弃已排队的原生自有消息，
并且**永不**复用已溢出的 ActorId。原生 LLVM GuestAsyncV1 的帧指纹，
绑定到已签名 Actor 类型与 schema 身份；输出发布则拒绝重叠的 ABI 缓冲区。

仅源码的最终验收目标（**未执行**）：

    cargo test -p ucell-runtime -p ucell-net
    cargo test -p ucellc-async-mir -p ucellc-async-llvm
    cargo test -p ucellc-native-async

这些改动**不**意味着 Windows IOCP / Linux epoll / 分布式网络实现已经完成或有基准数据。


## 双向 Actor TCP Wire（仅源码原型）

`TcpReadReactor` 现在在其已接受套接字上支持全双工：有界非阻塞写与
credit 门控读在**同一个** Mio Poll 线程上并行运行，带 `SendReceipt` 完成
与有限的出站内存。

`ActorWireServer::bind_routed` 把 `RoutedWire` 交给一个业务 Actor。
Actor 可以调用 `request.reply(ReplyStatus::Ok, Value)`，在**同一个**套接字上
排入一条规范的、与请求关联的 `UCELRPLY` 响应。
独立的 `ReplyDecoder` 重建 TCP 回复帧，`WireCallBook` 提供有界的
客户端身份与截止时间匹配。

最终门命令，**未执行**：

    cargo test -p ucell-net
    cargo test -p ucell-app -p ucell-wire

源码：`crates/ucell-net/src/read_reactor.rs`、
`crates/ucell-net/src/wire_routed.rs`、
`crates/ucell-net/src/wire_replies.rs`、
`crates/ucell-net/src/wire_calls.rs`、
`基础设施实现/网络通信/通信-回复v1.md`。

这仍然是默认明文 loopback 的原型；原生 Windows IOCP、带认证的 TLS/QUIC、
完整的异步客户端传输、持久化投递与生产基准**都未**完成。


## Mio 出站 Actor Wire RPC 与升级安全回复（源码原型）

新增的 `ucell-net` `WireClient` 用**一个**操作系统 poll worker 驱动单条非阻塞
TCP 连接、有界 FIFO 发送与增量式回复解码。`ClientHandle.call` 返回与请求关联的
`CallReceipt`，不阻塞 Actor 线程；`ClientHandle.notify` 处理"发出即忘"的消息。
请求 ID、Actor 类型与 schema 都会被校验。

`ActorWireServer.bind_versioned_routed` 让可热升级 Actor 在其序列化状态回合之后
通过一个自有回调回复，同时服务端的 `WireReplyPort` 对每个请求只允许**一条**
已准入响应。服务端连接还支持有限的 FIN 排空与隔离的出站内存预算。

仅最终验证命令（**未执行**）：
    cargo test -p ucell-net -p ucell-app -p ucell-wire
    cargo test -p ucell-runtime

参见 `基础设施实现/网络通信/mio-异步RPC客户端.md`、
`基础设施实现/网络通信/版本化Actor-TCP回复桥.md`、
`基础设施实现/网络通信/通信-RPC运行中Actor升级.md`、
`基础设施实现/网络通信/tcp-FIN半关闭回复.md`。

还没有真正的 IOCP、TLS 认证或经过基准的吞吐。


## RPC 重放正确性与 Mio poll 公平性（未验证源码）

出站客户端现在生成操作系统随机的非零 64 位请求命名空间，
以及单调的 64 位每连接序列号。不同客户端不再会在可热升级 Actor 的
进程内重放缓存里可预测地碰撞。`ClientHandle.cancel` 可以丢弃
尚未开始写入的请求；已部分发送的帧一律写完，以保证后续 TCP 帧完整。

Mio 客户端与服务端在仍有命令/accept/套接字工作待处理时，
现在会用零超时的 `Poll` 刷新操作系统就绪状态，
而不是让虚拟积压无限期绕过 `Poll`。

仅最终验收用例（**未运行**）：
    cargo test -p ucell-net -p ucell-app -p ucell-wire

参见 `基础设施实现/网络通信/通信-RPC会话命名空间.md`、
`基础设施实现/网络通信/mio-RPC取消安全.md`、
`基础设施实现/网络通信/mio-poll公平性.md`、
`基础设施实现/网络通信/通信-RPC多客户端取消测试.md`。
