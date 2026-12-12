# 让第一个 Actor 管理任务

上节的任务列表由 `main()` 一次性创建。现在让一个 `Scheduler` Actor 保存列表。调用方先发消息登记任务，过一会儿再向同一个实例查询哪些任务已经到期。

## 把任务列表放进状态

新建 `task_scheduler.cer`，或者[下载完整示例](examples/task_scheduler.cer)。

```cer
struct Task {
    id: u64,
    due_ms: u64
}

deadline_after(now_ms: u64, delay_ms: u64): u64 ->
    now_ms + delay_ms.

is_due(now_ms: u64, due_ms: u64): bool ->
    now_ms >= due_ms.

ready_ids(tasks: Vec<Task>, now_ms: u64): Vec<u64> ->
    ids: Vec<u64> = vec:new(),
    for task in tasks {
        if is_due(now_ms, task.due_ms) ->
            vec:push(ids, task.id)
        end
    },
    ids.

actor Scheduler {
    state { tasks: Vec<Task> = vec:new() }

    Schedule(id: u64, now_ms: u64, delay_ms: u64): u64 ->
        due_ms = deadline_after(now_ms, delay_ms),
        vec:push(state.tasks, Task { id: id, due_ms: due_ms }),
        due_ms.

    Ready(now_ms: u64): Vec<u64> ->
        ready_ids(clone(state.tasks), now_ms).
}

main(): Vec<u64> ->
    scheduler = spawn(Scheduler),
    call(scheduler, Scheduler::Schedule(1, 1000, 250)),
    call(scheduler, Scheduler::Schedule(2, 1000, 500)),
    call(scheduler, Scheduler::Schedule(3, 1100, 150)),
    ids = call(scheduler, Scheduler::Ready(1250)),
    stop(scheduler, Scheduler),
    ids.
```

- `state` 是这个实例的私有状态。每次 `spawn(Scheduler)` 都从自己的空向量开始。
- `Schedule` 和 `Ready` 是两个 Handler。`Schedule` 追加任务并回复到期时刻，`Ready` 用列表快照计算到期编号。示例显式写出 `clone`，保留 Actor 自己的列表。
- `spawn` 生成实例引用。`call` 向该实例发送一条消息并等待 Handler 的返回值，所以上面三次登记完成后才开始查询。`stop` 关闭本次创建的实例。

用 `run` 执行 `main()`，一次完成登记、查询和关闭。

```text
cel run docs/tutorial/examples/task_scheduler.cer --json
```

报告中的 `result` 仍是 `{"type":"Vec<u64>","value":["1","3"]}`。到期规则和上一课一样，任务列表的所有者现在是 Actor。

## 对同一个实例发多条消息

用 `serve` 启动常驻的 `Scheduler`，逐行提交 Handler 调用。本课继续由调用方在请求中提供毫秒时刻。

```text
cel serve docs/tutorial/examples/task_scheduler.cer --actor Scheduler
```

输入下面的请求，最后一行结束会话。也可以[下载请求输入](examples/scheduler_requests.txt)。

```text
Ready(1250)
Schedule(1, 1000, 250)
Schedule(2, 1000, 500)
Schedule(3, 1100, 150)
Ready(1250)
Ready(1500)
:stop
```

在 Windows PowerShell 中，可以一次重放这些请求。

```powershell
Get-Content -Raw docs/tutorial/examples/scheduler_requests.txt | cel serve docs/tutorial/examples/task_scheduler.cer --actor Scheduler
```

`serve` 会输出多行 JSON。忽略开头的 `ready` 和结束的 `closed` 事件，六条请求的 `result.value` 依次如下。

| 请求 | `result.value` |
| --- | --- |
| 初次 `Ready(1250)` | `[]` |
| 登记任务 1 | `"1250"` |
| 登记任务 2 | `"1500"` |
| 登记任务 3 | `"1250"` |
| 再查 `Ready(1250)` | `["1","3"]` |
| 查询 `Ready(1500)` | `["1","2","3"]` |

开头和中途都问 1250 毫秒，答案却变了。这是因为同一个 Actor 保存了三次登记提交后的状态。`Ready` 是读取操作，因此后一次查询仍能看到任务 1 和 3。

## 练习

在 `:stop` 前加上 `Schedule(4, 1500, 0)` 和 `Ready(1500)`。任务 4 的到期时刻应为 1500，新查询应得到 1、2、3、4。再开一个新会话，第一条消息就发 `Ready(1500)`，结果应为空向量。

[上一课 · 找出任务列表中已到期的项](03-task-list.md) · [课程目录](README.md) · [下一课 · 让任务自己到点](05-timers.md) · [查阅 Actor 与消息参考](../services/actor.md)
