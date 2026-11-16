# 算式与调用参数中的 await

普通动态 async、Actor Handler、Shell 现在可以在算式、比较和命名调用参数里等待：

```text
let total=add(await number(2),await number(3))*2;
total+=await number(await number(1));
if await number(4)>3 { return total+await number(1); }
```

保留从左到右的求值顺序与布尔短路。较早的同步参数在后续参数等待之前执行；前面失败时不执行后面的 await。集合变更调用保留简单局部接收者，例如 `vec_push(values,await load())` 修改原集合。

```powershell
target/debug/ucell.exe run examples/async-expressions/main.cer --json
target/debug/ucell.exe run examples/async-expressions/actor.cer --actor Counter --handler Add --json
Get-Content examples/async-expressions/session.txt -Raw | target/debug/ucell.exe shell --json
```

main 返回 50，输出 `abcdefghijk`；Actor 首次返回 6（常驻连续调用为 6、11）；Shell 最终返回 11，仅保留用户绑定 total。

后续已支持 [match await 与 async 函数泛型](../async-match-generic/README.md)。聚合字面量/字段/索引表达式内部的 await、复杂左值和函数值间接调用仍待开发。原有类型、所有权、执行预算及取消限制保持，跨段临时值计入布局和内存预算。详见[异步控制流](../../docs/异步控制流.md)。
