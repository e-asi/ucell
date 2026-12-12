# Cel 趣学指南

**现在提交任务，延迟 250 毫秒，它什么时候到期？** 从 Shell 里的一个算式出发，你会写出一个能登记任务、到期自动执行、取消、重试和保存状态的 Cel 服务。最后用 TCP 客户端操作它，跑完测试并打包。

## 开始前

准备好 `cel` 命令，用 `cel --version` 确认可用。从源码构建工具见[快速开始](../guide/README.md#从源码构建工具)。如果刚在 Windows 上构建，还没把工具放进 PATH，可将本课程里的 `cel` 换成 `.\target\debug\cel.exe`。

在仓库根目录运行课程命令。也可以下载每课链接的源码和输入文件，在本地目录运行，并把命令里的文件路径改成下载位置。第 8 课起使用同一个多文件项目，先按[项目文件清单](08-checkpoints.md#项目文件)准备源文件。

## 课程目录

| 课程 | 学完后能做什么 | 示例 |
| --- | --- | --- |
| [01 · 用 Shell 算出到期时间](01-shell.md) | 保存毫秒数，计算到期时刻，判断一项任务是否到期。 | [Shell 输入](examples/deadline.txt) |
| [02 · 写第一个 .cer 程序](02-first-program.md) | 声明带类型的函数，用 `main()` 运行同一套到期规则。 | [deadline.cer](examples/deadline.cer) |
| [03 · 找出任务列表中已到期的项](03-task-list.md) | 用结构体表示任务，用向量和循环筛选到期任务。 | [task_list.cer](examples/task_list.cer) |
| [04 · 让第一个 Actor 管理任务](04-first-actor.md) | 通过消息登记任务，在常驻会话中查询同一实例的状态。 | [task_scheduler.cer](examples/task_scheduler.cer) · [请求输入](examples/scheduler_requests.txt) |
| [05 · 让任务自己到点](05-timers.md) | 用 `send_after` 安排消息，用定时器编号取消投递。 | [alarm.cer](examples/alarm.cer) |
| [06 · 处理失败和重试](06-outcomes.md) | 用 `Result` 表达失败，用模式匹配决定下一步。 | [task_outcome.cer](examples/task_outcome.cer) |
| [07 · 换掉退出的 Worker](07-supervision.md) | 用监督和退出监视替换失败的 Actor。 | [supervised_worker.cer](examples/supervised_worker.cer) |
| [08 · 让任务跨进程恢复](08-checkpoints.md) | 拆分模块，保存任务快照，从新进程恢复并继续执行。 | [项目文件清单](08-checkpoints.md#项目文件) |
| [09 · 从另一个终端操作任务](09-network-service.md) | 通过 TCP 登记、查询、取消任务并关闭服务。 | [protocol.cer](examples/scheduler-project/src/protocol.cer) · [scheduler_client.cer](examples/scheduler_client.cer) |
| [10 · 给任务规则写测试](10-tests.md) | 用固定时刻覆盖到期、重试、取消和快照版本。 | [scheduler_test.cer](examples/scheduler-project/tests/scheduler_test.cer) |
| [11 · 打包并交付服务](11-package.md) | 构建模块和脚本包，从包启动原项目。 | [cel.config](examples/scheduler-project/cel.config) |

第 1 至 4 课用手动给定的毫秒数复现到期边界。第 5 课接入运行时定时器，之后会在真实时钟和固定时间输入之间切换，分别用来运行服务和测试任务规则。

[开始第一课](01-shell.md)
