# async Actor 文件与 TCP（功能源码）

`main.cer` 演示内建异步文件文本/二进制读写和 TCP 一次请求。无需提供占位 async 函数，返回值是 `Result`；顶层 await 和显式局部类型沿用 Owned async VM 的规则。

Rust 接入示例：`examples/vm-actor-bridge/src/bin/standard_io.rs`。它通过 `Service::attach_with_io` 显式启用标准 I/O，配置临时文件根目录，再投递消息和接收回复；TCP 对端按“请求 EOF → 响应 EOF”约定通信。普通 `ucell run` 目前还不启动该 Actor。

本批静态检查：

```text
ucellc actor-async-vm-check examples/async-io/main.cer IoService 1
```

5 个 Handler 的 lowering 已通过，Rust 嵌入源码编译通过；没有执行示例、写入数据文件或启动服务器。接口、容量及关闭语义见[标准库异步文件与 TCP](../../docs/architecture/services/标准库异步文件与TCP.md)。
