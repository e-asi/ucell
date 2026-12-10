# Shell 会话示例

命令和提示符见 [Shell 指南](../../docs/guide/Shell.md)。本目录为可以逐行输入或通过 stdin 提交的会话。

在交互终端输入 `twice(x: i64): i64 ->` 后按回车，再输入 `x * 2.`。提交前可按 ↑ 返回第一行修改，提交后也可按 ↑ 调回整个函数。输入 `tw` 后按 Tab 可补全刚定义的名字。

```powershell
Get-Content -Raw examples/shell/session.txt | .\target\debug\cel.exe shell
Get-Content -Raw examples/shell/module-session.txt |
    .\target\debug\cel.exe shell --module-root examples/shell/modules
```

| 示例 | 内容 |
| --- | --- |
| [session.txt](session.txt) | 绑定、赋值、集合和自定义函数 |
| [module-session.txt](module-session.txt) | 载入模块并调用模块函数 |
| [async-session.txt](async-session.txt) · [async-inference.txt](async-inference.txt) | 定时器、异步函数、异步结果绑定 |
| [async-control.txt](async-control.txt) · [async-control-module.txt](async-control-module.txt) | 跨等待的控制流和模块调用 |
| [large-bindings.txt](large-bindings.txt) · [large-values.txt](large-values.txt) | 会话保存的绑定与值 |
| [async-large-bindings.txt](async-large-bindings.txt) · [async-large-values.txt](async-large-values.txt) | 异步执行后的会话保存 |

Rust 宿主可以从 [shell_session.rs](../../src/cel-eval/examples/shell_session.rs) 查看会话嵌入方式。需要 JSON 回归时使用 [动态执行测试](../../tests/README.md)。
