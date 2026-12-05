# Rust 运行时 API

[.cer 系统原语](system-primitives.md) 供编写标准库封装使用。这里索引 Rust 宿主可见的函数、类型、字段、枚举、trait 与关联方法，以及原生 C ABI。

## 生成与查阅

在仓库根目录执行：

```sh
cargo doc --workspace --locked --all-features --no-deps --lib
```

下表链接会打开本地生成产物。也可在 [cel-runtime 的 rustdoc](../../target/doc/cel_runtime/index.html) 顶部搜索 `cel_net::sockets::Reactor`、`cel_eval::evaluate_with_runtime` 等路径。每个 crate 的 `All Items` 汇总当前目标上公开的项，方法与 trait 实现列在相应类型页面。条目可追到定义源码。生成产物使用 Cargo 的目标目录，受目标平台和 feature 影响。

在 Linux 上运行同一命令可以查 epoll 等 Linux 专用项。在 Windows 上生成的是 IOCP、AcceptEx 等 Windows 专用项。配置过 Linux C 交叉编译器和目标依赖的环境也可传入 `--target x86_64-unknown-linux-gnu`。Windows/Linux 专用源码可从 [cel-io](../../src/cel-io/src/lib.rs) 与 [cel-net](../../src/cel-net/src/lib.rs) 的条件模块声明直接进入。

## 运行时 crate 索引

| 职责 | 本地 rustdoc |
| --- | --- |
| 嵌入、Actor 与执行 | [cel-eval](../../target/doc/cel_eval/index.html) · [cel-nested-vm](../../target/doc/cel_nested_vm/index.html) · [cel-runtime](../../target/doc/cel_runtime/index.html) · [cel-scheduler](../../target/doc/cel_scheduler/index.html) · [cel-mailbox](../../target/doc/cel_mailbox/index.html) · [cel-supervisor](../../target/doc/cel_supervisor/index.html) · [cel-async-vm](../../target/doc/cel_async_vm/index.html) · [cel-async-host](../../target/doc/cel_async_host/index.html) · [cel-coro](../../target/doc/cel_coro/index.html) · [cel-timer](../../target/doc/cel_timer/index.html) · [cel-effects-executor](../../target/doc/cel_effects_executor/index.html) |
| I/O、套接字、TLS 与节点 | [cel-io](../../target/doc/cel_io/index.html) · [cel-net](../../target/doc/cel_net/index.html) · [cel-tls](../../target/doc/cel_tls/index.html) · [cel-distributed](../../target/doc/cel_distributed/index.html) · [cel-rpc](../../target/doc/cel_rpc/index.html) · [cel-protocol](../../target/doc/cel_protocol/index.html) · [cel-wire](../../target/doc/cel_wire/index.html) · [cel-schema](../../target/doc/cel_schema/index.html) |
| 状态、持久化与资源 | [cel-app](../../target/doc/cel_app/index.html) · [cel-store](../../target/doc/cel_store/index.html) · [cel-inbox](../../target/doc/cel_inbox/index.html) · [cel-cache](../../target/doc/cel_cache/index.html) · [cel-table](../../target/doc/cel_table/index.html) · [cel-memory](../../target/doc/cel_memory/index.html) · [cel-allocator](../../target/doc/cel_allocator/index.html) · [cel-counter](../../target/doc/cel_counter/index.html) |
| 代码生命周期、发布与原生接口 | [cel-lifecycle](../../target/doc/cel_lifecycle/index.html) · [cel-code-lifetime](../../target/doc/cel_code_lifetime/index.html) · [cel-loader](../../target/doc/cel_loader/index.html) · [cel-abi](../../target/doc/cel_abi/index.html) · [cel-native-async](../../target/doc/cel_native_async/index.html) · [cel-native-adapter](../../target/doc/cel_native_adapter/index.html) · [cel-value-runtime](../../target/doc/cel_value_runtime/index.html) · [cel-value-audit](../../target/doc/cel_value_audit/index.html) · [cel-release](../../target/doc/cel_release/index.html) · [cel-upgrade](../../target/doc/cel_upgrade/index.html) · [cel-arb](../../target/doc/cel_arb/index.html) |

`cel` 和 `cel-noded` 提供进程入口。用命令的 `--help` 查运行选项，用 [语言参考](../language/语言参考.md) 查 `cel` 的运行方式。生成命令也包含工作区编译器库，相关职责见 [源码索引](../../src/README.md)。

## 常用调用入口和生命周期

