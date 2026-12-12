# 给任务规则写测试

在 1250 毫秒到期的任务，应该在 1249 毫秒继续等待，在 1250 毫秒执行一次。这个边界直接把时间交给函数就能验证，测试不必等待真实时钟。

## 用参数控制时间

项目的 [scheduler_test.cer](examples/scheduler-project/tests/scheduler_test.cer) 用 `test_` 前缀声明测试入口。下面的例子构造任务 1，分别用两个时刻驱动 `advance`。

```cer
test_due_boundary() -> bool {
    before = advance(pending(1), 1249);
    at = advance(pending(1), 1250);
    return before.attempts == 0 andalso str_eq(before.status, "pending")
        andalso at.attempts == 1 andalso str_eq(at.status, "done");
}
```

测试返回 `true` 表示通过。取消测试还会启动一个 Actor，主动发 `Tick(1250)`，并返回带布尔值的 `Result`。由调用方安排时刻，测试就能分别检查业务边界和消息处理，而不受系统负载导致的定时延迟影响。

## 运行整套测试

```text
cel test target/tutorial-state/project --json
cel test target/tutorial-state/project --filter due_boundary --json
```

第一个报告应为 `passed: 5, failed: 0`，第二个应为 `passed: 1, filtered: 4`。五个测试覆盖以下规则。

| 测试 | 应保证的行为 |
| --- | --- |
| `test_due_boundary` | 到期时刻包含等号。 |
| `test_retry_waits_until_new_deadline` | 重试在新的截止时间前保持等待。 |
| `test_failure_stops_retrying` | 两次失败后继续推进时钟也不会再运行。 |
| `test_cancelled_task_does_not_run` | 已取消的任务不会执行，重复取消返回 `false`。 |
| `test_snapshot_rejects_new_version` | 读取器明确拒绝不支持的快照版本。 |

网络收发和跨进程文件恢复由第 8、9 课的运行步骤验证。以上五个测试可独立运行，无需先启动网络服务或准备快照。

## 练习

在目标目录的项目副本中，把 `src/jobs.cer` 的 `now_ms < task.due_ms` 临时改成 `now_ms <= task.due_ms`。再跑带 `--filter due_boundary` 的命令，应得到 `passed: 0, failed: 1`，进程退出码为 1。把条件恢复成 `<` 后重跑整套测试，应重新通过。

[上一课 · 从另一个终端操作任务](09-network-service.md) · [课程目录](README.md) · [下一课 · 打包并交付服务](11-package.md)
