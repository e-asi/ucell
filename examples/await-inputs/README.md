# await 条件与遍历输入

普通动态 async、Actor Handler 和 Shell 可以直接写：

```text
if await ready(value) -> begin ... end end
while await ready(value) { ... }
for item in await load() { ... }
```

条件调用返回 bool。while 每轮重新求值，continue 也重新检查。for 每次进入循环时等待一次集合结果，然后遍历 Array、Slice 或 Vec 的快照。本例使用兼容的显式 `await`。现行源码可直接调用会挂起的函数。[挂起与控制流](../../docs/language/异步控制流.md)

在项目根目录运行：

```powershell
cargo build -p ucell --locked --offline
target/debug/ucell.exe run examples/await-inputs/main.cer --json
target/debug/ucell.exe run examples/await-inputs/actor.cer --actor Counter --handler Run --json
Get-Content examples/await-inputs/session.txt -Raw | target/debug/ucell.exe shell --json
```

三个示例都返回 i64 `20`。main 的捕获输出为 `01230load`：循环条件检查 0、1、2、3，if 再检查 0，集合只加载一次。Actor 的状态持续保留，嵌入常驻 Session 连续调用 Run 得到 20、40。Shell 最后只有 count/total 两个用户绑定，编译器临时变量不会成为会话绑定。

本批已执行这三个 CLI 场景和 6 项相关检查，没有运行性能基准或全量测试。参见[控制流语义](../../docs/language/异步控制流.md)和[开发记录](../../docs/工程记录/await条件与遍历输入-2026-11-14.md)。
