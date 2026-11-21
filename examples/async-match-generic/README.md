# case、隐式挂起与泛型

本组示例用 `case … of … end` 匹配可挂起调用的结果。模式绑定可跨等待点使用，普通函数和 Actor Handler 的挂起由编译器推断。

```powershell
.\target\debug\ucell.exe run examples/async-match-generic/main.cer --json
.\target\debug\ucell.exe run examples/async-match-generic/actor.cer --actor Counter --handler Add --arg 5 --json
Get-Content examples/async-match-generic/session.txt -Raw |
    .\target\debug\ucell.exe shell --json
```

第一个示例返回 `10`、输出 `kept`，覆盖结构体、Binary、Map、Result、Vec 和 Integer 约束。Actor 示例返回 `5`。Shell 示例最后返回 `7`，会话中保留显式声明的绑定。

[语言参考](../../docs/language/语言参考.md) · [分支与泛型语义](../../docs/language/async匹配与泛型.md)
