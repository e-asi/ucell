# 模块 `debug`

运行时调试与执行堆栈观测模块。

## 导出函数

### `debug:stacktrace/0`

```cer
stacktrace(): String
```

返回当前调用点（含异步 await 链、同步调用链与源码行号）的执行堆栈文本。

### `debug:print_stacktrace/0`

```cer
print_stacktrace(): void
```

向标准输出打印当前执行堆栈并换行。

