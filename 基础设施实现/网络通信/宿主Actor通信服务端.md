# Host 集成的 Actor Wire TCP 服务

`ucell-net::wire_service::ActorWireServer` 是给这批非阻塞网络组件提供的
具体编排层：

- 一个 Mio TCP accept/read 反应器，带每连接显式 credit。
- 一个有界的读事件 Actor 邮箱。
- 每连接一个增量式规范 `WireDecoder` 和一个有限 FIFO。
- 直接路由到普通 `ActorRef<WireEnvelope>`，或到可热升级的
  `VersionedActorRef` + `WireRegistry`。
- 一个基于 Condvar 的共享 `WireRetryDriver`，服务**所有**套接字。

构造时使用一个**暂停启动**的监听器。Host 先安装路由 Actor、创建 `WireIngress`
与重试驱动、发布它们的共享控制状态，然后才向反应器发送 `StartAccepting`。
这样就避免了在路由还不存在时收到 `Accepted` 事件。

Actor 回调**从不**使用阻塞式 mpsc recv。被背压的消息留在有界队列里；
重试驱动负责重试邮箱准入和延迟的套接字控制命令。该服务暴露连接数、
重试计数与最近一次错误，供诊断使用。

API 示例：

    let server = ActorWireServer::bind_versioned(
        &runtime, "127.0.0.1:9000", actor, wire_registry,
        InboundLimits::default())?;

Host 必须持有 runtime 的生命周期，并从外部控制线程调用 shutdown。
底层传输仍然是明文 TCP，没有对端认证、没有分布式 owner fencing，
也没有生产级 Windows IOCP overlapped I/O。**未编译、未测试。**
