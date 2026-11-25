# Rust 运行时 API

[.cer 系统原语](system-primitives.md) 供编写标准库封装使用。这里索引 Rust 宿主可见的函数、类型、字段、枚举、trait 与关联方法，以及原生 C ABI。

## 生成与查阅

在仓库根目录执行：

```sh
cargo doc --workspace --locked --all-features --no-deps --lib
```

下表链接会打开本地生成产物。也可在 [ucell-runtime 的 rustdoc](../../target/doc/ucell_runtime/index.html) 顶部搜索 `ucell_net::sockets::Reactor`、`ucell_eval::evaluate_with_runtime` 等路径。每个 crate 的 `All Items` 汇总当前目标上公开的项，方法与 trait 实现列在相应类型页面。条目可追到定义源码。生成产物使用 Cargo 的目标目录，受目标平台和 feature 影响。

在 Linux 上运行同一命令可以查 epoll 等 Linux 专用项。在 Windows 上生成的是 IOCP、AcceptEx 等 Windows 专用项。配置过 Linux C 交叉编译器和目标依赖的环境也可传入 `--target x86_64-unknown-linux-gnu`。Windows/Linux 专用源码可从 [ucell-io](../../src/ucell-io/src/lib.rs) 与 [ucell-net](../../src/ucell-net/src/lib.rs) 的条件模块声明直接进入。

## 运行时 crate 索引

| 职责 | 本地 rustdoc |
| --- | --- |
| 嵌入、Actor 与执行 | [ucell-eval](../../target/doc/ucell_eval/index.html) · [ucell-nested-vm](../../target/doc/ucell_nested_vm/index.html) · [ucell-runtime](../../target/doc/ucell_runtime/index.html) · [ucell-scheduler](../../target/doc/ucell_scheduler/index.html) · [ucell-mailbox](../../target/doc/ucell_mailbox/index.html) · [ucell-supervisor](../../target/doc/ucell_supervisor/index.html) · [ucell-async-vm](../../target/doc/ucell_async_vm/index.html) · [ucell-async-host](../../target/doc/ucell_async_host/index.html) · [ucell-coro](../../target/doc/ucell_coro/index.html) · [ucell-timer](../../target/doc/ucell_timer/index.html) · [ucell-effects-executor](../../target/doc/ucell_effects_executor/index.html) |
| I/O、套接字、TLS 与节点 | [ucell-io](../../target/doc/ucell_io/index.html) · [ucell-net](../../target/doc/ucell_net/index.html) · [ucell-tls](../../target/doc/ucell_tls/index.html) · [ucell-distributed](../../target/doc/ucell_distributed/index.html) · [ucell-rpc](../../target/doc/ucell_rpc/index.html) · [ucell-protocol](../../target/doc/ucell_protocol/index.html) · [ucell-wire](../../target/doc/ucell_wire/index.html) · [ucell-schema](../../target/doc/ucell_schema/index.html) |
| 状态、持久化与资源 | [ucell-app](../../target/doc/ucell_app/index.html) · [ucell-store](../../target/doc/ucell_store/index.html) · [ucell-inbox](../../target/doc/ucell_inbox/index.html) · [ucell-cache](../../target/doc/ucell_cache/index.html) · [ucell-table](../../target/doc/ucell_table/index.html) · [ucell-memory](../../target/doc/ucell_memory/index.html) · [ucell-allocator](../../target/doc/ucell_allocator/index.html) · [ucell-counter](../../target/doc/ucell_counter/index.html) |
| 代码生命周期、发布与原生接口 | [ucell-lifecycle](../../target/doc/ucell_lifecycle/index.html) · [ucell-code-lifetime](../../target/doc/ucell_code_lifetime/index.html) · [ucell-loader](../../target/doc/ucell_loader/index.html) · [ucell-abi](../../target/doc/ucell_abi/index.html) · [ucell-native-async](../../target/doc/ucell_native_async/index.html) · [ucell-native-adapter](../../target/doc/ucell_native_adapter/index.html) · [ucell-value-runtime](../../target/doc/ucell_value_runtime/index.html) · [ucell-value-audit](../../target/doc/ucell_value_audit/index.html) · [ucell-release](../../target/doc/ucell_release/index.html) · [ucell-upgrade](../../target/doc/ucell_upgrade/index.html) · [ucell-arb](../../target/doc/ucell_arb/index.html) |

`ucell` 和 `ucell-noded` 提供进程入口。用命令的 `--help` 查运行选项，用 [语言参考](../language/语言参考.md) 查 `ucell` 的运行方式。生成命令也包含工作区编译器库，相关职责见 [源码索引](../../src/README.md)。

## 常用调用入口和生命周期

