# 写第一个 .cer 程序

上一课把到期规则写进了 Shell。现在把计算到期时刻和判断是否到期封装成函数，保存到一个可以反复运行的文件。

## 把规则写成函数

新建 `deadline.cer`，或者[下载完整示例](examples/deadline.cer)。

```cer
deadline_after(now_ms: u64, delay_ms: u64): u64 ->
    now_ms + delay_ms.

is_due(now_ms: u64, due_ms: u64): bool ->
    now_ms >= due_ms.

main(): bool ->
    due_ms = deadline_after(1000, 250),
    std_io:println_u64(due_ms),
    is_due(1250, due_ms).
```

`deadline_after` 的两个参数和返回值都是 `u64`，即 64 位无符号整数。这里用非负整数表示毫秒。箭头后的最后一个表达式给出函数返回值，点结束函数声明。

`main()` 是这个程序的入口。它先算出到期时刻，再调用标准库的 `std_io:println_u64` 打印，最后返回判断结果。函数体里的逗号按顺序连接这三步。

## 从命令行运行

在仓库根目录执行下面的命令。如果文件保存在自己的目录中，就传入实际文件路径。

```text
cel run docs/tutorial/examples/deadline.cer --json
```

命令打印一行 JSON，其中的 `stdout` 和 `result` 分别记录打印内容和返回值。

| 字段 | 本次结果 |
| --- | --- |
| `stdout` | `"1250\n"`，也就是程序打印的 1250 和换行。 |
| `result` | `{"type":"bool","value":true}`，也就是 `main()` 返回的布尔值。 |

也可以用 `check` 单独检查源码。

```text
cel check docs/tutorial/examples/deadline.cer --json
```

检查成功时报告中的 `ok` 是 `true`。如果误把最后一次调用里的 1250 写成带双引号的 `"1250"`，检查会报类型不匹配。双引号构造字符串，`is_due` 的第一个参数要求整数。

## 练习

只把延迟从 250 改成 **300**，保持查询时刻为 1250。重新运行后，程序应打印 1300，返回 `false`。

[上一课 · 用 Shell 算出到期时间](01-shell.md) · [课程目录](README.md) · [下一课 · 找出任务列表中已到期的项](03-task-list.md)
