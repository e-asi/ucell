# WouldBlock 之后 Mio 出站 TCP 写的就绪状态

有界命令队列并不能证明内核 TCP 套接字可写。此前每个新入队的 RPC 都会把 `write_ready` 置为 true，即使更早的写已收到 EWOULDBLOCK。在持续生产负载下，这可能触发反复失败的 send 系统调用并空转 CPU，直到内核发送缓冲排空。

客户端现在会在套接字报告 WouldBlock 时记录 `write_blocked`。新命令只追加到有界 FIFO；在阻塞期间它们**不**重置写就绪。真正的 Mio WRITABLE 事件会清除 `write_blocked` 并允许输出批次推进。

正常短写在可写时仍会推进，上限为每轮 256 KiB 预算。当仍有真实虚拟工作时，worker 仍以零超时轮询，防止丢失就绪。未执行编译、集成或性能测试。
