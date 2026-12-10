# 算式与调用参数中的 await

普通动态 async、Actor Handler、Shell 现在可以在算式、比较和命名调用参数里等待：

```cer
total(): i64 ->
    value = add(number(2), number(3)) * 2,
    value += number(number(1)),
    if number(4) > 3 -> value + number(1); _ -> value end.
```

保留从左到右的求值顺序与布尔短路。较早的同步参数在后续参数等待之前执行；前面失败时不执行后面的 await。集合变更调用保留简单局部接收者，例如 `vec_push(values,await load())` 修改原集合。

```powershell
target/debug/cel.exe run examples/async-expressions/main.cer --json
target/debug/cel.exe run examples/async-expressions/actor.cer --actor Counter --handler Add --json
Get-Content examples/async-expressions/session.txt -Raw | target/debug/cel.exe shell --json
```

main 返回 50，输出 `abcdefghijk`；Actor 首次返回 6（常驻连续调用为 6、11）；Shell 最终返回 11，仅保留用户绑定 total。

其他用法见 [case 与泛型函数](../async-match-generic/README.md)、[聚合与错误传播](../../docs/language/错误传播与复杂挂起表达式.md)和[函数值调用](../../docs/language/挂起推导式与函数值.md)。跨段临时值仍计入帧布局和内存预算。
