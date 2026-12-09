# 让任务自己到点

上一课必须有人发 `Ready(1250)` 才会检查到期时间。这次让运行时在 25 毫秒后给 Actor 送来一条 `Fire(1)` 消息。Actor 收到消息后，把任务 1 记进已触发列表。

## 安排一条发给自己的消息

[下载完整的 alarm.cer](examples/alarm.cer)。其中 `Alarm` 使用三个不同的编号概念。任务编号由调用方给出，`self(Alarm)` 返回收件 Actor 的引用，`send_after` 返回运行时分配的定时器编号。

```cer
    Schedule(id: u64, delay_ms: u64): u64 ->
        me = self(Alarm),
        send_after(delay_ms, me, Alarm::Fire(id)).

    Cancel(timer_id: u64): bool ->
        cancel_timer(timer_id).
```

`Schedule` 安排投递后就回复定时器编号。`Fire` 像普通消息一样交给 Actor 处理，触发时间还会受到运行时调度和邮箱中其他工作的影响。只要定时器仍可取消，`cancel_timer` 就返回 `true`。同一个定时器成功取消后，再取消会返回 `false`。如果消息已经发出去，取消操作无法撤回已投递的消息。

示例还用到了 Cel 的块式写法。完整源码中，`Fire(id: u64) { ... }` 只更新状态，花括号里的语句以分号结束。带返回值的块式函数把类型写在箭头后，例如 `main() -> Result<Vec<u64>, String> { ... }`，用 `return` 给出结果。上面 `Schedule` 的箭头式写法沿用第 4 课的规则。

## 运行两项任务

```text
cel run docs/tutorial/examples/alarm.cer --json
```

示例安排任务 1 在 25 毫秒后触发，安排任务 2 在 60000 毫秒后触发，然后立即取消任务 2。主程序断言两次取消的返回值分别为 `true` 和 `false`，随后每隔约 10 毫秒查询一次 `Fired()`，最多等 3 秒。报告的 `result.value` 是 `{"variant":"Ok","value":["1"]}`。

`std_timer:sleep` 会挂起当前任务，让运行时在等待期间继续处理其他工作。Cel 能从调用推导出这里的挂起点。用单调时钟计算等待上限，系统校时就不会打乱这段计时。[定时器 API](../api/std_timer.md)

## 练习

把第一次 `Alarm::Schedule(1, 25)` 的任务编号改成 7，保持延迟和取消逻辑。重复运行后，已触发列表应只有 7。

[上一课 · 让第一个 Actor 管理任务](04-first-actor.md) · [课程目录](README.md) · [下一课 · 处理失败和重试](06-outcomes.md)
