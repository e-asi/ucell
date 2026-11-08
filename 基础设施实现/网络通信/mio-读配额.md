# 连接级显式读配额

`TcpReadReactor` 现在提供一个可选择启用的 `bind_credit_controlled` 构造函数。每次成功投递 Accepted 或 Data 事件，都会暂停该套接字，直到消费 Actor 调用 `ReadHandle::resume(connection)`。

这为昂贵的解析、数据库查询与版本化访客处理器提供了流控边界。它防止反应器在 Actor 尚未处理前一个事件时，为同一连接产生多个未完成的读事件。

默认 bind 模式继续使用自动的邮箱容量背压。`ReadHandle::pause` 在两种模式下都可用。Resume 是有界的非阻塞命令，因此调用方必须以有界的调度器/定时器策略处理 Full。

`WireDecoder::feed` 现在还会把每次 API 调用限制在 64 KiB，与反应器的最大分块尺寸一致。即使调用方提供异常大的输入，这也约束了输出与分配工作。

未执行编译或运行时检查。