| 入口 | 调用契约 |
| --- | --- |
| [`cel_eval`](../../target/doc/cel_eval/index.html) | 使用 `evaluate` 或 `evaluate_with_runtime` 编译执行源码。后者可传入 I/O、进程上下文等宿主能力。编译诊断和执行结果分别检查。 |
| [`cel_nested_vm::eval`](../../target/doc/cel_nested_vm/eval/index.html) | 用受验证的 MIR 构造 `Program`。调用时传入入口名、参数和执行预算。通过 `Outcome` 检查回复、错误和实际后端。 |
| [`cel_net::sockets`](../../target/doc/cel_net/sockets/index.html) | 在同一个 `Reactor` 上提交和轮询请求。操作 ID 对应完成事件，句柄属于所属 reactor。取消部分读写会退役连接。`SocketSlots` 供协议驱动与 TCP/TLS 共享句柄配额。`active_read` 进入主动收包，`pause_read` 保留已读取的半包数据。 |
| [`cel_tls`](../../target/doc/cel_tls/index.html) | 先构造客户端或服务端配置，再用 `accept` 或 `connect` 包装实现 `Read + Write` 的传输。由调用者驱动握手与就绪事件。 |
| [`cel_value_runtime::native`](../../target/doc/cel_value_runtime/native/index.html) | `Buffer` 与 `BorrowedBuffer` 按已知 `ValueShape` 管理原生值布局。跨调用传递原生指针时遵守对应类型的内存和所有权约束。 |
| [`cel_table::snapshots::SnapshotTable`](../../src/cel-table/src/snapshots.rs) | `get` 取得不可变的 `Row` 快照。`put` 和 `remove` 在键所在的分片锁内检查 `Condition`，`update_counter` 对已有大端 i64 做检查溢出的加法。直接使用 Rust 表时由持有者负责释放；.cer 服务包装层管理域配额、Actor 所有权与后台释放。[.cer 表接口](../api/std_table.md) |

架构文档补充 [I/O 与网络约束](../architecture/README.md)、[Actor 资源生命周期](../architecture/services/常驻Actor服务与请求隔离.md) 和 [TLS 集成](../architecture/services/TLS服务端.md)。仓库内部各 crate 的 `pub` 接口按当前源码版本文档化。C ABI 的版本和兼容性约束见下节。

## C ABI

- **访客入口** `cel_guest_v1` 与 `cel_guest_async_v1` 分别返回同步与异步描述符。查 [C 头文件](../../include/cel_guest_abi.h)、[同步 ABI](../architecture/runtime/原生ABI-v1.md)、[异步 ABI](../architecture/runtime/原生异步ABI.md) 和 [C 互操作示例](../architecture/runtime/原生ABI-C互操作.md)。
- **NIF** `cel_nif_abi_version`、`cel_nif_<func>` 与可选的 `cel_nif_free` 由 NIF 库实现。签名、类型标签和输出缓冲区约定见 [NIF 宿主模块](../../src/cel-nested-vm/src/nif.rs)。
- **原生值运行时** 下面这些链接符号供同一编译器/运行时版本生成的代码使用。指针对应当前镜像已验证的布局，调用方需要满足源码的 `Safety` 约束。

| 符号 | 作用与约束 |
| --- | --- |
| `cel_value_codec_v1` | 根据注册表操作编号执行纯值 codec。输入和输出指针须匹配该操作的布局，输出与输入分离。状态 `0` 表示 ABI 调用成功，输出仍可能含语言级 `Err`。[实现](../../src/cel-value-runtime/src/lib.rs) |
| `cel_heap_codec_v1` | 根据精确的类型化内建名称分派 Heap 编解码，输入与输出使用同一镜像布局。状态码规则同 value codec。[实现](../../src/cel-value-runtime/src/lib.rs) |
| `cel_heap_alloc_site_v1` | 为编译器生成的 Heap 分配点分配快照。传入同一镜像的已对齐零初始化原子槽和有效名称。空指针请求调用方转用通用 codec。[实现](../../src/cel-value-runtime/src/heap_fast.rs) |
| `cel_heap_snapshot_enabled_v1` | 查询当前执行上下文是否启用原生 Heap 快照路径。[实现](../../src/cel-value-runtime/src/heap_fast.rs) |
| `cel_native_begin_v2` | 在当前线程安装同步计量作用域。回调和上下文在作用域结束前保持有效，每个线程同时只允许一个作用域。[实现](../../src/cel-value-runtime/src/meter.rs) |
| `cel_native_end_v1` | 结束当前线程作用域，按需报告内存峰值。失败路径回收计量器追踪的分配，成功路径由调用者接管返回值的分配。[实现](../../src/cel-value-runtime/src/meter.rs) |
| `cel_native_tick_v1` | 扣除执行配额，返回是否可继续。无活动计量作用域时直接成功。[实现](../../src/cel-value-runtime/src/meter.rs) |
| `cel_native_enter_v1` | 在活动作用域内检查调用深度，成功时记录进入。[实现](../../src/cel-value-runtime/src/meter.rs) |
| `cel_native_leave_v1` | 对已成功进入的调用记录退出。[实现](../../src/cel-value-runtime/src/meter.rs) |
| `cel_native_output_v1` | 把指定长度的已初始化字节交给输出回调并计量。输入只需在同步调用期间有效。[实现](../../src/cel-value-runtime/src/meter.rs) |
| `cel_native_number_v1` | 将类型编号 `0/1/2` 对应的 `i64/u64/bool` 格式化后交给输出路径。[实现](../../src/cel-value-runtime/src/meter.rs) |
| `cel_native_alloc_v1` | 分配 C 内存，活动计量器会检查限额，失败返回空指针。[实现](../../src/cel-value-runtime/src/meter.rs) |
| `cel_native_free_v1` | 释放调用方当前拥有的、与运行时分配器匹配的内存，并更新活动计量器。[实现](../../src/cel-value-runtime/src/meter.rs) |
| `cel_native_audit_v1` | 按镜像注册内存审计观察者。由 `native-memory-audit` feature 提供，观察者由宿主维持生命周期。[实现](../../src/cel-value-runtime/src/audit.rs) |
