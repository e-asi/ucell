# TCP 同会话请求/回复与即发即忘回归

针对 `ActorWireServer::bind_routed` 的两个仅源码集成测试：

1. 一个真实的本地客户端发送带非零 `request_id` 的规范 ucell-wire 请求。`RoutedWire` 业务 Actor 使用其回复能力，在同一套接字上发送规范的 `UCELRPLY` 帧。客户端读取分帧回复，并校验 Actor 类型 ID、schema 版本、请求 ID、状态与结果 Value。
2. 请求 ID 零保留给即发即忘消息。允许 Actor 处理该请求，但尝试回复会返回 `ReplyError::Uncorrelated`，并且不会入队任何套接字写入。

这些回归不构成精确一次投递、认证或吞吐的证据。它们尚未编译/运行。
