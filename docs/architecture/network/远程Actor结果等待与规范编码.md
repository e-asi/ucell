# 远程 Actor 结果等待与规范编码

本轮继续优化[协作接收](远程Actor协作接收.md)之后的调用者通知、VM 标量校验和类型协议处理。

## 阻塞等待接口

`Pending::wait(self, timeout)` 消费一个 Pending，返回原 Completion。普通异步调度器继续使用 `poll` 与完成回调。单 peer、单个在途请求且不在流水线保护期间，阻塞调用者临时驱动同一个协议 Reactor，直接领取结果；多个请求或 peer 则使用完成对象的 Condvar 等待，由后台 I/O 发布结果。

等待上限为本地 timeout 与请求截止时间的较早者，timeout 最大 60 秒。超时或错误会销毁 Pending，沿原准确 Ref/取消对象匹配规则清理本地等待项；不重放消息，也不撤销远端已经执行的业务。返回的 Completion 继续持有原接收 credit 和字节预算，直到领取或销毁。

显式阻塞等待独占该 Pending，完成对象记下阻塞模式。发布时继续唤醒 Condvar 等待者，省去原异步回调。阻塞模式开始前已发出的回调无法收回，但“开始等待后没有额外回调”不是正确性前提。`poll` 调用者的通知规则保持。

Driver 提取为通用 `poll_until`：阻塞接收检查 inbox，等待结果检查该完成对象的发布标记。两者都在取得 Reactor 锁之后重新检查自己的谓词，避免结果已发布却再次进入长 poll；结果等待不会因为存在另一条 Incoming 而错误地结束或忙等。原所有权握手、后台接管、公平预算和关闭回执结算继续生效。

## VM 标量检查

`ValueShape::validate_value` 对精确匹配的 i64、u64、bool 逻辑值直接成功。这些固定标量布局本身总是有效，不必为了校验一个寄存器值再分配、写入、丢弃 canonical bytes。不同标量类型仍走拒绝路径，复合类型、Owned 限制、标签和 inactive padding 的原校验继续保留。

这里不改变 MIR 操作、燃料、deadline/cancel 检查、内存预算、Actor 状态提交或热更新身份校验。

## 规范编码

Schema Reader 在读取每个 Record 时记录严格递增的字段 ID。嵌套 Record 的失序会一直传播到根解码结果；重复字段仍单独拒绝。原固定长度数字、0/1 布尔、UTF-8、深度、字段数、长度/字节上限和完整输入消费检查保留。

因此每个成功解码的值已经对应唯一编码，无需再分配一份编码来验证规范性。`CELWIRE1` 和 `CELRESP1` 解码沿用这个结果，并继续检查完整头、版本、状态、相关 ID 和 SHA256 checksum；删除重复 payload 编码及请求整帧重编码时的第二次哈希。Wire bytes 和协议版本不变。

编码端先用已有的有界 `encoded_size` 计算准确容量，再分配输出，减少连续扩容；编码写入本身仍执行原限制。新增恶意样本覆盖带正确 checksum 的失序嵌套 Record，确保协议不会把合法 checksum 当成规范性证明。

## 基准和验证

原三语言矩阵仍使用原 `poll + completion_waker` 模式及原 Pending 生命周期。新 `--blocking-only` 只改变客户端等待 API，仍执行同一个动态 Counter、完整 typed 协议和结果校验，单独标为 `remote-resident-blocking`，不放入原 24 组矩阵。

`tests/performance/actor-wait-comparison.ps1` 在同一个最终无探针可执行文件上交替比较两种等待模式；`--remote-only` 排除本地 Counter 阶段，其他负载和时长相同。最终实现与测量见[结果等待、VM 和编码优化](../../工程记录/远程Actor结果等待与VM编码优化-2026-11-14.md)。

定向检查覆盖阻塞串行完成时不调用异步回调、多 Pending 回退、超时及晚回复资源回收、关闭释放等待者，以及规范性、标量类型、VM 预算/取消和 resident 多次提交。
