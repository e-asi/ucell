# 找出任务列表中已到期的项

有了单项任务的到期规则，就可以同时管理多项任务。本课给每项任务一个编号，再按当前时刻找出已到期的编号。

## 给任务一个结构

新建 `task_list.cer`，或者[下载完整示例](examples/task_list.cer)。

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

main(): Vec<u64> ->
    tasks: Vec<Task> = vec:new(),
    vec:push(tasks, Task { id: 1, due_ms: deadline_after(1000, 250) }),
    vec:push(tasks, Task { id: 2, due_ms: deadline_after(1000, 500) }),
    vec:push(tasks, Task { id: 3, due_ms: deadline_after(1100, 150) }),
    ready_ids(tasks, 1250).
```

每个 `Task` 把编号和到期时刻放在一起。用 `Task { ... }` 构造一个值，用 `task.due_ms` 读取字段。`Vec<Task>` 是可以增长的任务向量，`vec:push` 把新任务追加到末尾。

`ready_ids` 依次扫描任务，把符合上一课 `is_due` 规则的编号放进新向量。它返回编号，查询顺序与加入任务的顺序一致。

## 预测结果，再运行

| 任务 | 加入时刻 | 延迟 | 到期时刻 | 在 1250 毫秒查询 |
| --- | ---: | ---: | ---: | --- |
| 1 | 1000 | 250 | 1250 | 到期 |
| 2 | 1000 | 500 | 1500 | 还需等待 |
| 3 | 1100 | 150 | 1250 | 到期 |

```text
cel run docs/tutorial/examples/task_list.cer --json
```

报告中的 `result` 是 `{"type":"Vec<u64>","value":["1","3"]}`。JSON 把这里的整数表示成字符串，Cel 程序里的向量元素仍是 `u64`。

如果空向量缺少类型上下文，给绑定写上元素类型，例如代码里的 `ids: Vec<u64>`。读者和编译器都能由此知道准备放进去的是任务编号。

## 练习

只改 `main()` 最后一行的查询时刻。用 **1249** 查询，应得到空向量。用 **1500** 查询，应依次得到 1、2、3。

[上一课 · 写第一个 .cer 程序](02-first-program.md) · [课程目录](README.md) · [下一课 · 让第一个 Actor 管理任务](04-first-actor.md)
