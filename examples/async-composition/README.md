# async 布尔组合

普通动态 async、Actor Handler 和 Shell 支持把 `await` 与 `&&`、`||`、`!` 组合，保留从左到右和短路求值。可以用于 if/while 条件、let 初始化、简单局部变量赋值、return 和 Shell 尾表达式。

```text
let accepted=await flag("a",true)&&!await flag("b",false);
accepted||await flag("skip",false)
```

上例输出 `ab`，结果 true；不会调用 `skip`。while 每次回到条件处重新求值，包括 continue 后。

在仓库根目录运行已构建的 debug CLI：

```powershell
target/debug/ucell.exe run examples/async-composition/main.cer --json
target/debug/ucell.exe run examples/async-composition/actor.cer --actor Gate --handler Check --json
Get-Content examples/async-composition/session.txt -Raw | target/debug/ucell.exe shell --json
```

main 输出 `abccde`、返回 true；Actor 首次调用输出 `ab`、返回 true；Shell 三次提交均成功，合计输出 `ab`、最终返回 true，生成的私有临时值不成为用户绑定。

await 目标仍须为命名函数调用。后续已接入[算式/比较与调用参数](../async-expressions/README.md)、[match 与 async 函数泛型](../async-match-generic/README.md)；Actor 类型泛型和原生 LLVM async ABI 扩展仍待开发。详见[异步语义](../../docs/异步控制流.md)。
