# 被丢弃的异步通信 RPC 回执的 RAII 释放

调用方可以发起一个 `WireClient` RPC，然后在不调用 wait/cancel 的情况下放弃其 `CallReceipt`。此前其关联表槽位会一直被占用到完整截止时间，在大量被放弃请求下可能耗尽 `max_pending_calls`。

`CallReceipt` 现在持有其所属 `CallBook` 状态的**弱**引用。`Drop` 会原子移除仍待处理的请求并释放槽位，但不复用单调分配的 ID。待处理发送者的 Drop 与任何 I/O 唤醒回调都在 `CallBook` 互斥锁**之外**发生。已完成或已过期的请求不会被移除第二次。

`WireClient` 安装一个弱 `Shared` 钩子，用于推进 `prune_epoch` 并唤醒单一 Mio worker。该 worker 可以在任意 FIFO 位置丢弃完全未发送的已放弃请求，同时为 TCP 分帧安全而完成部分已写的帧。不引入强引用环或每请求 OS 线程。

可选的短调用方侧等待超时现在也会在返回时放弃其回执，但不暗示远端执行一定已被取消。仅源码，未编译/测试。
