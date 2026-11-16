# 异步控制流

普通解释执行、async Actor Handler 和 Shell 支持在 if/else、while、集合 for 与嵌套块中写 await 语句，以及 break、continue 和提前 return。局部类型使用原 HIR 推导，分支里的同名局部保持各自作用域。

```text
ucell run examples/async-control/main.cer --check --json
ucell run examples/async-control/main.cer --actor Counter --handler Run --arg 5 --check --json
ucellc owned-async-check examples/async-control/main.cer main
ucell run-project examples/async-control/project app.main --check --json
cargo run -p ucell-eval --example async_control_check --locked
```

以上命令只检查源码，不执行 CER、定时等待、Actor 或 I/O。Shell 只检查示例：

```powershell
Get-Content -Raw examples/shell/async-control.txt | target/debug/ucellc.exe shell --check --json
Get-Content -Raw examples/shell/async-control-module.txt | target/debug/ucell.exe shell --module-root examples/shell/modules --check --json
```

集合 for 使用一次求值的独立快照，修改原集合不改变已开始的迭代。循环回边进入原控制流节点，不增加异步调用深度；执行预算和恢复票据按整次调用累计。Shell 提交本身仍禁止显式 return，helper 可提前返回。

2026-11-14 已开放直接 await 条件/迭代对象，见[新示例](../await-inputs/README.md)：`if await ready()`、`while await ready()`、`for item in await load()`，三个动态入口已执行。算式/参数、短路复合条件中的 await、match 中的 await/跨段 return 或循环控制，以及 async 泛型仍未开放。普通 Owned 帧仍受 256 字节/64 字段布局约束，Shell 使用独立值列表。详情见[异步控制流](../../docs/异步控制流.md)。其余旧运行回归仍待集中验收。
