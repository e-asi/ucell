# 打包并交付服务

前几课从项目源码启动服务。现在把同一个项目编译并打包，再从包里执行登记和恢复。全程继续用 Cel 的受管运行环境。

## 生成模块和脚本包

使用第 8 课的项目副本。先确认第 10 课的练习已把到期条件恢复为 `<`，整套测试通过。[返回测试课](10-tests.md)

```text
cel check target/tutorial-state/project --json
cel compile target/tutorial-state/project --deterministic --json
cel escriptize target/tutorial-state/project --out target/tutorial-state/tutorial_scheduler.cps --json
```

`check` 检查整个项目，`compile` 将模块构建为 `.ccm`，默认产物在项目的 `cbin/` 下。编译的 `--deterministic` 会省略写入产物的构建源路径。`escriptize` 把入口和所需模块装入指定的 `.cps` 文件，报告应包含 `"entry":"main"` 和 `"executable":true`。不同平台还可能生成配套启动器。

## 用包重做恢复实验

```text
cel run target/tutorial-state/tutorial_scheduler.cps --allow-io --io-root target/tutorial-state --json -- seed packaged.json
cel run target/tutorial-state/tutorial_scheduler.cps --allow-io --io-root target/tutorial-state --json -- resume packaged.json
```

两条命令仅使用 `packaged.json`。第二条命令的任务状态应依次为 `done`、`done`、`failed`、`cancelled`。尝试次数仍为 1、2、2、0。要在另一台机器复现，把 `.cps` 文件和可保留的快照分别复制过去，用兼容版本的 `cel` 运行并指向目标机上可写的 I/O 目录。

## 练习

把第 9 课服务端命令的 `run-project ... main` 换成 `run target/tutorial-state/tutorial_scheduler.cps`，参数改为 `serve packaged.json 4078`，保留原来的 I/O 和超时选项。用原来的 Cel 客户端发送 `status` 和 `stop`。查询应返回包创建的四项任务，停机后再次从包恢复，终态和尝试次数应保持一致。

## 回顾这个项目

从 Shell 的 `now_ms >= due_ms` 到最后的脚本包，核心规则由 `jobs` 负责，`Scheduler` 持有可变任务状态，`Clock` 提供周期检查。快照和 TCP 各自负责边界上的数据转换。你现在可以在没有网络的情况下验证大部分任务规则，也可以从另一个进程查询同一服务的实时状态。

- 阅读其他语言构造和语义规则。[语言参考](../language/README.md)
- 用标准库扩展任务内容和 I/O。[标准库 API](../api/README.md)
- 了解节点通信、监督组和服务组织方式。[Actor 与服务开发](../services/README.md)
- 了解 AOT、签名包和热更新的适用场景。[构建与部署](../deployment/README.md)
- 追踪一次消息如何经过编译、调度、挂起和恢复。[系统设计与实现](../architecture/README.md)

[上一课 · 给任务规则写测试](10-tests.md) · [课程目录](README.md)
