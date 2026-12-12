# 换掉退出的 Worker

任务返回 `Err` 时，Worker 还活着，可以接着处理其他任务。Worker 自己退出时，持有它引用的一方需要发现退出，并决定如何继续。本课保留监督规格，让运行时创建一个替代实例。

## 监视旧实例，查找新实例

[下载完整的 supervised_worker.cer](examples/supervised_worker.cer)。`Owner` 持有一个 `ChildRef<Worker>` 规格。它通过 `child(slot, Worker)` 查找规格当前对应的 `ActorRef<Worker>`。

```cer
        slot = supervise(Worker, "transient", 3, 1000);
        first = child(slot, Worker);
        call(first, Worker::Run(1));
        before = call(first, Worker::Count());
        watch = monitor(first, Worker);
        exit(first, Worker, "demo worker failure");
        down(watch, Worker);

        next = child(slot, Worker);
```

`"transient"` 为异常退出的子实例启用自动重启，示例给这个规格配置 1000 毫秒内最多 3 次重启的额度。先 `monitor` 再请求退出，可以用对应的监视引用在 `down` 等到旧实例的退出。示例用 `exit` 主动制造一次可复现的失败。

## 看哪些数据留了下来

```text
cel run docs/tutorial/examples/supervised_worker.cer --json
```

`result.value` 是 `["1","0","1"]`。旧 Worker 完成过一个任务，新 Worker 按默认状态初始化，计数为 0。只有重新提交任务 2 后，它的计数才增至 1。旧 Actor 引用不会指到新实例，重启也不会转移旧状态或重放邮箱。

让调度器持有任务编号、尝试次数和任务状态，就能在替换执行者后明确决定哪些任务还要执行。本课专门演示替换执行者。后面的完整项目把模拟任务直接做成短小的计算函数，任务账本仍由调度器统一管理。结束示例时用 `unsupervise` 移除子规格，然后停止 `Owner`。[Actor 生命周期与监督](../services/actor.md#监督和停机)

## 练习

在读取 `after_run` 之前，再调用一次 `call(next, Worker::Run(3));`。结果应变为 `["1","0","2"]`。

[上一课 · 处理失败和重试](06-outcomes.md) · [课程目录](README.md) · [下一课 · 让任务跨进程恢复](08-checkpoints.md)
