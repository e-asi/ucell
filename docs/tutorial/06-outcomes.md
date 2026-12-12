# 处理失败和重试

收到到期消息后，服务还要决定如何处理任务的执行结果。用三个任务模拟常见情况。任务 1 一次成功，任务 2 第一次失败但第二次成功，任务 3 每次都失败。固定的模拟结果让重试规则可以反复验证。

## 从执行结果推导调度决定

[下载完整的 task_outcome.cer](examples/task_outcome.cer)。`perform` 返回 `Result<u64, String>`，成功时携带任务编号，失败时携带原因。`decide` 把一次执行的结果映射成调度器的下一步。

```cer
enum Outcome { Complete, Retry(i64), Failed(String) }
```

| 模式 | 调度决定 |
| --- | --- |
| `Ok(_)` | 任务完成。模式中的 `_` 丢弃成功值。 |
| `Err(reason)` 且是第一次尝试 | `Retry(50)`，在至少 50 毫秒后再次尝试。 |
| `Err(reason)` 且尝试次数已满 | `Failed(reason)`，保留最后一次失败的原因。 |

`case` 依次匹配分支。用 `Err(reason)` 可以给错误字符串一个局部名字。枚举分支同样可携带不同数据，`Outcome::Retry(delay)` 会取出延迟，`Outcome::Failed(reason)` 会取出失败原因。

## 看四次调度决定

```text
cel run docs/tutorial/examples/task_outcome.cer --json
```

`result.value` 是 `["done","retry","done","task failed"]`，依次来自任务 1 的第一次尝试、任务 2 的两次尝试和任务 3 的第二次尝试。这个小程序直接传入尝试次数观察每个分支。完整项目会把重试时间填回任务的 `due_ms`，交给下一次到期检查。

主动返回 `Err` 的函数仍完成了一次类型正确的调用。运行报告的 `ok` 用来描述程序有没有正常运行，业务返回值则在 `result.value` 中。需要直接向上传递错误时，可以在返回 `Result` 的函数体中用 `?`，第 8 课的快照读取会用到。[错误传播参考](../language/语义契约.md#求值顺序副作用与挂起)

## 练习

在 `main()` 中，把最后一次调用从 `decide(3, 2)` 改成 `decide(3, 1)`。最后一项应变为 `"retry"`。同一个任务的执行结果可以连续失败，调度决定取决于它已尝试了几次。

[上一课 · 让任务自己到点](05-timers.md) · [课程目录](README.md) · [下一课 · 换掉退出的 Worker](07-supervision.md)
