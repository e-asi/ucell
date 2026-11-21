# 语言内本地 Actor（开发源码）

`main.cer` 包含 Counter、Forward 和 Launcher：创建实例、发送消息、等待回复、传递 ActorRef，以及在处理器中等待定时器。`io.cer` 演示子 Actor 读取文件，需要显式 --allow-io。

```text
ucell run examples/local-actors/main.cer --check --json
ucellc actor-async-vm-check examples/local-actors/main.cer Forward 1
ucell run examples/local-actors/io.cer --allow-io --check --json
```

本批这些入口完成静态检查，未执行程序。去掉 --check 才进入实际运行；--max-actors 控制包括入口在内的实例数，--mailbox-capacity 控制源 spawn 的邮箱。send 等待入队，call 等待处理，根返回后 CLI 继续处理已接收消息直到组静止或总预算终止。

Rust 嵌入源码：`examples/vm-actor-bridge/src/bin/local_actors.rs`。详细类型、错误、预算与生命周期说明见[语言内本地 Actor 与消息调用](../../docs/language/语言内本地Actor与消息调用.md)。
