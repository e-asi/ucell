# 同套接字的 Actor 通信请求/回复

`ActorWireServer::bind_routed` 把 `RoutedWire` 消息转发给业务 Actor。每条消息包含校验过的规范请求，以及一个 `WireReplyPort`——它绑定到确切的来源 Mio TCP 连接、Actor 类型、schema 版本与 `request_id`。

    let _ = request.reply(ReplyStatus::Ok, Value::U64(123));

回复被编码为独立的 `UCELRPLY` 响应帧，并排在**同一个**套接字上。无需应用层维护全局连接表、裸 fd 或每请求线程。`request_id` 为零时无法回复。状态与结果都是自有值。

当下游 Actor 邮箱已满时，入口会解包被拒绝的 `RoutedWire`，重新把原始 `WireEnvelope` 入队，既不产生重复消息，也不额外授予读配额。发送回执只表示内核接受了套接字字节，不表示对端已处理，也不代表崩溃持久的投递。

仅源码实现；未执行编译或套接字测试。
