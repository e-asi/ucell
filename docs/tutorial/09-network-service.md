# 从另一个终端操作任务

第 8 课的 `resume` 跑完待执行任务就退出。现在从同一份快照启动服务，一边等待网络请求，一边让 `Clock` 推进任务。

## 一行请求，一行回复

本课用 TCP 上的换行符切分消息。客户端发送一行 UTF-8 JSON，服务器解析请求、调用 `Scheduler`，回复一行 JSON 后关闭该连接。TCP 是字节流，数据可能分多次到达，`tcp_read_line_timeout` 会等到整行或该次读取结束。

| 发送的 JSON | 回复中的字段 |
| --- | --- |
| `{"op":"schedule","id":5,"delay_ms":0}` | `result` 为 `true`，表示登记成功。 |
| `{"op":"status"}` | `result` 为当前任务数组。 |
| `{"op":"cancel","id":6}` | `result` 为布尔值，表示是否取消了待执行任务。 |
| `{"op":"stop"}` | `result` 为 `true`，随后退出接收循环并保存快照。 |
| `{"op":"oops"}` | `error` 为 `"unknown operation"`。 |

协议模块限制请求行最多 4096 字节，读取和写入有 3 秒超时。服务只监听本机回环地址，串行处理连接，适合单机练习。文件保存的结果看服务终端的最终运行报告。收到 `stop` 的回复只表明服务已接收关闭请求。[网络 I/O 手册](../services/network.md)

## 打开两个终端

先完成第 8 课的 `seed` 和 `resume`，保留练习目录中的 `schedule.json`。这些命令使用上节已复制的项目。[打开项目准备步骤](08-checkpoints.md#项目文件)

终端 A 运行服务。最后一个参数是本地端口，如果端口已占用，可以在两个终端换成同一个空闲端口。发请求前给服务留出启动时间。单次接收连接最长等待 60 秒，命令为整个演示留出两分钟。

```text
cel run-project target/tutorial-state/project main --allow-io --io-root target/tutorial-state --timeout-ms 120000 --json -- serve schedule.json 4078
```

终端 B 使用 [scheduler_client.cer](examples/scheduler_client.cer)。客户端把命令行参数编码成 JSON，连接、收发并释放自己的套接字。

```text
cel run docs/tutorial/examples/scheduler_client.cer --allow-io --json -- 4078 schedule 5 0
cel run docs/tutorial/examples/scheduler_client.cer --allow-io --json -- 4078 schedule 6 60000
cel run docs/tutorial/examples/scheduler_client.cer --allow-io --json -- 4078 cancel 6
cel run docs/tutorial/examples/scheduler_client.cer --allow-io --json -- 4078 status
```

在客户端报告中，`result.value` 是 Cel 的 `Result`，里面的 `value` 是服务回复。前 3 条命令得到 `{"result":true}`。查询时，任务 6 应为 `cancelled`，尝试次数是 0。任务 5 在时钟轮询处理后成为 `done`，尝试次数是 1。如果第一次查询读到 `pending`，再查一次。

## 练习并关闭

保持服务运行，重复执行登记任务 5 的命令。回复应为 `{"error":"duplicate id"}`。再次取消任务 6，应得到 `{"result":false}`。可以继续查询，确认这些请求没有改变任务状态。

```text
cel run docs/tutorial/examples/scheduler_client.cer --allow-io --json -- 4078 stop
```

终端 A 返回 `Ok` 后，`target/tutorial-state/schedule.json` 里应有任务 5 和 6。再次运行上一课的 `resume`，这两项仍保留各自的终态。

[上一课 · 让任务跨进程恢复](08-checkpoints.md) · [课程目录](README.md) · [下一课 · 给任务规则写测试](10-tests.md)
