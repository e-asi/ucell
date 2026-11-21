# 进程内不可复用的 Actor ID

`Runtime::spawn` 现在通过带检查的原子 `fetch_update` 分配 `ActorId.slot`。当计数器耗尽时返回 `RuntimeError::ActorIdExhausted`，而不是让 u64 回绕，从而避免把陈旧地址误认成新 Actor。最后一个可用槽位是 `MAX-1`；`MAX` 保留为“已耗尽”的终态计数。

在当前进程内运行时里，generation 始终为 1，因为 Actor 槽位从不复用。将来做分布式 Actor 注册表时，必须引入持久的节点化身（node incarnation）与栅栏纪元（fencing epoch），且不得把这个本地槽位当成全局唯一的 Actor 身份。

已附带仅源码的回归测试；未执行 cargo 测试。
