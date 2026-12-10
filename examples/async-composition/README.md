# async 布尔组合

普通动态 async、Actor Handler 和 Shell 支持把 `await` 与 `andalso`、`orelse`、`not` 组合，保留从左到右和短路求值。可以用于 if/while 条件、赋值右侧、return 和 Shell 尾表达式。

```cer
accepted(): bool ->
    allowed = flag("a", true) andalso not flag("b", false),
    allowed orelse flag("skip", false).
```

上例输出 `ab`，结果 true；不会调用 `skip`。while 每次回到条件处重新求值，包括 continue 后。

在仓库根目录运行已构建的 debug CLI：

```powershell
target/debug/cel.exe run examples/async-composition/main.cer --json
target/debug/cel.exe run examples/async-composition/actor.cer --actor Gate --handler Check --json
Get-Content examples/async-composition/session.txt -Raw | target/debug/cel.exe shell --json
```

main 输出 `abccde`、返回 true；Actor 首次调用输出 `ab`、返回 true；Shell 三次提交均成功，合计输出 `ab`、最终返回 true，生成的私有临时值不成为用户绑定。

现行代码可以使用隐式挂起。见[算式、比较与调用参数](../async-expressions/README.md)、[case 与泛型函数](../async-match-generic/README.md)以及[挂起与控制流](../../docs/language/异步控制流.md)。
