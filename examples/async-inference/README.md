# 异步局部类型推导

`main.cer` 包含 async 调用链、未标注类型的标量与 struct 局部、推导的 await Result，以及 async Actor Handler。函数参数和返回签名仍显式声明；根层局部按声明顺序使用普通 HIR 推导。缺少上下文的 `None()`、`Err(...)` 等构造仍需注解。

```text
ucell run examples/async-inference/main.cer --check --json
ucellc owned-async-check examples/async-inference/main.cer main
ucell run examples/async-inference/main.cer --actor Counter --handler Next --check --json
cargo run -p ucell-eval --example async_inference_check --locked
```

这些命令只检查源码，不启动 CER VM、Actor、定时器或 I/O。Rust 静态驱动还检查两种异步帧计划与显式注解版本相等、错误注解/作用域/移动拒绝及 Shell 定义替换失败后的旧上下文。两端 Shell 例子见 [async-inference.txt](../shell/async-inference.txt)。

await 返回分类保留 Copy/Owned：整数可重复使用，String 等值依然要求移动或显式 clone。await 位置、帧容量、预算与原生 ABI 保持当前契约；嵌套/分支/循环 await 尚未开放。本批完成编译与静态检查，运行验收仍待集中调试。
