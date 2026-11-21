# 标准库异步文件与 TCP（2026-11-12 源码批次）

2026-11-15 后续已加入[持久 TCP 与纯 .cer 服务](持久TCP与cer服务.md)，支持监听、连接、多 accept、读写、关闭和创建 Actor 的资源回收；[服务示例](../../../examples/tcp-service/README.md)通过原 run 命令实际执行。本页保留较早的文件/一次性交换批次说明。

后续 run/eval 已新增 async main 与单次 Actor 入口，并通过 --allow-io 连接本驱动，见[动态异步与 Actor 调用](../runtime/动态异步与Actor调用.md)。本文保留 I/O 批次的接口及当时边界。

在[自动调度与定时器](../runtime/异步Actor自动调度与定时器.md)上新增可选标准 I/O 驱动，贯通编译器内建签名、Owned async Actor、文件工作池/TCP Reactor、类型化结果与等待唤醒。这里记录的是功能源码；本批完成编译衔接和新增 Handler 的静态 lowering，没有执行文件读写或启动网络服务。

## 语言接口

| 调用 | 返回值 | 行为 |
|---|---|---|
| `await std::fs::read(path:String,max_bytes:u64)` | `Result<Binary,String>` | 读取完整文件，超限报错 |
| `await std::fs::read_text(path:String,max_bytes:u64)` | `Result<String,String>` | 同上，并严格校验 UTF-8 |
| `await std::fs::write(path:String,bytes:Binary)` | `Result<u64,String>` | 创建或截断覆盖，返回写入字节数 |
| `await std::fs::write_text(path:String,text:String)` | `Result<u64,String>` | 按 UTF-8 字节覆盖，返回字节数 |
| `await std::net::tcp_exchange(address:String,request:Binary,max_bytes:u64)` | `Result<Binary,String>` | 非阻塞连接、发送、半关闭写端、读取响应到 EOF |

这些限定名由编译器保留，用户无需声明占位 async 函数，也不能覆盖或将它们作为普通入口执行。类型、效果、所有权与段边界继续由原有编译链检查：

```cer
actor Files {
    state { completed:u64=0 }
    async on Load(path:String)->Result<String,String> {
        result:Result<String,String>=await std::fs::read_text(path,4096);
        state.completed+=1;
        return result;
    }
}
```

I/O 系统错误、非 UTF-8 文本、超长文件/响应、非法 TCP 地址等返回业务 `Err(String)`。资源准入超额、未启用标准 I/O、取消和调用超时属于运行时 Fault，整次 Handler 不提交候选状态。业务 `Err` 本身是正常返回，仍会提交 Handler 产生的候选状态；文件或网络的外部效果不属于 Actor 状态事务。

## 宿主接入与执行模型

Rust 嵌入方使用 `scheduled_actor::Service::attach_with_io(&vm,actor_config,std_io_config)`。原有 `attach` 只创建调度/定时器服务，遇到内建文件或 TCP 操作会给出未启用错误。已启用时，内建 I/O intent 在注册后自动进入驱动，宿主不再调用 take_effect/resume。

`std_io::Config` 指定已有 root 目录、文件 worker 数、在途数、单操作数据量和请求总量。文件路径只接受相对路径及普通/当前目录组件，拒绝父目录跳转和绝对路径；解析现有文件或新文件父目录，检查它位于 root 中，拒绝已识别的目录/特殊文件和悬空符号链接。root 是路径范围配置，目录项被并发替换时不提供 OS 级路径隔离。

文件操作复用 `EffectExecutor`，默认两个 worker。每个操作从队列取出后再检查精确等待票据和截止；读写按 16 KiB 分块检查取消。同步磁盘调用始终在该池中执行，不占 Actor worker 或 TCP Reactor。写入不创建父目录，不保证原子替换或 fsync；错误或取消可能留下截断/部分写入的文件。

TCP 使用新增 `ucell_net::exchange::Reactor`：一个 Mio Poll owner 管理所有连接，无用户/原生回调；命令与文件完成通过 Waker 唤醒该 owner。只接受数字 IP 和端口（IPv6 使用 `[::1]:port`），不进行 DNS。每个 TCP 请求使用一条独立连接，写完后 shutdown(Write)，响应须由对端关闭写方向/连接形成 EOF。它适合有此协议约定的一次请求，不自动处理 HTTP、TLS、帧协议、流式双工或连接池。

每次连接服务最多 32 次 syscall / 64 KiB 数据；预算耗尽的连接进入 dirty 队列继续处理，避免边沿 readiness 丢失。token 单调分配、不复用；readiness、截止、错误和取消都只操作当前注册。网络取消会在驱动下一轮关闭连接，已经被 socket 接受的字节不承诺撤回。

## 容量、回执和生命周期

默认在途上限 64，允许 1–128；默认请求数据总量 16 MiB，可配置至 64 MiB。每次文件/TCP 的请求数据和读上限默认为 512 KiB，配置不能超过该值；字符串路径/地址最多 4096 字节且拒绝 NUL。文件 worker 为 1–8。最大在途数同时约束队列、文件执行、TCP 连接和未递交结果，不按请求创建线程。

每个准入操作持有一个 permit，直到结果成功进入 WaitRegistry 或确认其票据已经作废。编码结果遇到注册表 BufferFull 时保留同一份结果并重试递交，permit 不提前释放，也不重新读写或发送。结果回执使用原注册 ticket/关联 ID，继续受单个 1 MiB、聚合 8 MiB ready 载荷限制。内部完成回执被关闭/丢弃时以 RAII 清理本地等待，避免关闭竞态遗留孤立请求。

外部 I/O 的截止沿用 Service 默认 30 秒或更早的逐调用 deadline；过期未提交任务不开始系统调用。清理已过期请求时保留 Deadline 结果，即使时钟堆尚未扫描到它。原有单回合独占、原版本 pin、候选状态整体提交与回合间升级规则继续生效。

VM/service 关闭先取消 Actor 等待，再封闭 I/O 准入、唤醒并加入 TCP 驱动；套接字和待交回执由其 owner 释放。文件池新增显式 `shutdown_detached`，关闭准入但不在 VM 关闭路径等待不可中断的文件 syscall；尚在调用中的 worker 继续拥有自己的缓冲，返回后按取消状态清理。该方法不强制终止 OS 调用，既有 EffectExecutor 默认 shutdown 仍是 join/drain。

`Service::io_stats` 提供在途数、准入请求字节、累计准入、已递交结果和被栅栏拒绝回执数量；delivered 表示进入等待注册表，不表示业务处理或 Actor 状态已提交。

## 示例与检查

- `examples/async-io/main.cer`：5 个文件/网络 Handler。
- `examples/vm-actor-bridge/src/bin/standard_io.rs`：宿主启用 I/O，调用文本保存/加载和回环 TCP 请求的源码。仅编译，没有执行。
- `cargo check --workspace --all-features --locked`：编译衔接通过，日志 `target/standard-io-workspace-check.log`。
- `ucellc actor-async-vm-check examples/async-io/main.cer IoService 1`：5 个 Handler 静态 lowering 通过，日志 `target/standard-io-source-check.log`；运行的是编译器检查入口，没有执行 Handler。

按当前开发安排，没有跑测试、Clippy、示例程序、原生或 Linux 验收。本机仍有旧增量缓存锁清理权限提示。

普通 `ucell run/eval` 尚未启动 Actor/async 服务；TCP listen/accept 和持久连接的 read/write/close、DNS/TLS、监督树绑定、自动 async callee、嵌套 await 与 native Owned ABI 继续开发。
