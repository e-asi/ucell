# Shell 模块示例

本目录是 Shell 的模块源码根。`app.math` 位于 [app/math.cer](app/math.cer)，并导入 [app/model.cer](app/model.cer)。[app/async_math.cer](app/async_math.cer) 提供可挂起的函数。作为库加载的模块可以省略 `main`。

```powershell
cel shell --module-root examples/shell/modules
```

进入会话后输入以下命令。

```text
load("app.math").
app.math.twice(21).
modules().
reload().
quit().
```

`modules()` 区分显式加载的模块及其所有依赖。显式调用 `load("app.model")` 后，可以直接引用该模块的类型名。重新载入可兼容的函数体后，新调用使用新实现。修改保存值正在使用的类型时，重载会拒绝候选快照，可用 `drop("name")` 释放相关绑定后再试。

[会话脚本](../README.md) · [Shell 语法与命令](../../../docs/guide/Shell.md)
