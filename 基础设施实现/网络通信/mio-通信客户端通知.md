# 统一的有界客户端发送：RPC 调用与单向 Actor 事件

`ClientHandle::notify(WireEnvelope)` 现在以 `request_id=0` 发送一条 Actor 消息。它不分配 `WireCallBook` 条目，不期待任何 `UCELRPLY`，也不会意外把调用方原有的非零请求 ID 复用为关联 ID。

`notify` 与 `call` 现在共用同一条 `enqueue()` 路径，该路径强制最大编码请求尺寸、总未完成写内存预算、有界命令通道准入、worker 唤醒，以及拒绝时的精确预算退还。`call` 还会额外分配一个持续递增的请求 ID、检查期望的 Actor/schema，并持有一个完成回执。入队失败会立即取消其待处理调用。

出站连接逻辑现在把 `take_error()` 自身的错误也视为终态，而不是丢弃它们。单向通知仍是至多一次的传输准入，**不是**持久或有保证的投递。

未运行编译/测试。