| 入口 | 调用契约 |
| --- | --- |
| [`ucell_eval`](../../target/doc/ucell_eval/index.html) | 使用 `evaluate` 或 `evaluate_with_runtime` 编译执行源码。后者可传入 I/O、进程上下文等宿主能力。编译诊断和执行结果分别检查。 |
| [`ucell_nested_vm::eval`](../../target/doc/ucell_nested_vm/eval/index.html) | 用受验证的 MIR 构造 `Program`。调用时传入入口名、参数和执行预算。通过 `Outcome` 检查回复、错误和实际后端。 |
| [`ucell_net::sockets`](../../target/doc/ucell_net/sockets/index.html) | 在同一个 `Reactor` 上提交和轮询请求。操作 ID 对应完成事件，句柄属于所属 reactor。取消部分读写会退役连接。`SocketSlots` 供协议驱动与 TCP/TLS 共享句柄配额。`active_read` 进入主动收包，`pause_read` 保留已读取的半包数据。 |
| [`ucell_tls`](../../target/doc/ucell_tls/index.html) | 先构造客户端或服务端配置，再用 `accept` 或 `connect` 包装实现 `Read + Write` 的传输。由调用者驱动握手与就绪事件。 |
| [`ucell_value_runtime::native`](../../target/doc/ucell_value_runtime/native/index.html) | `Buffer` 与 `BorrowedBuffer` 按已知 `ValueShape` 管理原生值布局。跨调用传递原生指针时遵守对应类型的内存和所有权约束。 |
| [`ucell_table::snapshots::SnapshotTable`](../../src/ucell-table/src/snapshots.rs) | `get` 取得不可变的 `Row` 快照。`put` 和 `remove` 在键所在的分片锁内检查 `Condition`，`update_counter` 对已有大端 i64 做检查溢出的加法。直接使用 Rust 表时由持有者负责释放；.cer 服务包装层管理域配额、Actor 所有权与后台释放。[.cer 表接口](../api/std_table.md) |

架构文档补充 [I/O 与网络约束](../architecture/README.md)、[Actor 资源生命周期](../architecture/services/常驻Actor服务与请求隔离.md) 和 [TLS 集成](../architecture/services/TLS服务端.md)。仓库内部各 crate 的 `pub` 接口按当前源码版本文档化。C ABI 的版本和兼容性约束见下节。

## C ABI

- **访客入口** `ucell_guest_v1` 与 `ucell_guest_async_v1` 分别返回同步与异步描述符。查 [C 头文件](../../include/ucell_guest_abi.h)、[同步 ABI](../architecture/runtime/原生ABI-v1.md)、[异步 ABI](../architecture/runtime/原生异步ABI.md) 和 [C 互操作示例](../architecture/runtime/原生ABI-C互操作.md)。
- **NIF** `ucell_nif_abi_version`、`ucell_nif_<func>` 与可选的 `ucell_nif_free` 由 NIF 库实现。签名、类型标签和输出缓冲区约定见 [NIF 宿主模块](../../src/ucell-nested-vm/src/nif.rs)。
- **原生值运行时** 下面这些链接符号供同一编译器/运行时版本生成的代码使用。指针对应当前镜像已验证的布局，调用方需要满足源码的 `Safety` 约束。

| 符号 | 作用与约束 |
| --- | --- |
| `ucell_value_codec_v1` | 根据注册表操作编号执行纯值 codec。输入和输出指针须匹配该操作的布局，输出与输入分离。状态 `0` 表示 ABI 调用成功，输出仍可能含语言级 `Err`。[实现](../../src/ucell-value-runtime/src/lib.rs) |
| `ucell_heap_codec_v1` | 根据精确的类型化内建名称分派 Heap 编解码，输入与输出使用同一镜像布局。状态码规则同 value codec。[实现](../../src/ucell-value-runtime/src/lib.rs) |
| `ucell_heap_alloc_site_v1` | 为编译器生成的 Heap 分配点分配快照。传入同一镜像的已对齐零初始化原子槽和有效名称。空指针请求调用方转用通用 codec。[实现](../../src/ucell-value-runtime/src/heap_fast.rs) |
| `ucell_heap_snapshot_enabled_v1` | 查询当前执行上下文是否启用原生 Heap 快照路径。[实现](../../src/ucell-value-runtime/src/heap_fast.rs) |
| `ucell_native_begin_v2` | 在当前线程安装同步计量作用域。回调和上下文在作用域结束前保持有效，每个线程同时只允许一个作用域。[实现](../../src/ucell-value-runtime/src/meter.rs) |
| `ucell_native_end_v1` | 结束当前线程作用域，按需报告内存峰值。失败路径回收计量器追踪的分配，成功路径由调用者接管返回值的分配。[实现](../../src/ucell-value-runtime/src/meter.rs) |
| `ucell_native_tick_v1` | 扣除执行配额，返回是否可继续。无活动计量作用域时直接成功。[实现](../../src/ucell-value-runtime/src/meter.rs) |
| `ucell_native_enter_v1` | 在活动作用域内检查调用深度，成功时记录进入。[实现](../../src/ucell-value-runtime/src/meter.rs) |
| `ucell_native_leave_v1` | 对已成功进入的调用记录退出。[实现](../../src/ucell-value-runtime/src/meter.rs) |
| `ucell_native_output_v1` | 把指定长度的已初始化字节交给输出回调并计量。输入只需在同步调用期间有效。[实现](../../src/ucell-value-runtime/src/meter.rs) |
| `ucell_native_number_v1` | 将类型编号 `0/1/2` 对应的 `i64/u64/bool` 格式化后交给输出路径。[实现](../../src/ucell-value-runtime/src/meter.rs) |
| `ucell_native_alloc_v1` | 分配 C 内存，活动计量器会检查限额，失败返回空指针。[实现](../../src/ucell-value-runtime/src/meter.rs) |
| `ucell_native_free_v1` | 释放调用方当前拥有的、与运行时分配器匹配的内存，并更新活动计量器。[实现](../../src/ucell-value-runtime/src/meter.rs) |
| `ucell_native_audit_v1` | 按镜像注册内存审计观察者。由 `native-memory-audit` feature 提供，观察者由宿主维持生命周期。[实现](../../src/ucell-value-runtime/src/audit.rs) |
