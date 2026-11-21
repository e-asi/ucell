# 通信入口的自动有界重试驱动

`WireRetryDriver` 是一个共享 worker，服务某个 `WireIngress` 拥有的所有连接。它使用 Condvar 通知位加可配置的重试间隔，绝不为每套接字或每个通信包开新线程/定时器。

在收到 ReadEvent 之后、或下游 Actor 消费消息之后，调用 `driver.handle().notify()`（非阻塞的合并通知）。若 `WireIngress::needs_retry()` 为假，worker 会无限期睡眠。若为真，worker 会在入口互斥锁下周期性调用 `retry_all()`，恢复下游 FIFO 投递、被拒绝的 Resume 配额与延迟的 Close 命令。重试失败会被计数，并通过 `stats()` 与 `last_error()` 记录以供诊断。

该驱动不做阻塞式邮箱发送，也绝不分配无界工作队列。它不保证下游 Actor 最终会排空；内存与连接上限仍然生效。

关机时 join 这个唯一的重试线程，且应面向宿主或外部控制线程，而不是 Actor worker。这仅是源码，尚未编译或测试。
