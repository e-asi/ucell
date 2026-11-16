# match 挂起与 async 函数泛型

普通动态 async、Actor Handler 和 Shell 支持 match 分支中的 await，以及 `match await load()`。Option、Result、用户枚举的绑定值可以跨等待点存活，分支内 return、循环中的 break/continue 按选中路径执行。

async 函数模板复用现有类型推断和实例化：

```text
async fn echo<T>(value:T)->T{
 await std::time::sleep_ms(0);
 return value;
}
async fn choose<T>(value:Option<T>,fallback:T)->T{
 match value{
  Some(item)=>{return await echo(item);},
  None=>{return await echo(fallback);}
 }
}
```

支持现有具体标量、String、Vec、Map、Binary、用户结构体/枚举及 Option/Result 组合，保留 Scalar/Integer/Bool 约束。每个实例都有具体签名和独立异步控制图，不使用类型擦除。Actor Handler 本身仍须具体签名，可以调用泛型 helper。

```powershell
target/debug/ucell.exe run examples/async-match-generic/main.cer --json
target/debug/ucell.exe run examples/async-match-generic/actor.cer --actor Counter --handler Add --arg 5 --json
Get-Content examples/async-match-generic/session.txt -Raw | target/debug/ucell.exe shell --json
```

main 返回 10，输出 kept；Actor 返回 5；Shell 返回 7，仅保存用户绑定。main 同时使用泛型 Document、Binary、Map、Result 和 Vec，以及 Integer 约束。

match 至多 64 个分支，选中分支的活跃输入包遵守现有 nominal 布局上限；大规模 Shell 输入也可能在这一边界被拒绝。每函数 256 个静态 await、1024 分段，泛型实例总数最多 256，异步调用图另有函数/操作预算。原所有权规则、取消、截止与 fuel 检查保持。

泛型类型声明、Actor 类型/Handler 泛型、native upgrade hook 中的模板调用、间接调用与原生 async ABI 扩展仍待开发。详见[语义与边界](../../docs/async匹配与泛型.md)。
