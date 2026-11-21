# 普通 async 的 Owned 帧示例

`main.cer` 的 workflow 在两个顶层 await 之间保留 String 与 Vec<String>，段内使用推导式、for、while 和字符串修改。enrich 的声明提供参数/返回类型，VM 不会自动执行它；外部驱动显式取得请求并回复。

查看计划的源码入口：

```text
ucellc owned-async-check examples/async-owned/main.cer workflow
ucellc emit-owned-async-mir examples/async-owned/main.cer workflow
```

Rust 嵌入示例位于 `examples/vm-actor-bridge/src/bin/owned_async.rs`。Frame 每次 poll 有限指令，等待后只接纳匹配的一次性票据与类型化结果，不重放前段。该示例仅提供模拟 enrich 的回复，本批没有运行任何程序或 I/O。

边界限制与编码语义见[Actor 与异步 Owned 值](../../docs/architecture/runtime/Actor与异步Owned值.md)。后续已加入具体同步 helper 和显式 async Actor driver，见[可暂停调用与异步 Actor](../../docs/architecture/runtime/可暂停调用与异步Actor.md)；自动 Reactor 提交与原生 Owned continuation ABI 仍待开发。
