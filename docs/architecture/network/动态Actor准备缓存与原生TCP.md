# 动态 Actor 准备缓存与原生 TCP

2026-11-13 增量。节点默认数据面改为 `ucell-actor-tcp-v6`，握手为 `UCELPHL3`。本机定向性能结果见[优化记录](../../工程记录/动态Actor与原生TCP优化-2026-11-13.md)。旧 v5 的逐帧 HMAC 描述以本增量为准。

## 动态调用

此前每条消息创建 Owned async Frame 时，都会验证完整 OwnedProgram、验证入口 Plan、克隆 MIR 函数、创建闭包调用表，再验证所有函数。相同不可变代码在每次调用中重复执行了准备工作。

现在 `async_actor::Plan::compile_external` 为每个 handler 建立 `owned_async::Executable`。它在发布前验证完整程序和各段的闭包函数环境，保存不可变 Arc 函数及调用表；每个新 Frame 只创建本次调用的寄存器、参数快照和执行状态。Executable 字段私有，只有验证构造器能创建它。低层 `Frame::new/with_program` 保留原来的验证入口。

每次调用继续检查参数形状、代码镜像、fuel、内存、输出、深度、取消及截止时间。await 的父帧、票据和恢复位置仍绑定本次调用及其 CodeImage；热更新创建新的 Plan/Executable，保留状态迁移及旧帧代码 pin 规则。寄存器内存成本复用 Machine 写入时维护的账本，操作数遍历使用迭代器，减少每条指令的临时分配。charge 在每条指令执行前检查取消/截止，parked Frame 由 poll 检查。

阻塞式 resident Session 的调用者先执行最多 64 个指令边界的首个切片，仅在目标 Actor 空闲、没有排队的调度 token、没有挂起等待时启用。入队和执行在同一 Actor 锁内取得独占权，避免两个 runner 同时运行；任务超出切片时交回调度器，await 继续注册原有等待/唤醒。不会将 Handler 放进 socket Reactor 中执行，也不会针对加一业务生成特例。普通非阻塞 ScheduledActor API 保持排队调度；阻塞嵌入另有显式 inline API。

`actor-profile` 是显式构建特性，默认关闭。开启后记录准备、运行、提交等聚合时间；关闭时 Span 是内联空操作，无计时与统计原子写入。分段时间有包含关系，不能将所有列直接相加，也不能用开启计时的吞吐替代正式结果。

## 握手认证

Cookie 只在建立连接时使用：

1. 发起方发送带 Cookie HMAC 的身份与 nonce，尚不知道对端 nonce 的位置填零。
2. 接收方检查身份、Cookie、版本与配置，返回绑定发起方 nonce 的自己的 hello。
3. 发起方验证后，以独立确认域 `ucell-hello-confirm-v3` 对双方身份、实例代际、nonce 签名确认。接收方验证确认后才发布连接。

第三步避免只重放录制的发起方 hello 就被接收方当作已认证连接。确认仍使用同一个绝对握手期限，错误 Cookie、错误确认或缺失确认会终止连接。nonce 的用途是当前实例内唯一；实例更替必须更新 incarnation。

业务流为明文 TCP，不再对每条 Actor 消息计算 HMAC 或 SHA-256。Cookie 表示握手时对方证明持有共享秘密，不表示后续明文具有加密或逐条防篡改能力。`LocalDev` 仍仅允许回环地址，不报告 Cookie 认证。

## 原生 Actor 帧

线上格式为 `length(4) + session envelope(44) + UCELACT6 Actor packet`。session envelope 的 profile 为 1，包含双方 nonce 与实例代际；Actor packet 包含消息种类、完整 Ref、类型/版本/目录、handler、目标 Actor 地址、期限和 payload。移除了之前重复的 `UCELLNET Message` 头（含 32 字节 tag，共 140 字节），连同其重复编码与逐帧认证一起退出 Actor 热路径。

消息、回执、lookup、心跳、credit、monitor/link、签名创建、停止和进程组控制继续走这个 TCP 会话。按 Ref 收取 reply 是 Actor 请求模式；没有 HTTP/gRPC 等外部 RPC 框架。Rust 提供 `actor_tcp`、`actor_node` 名称，历史 `rpc`、`rpc_node` 名称保留为兼容入口，源码 `remote_request` 等接口继续可用。

共享 Reactor 可按 peer 固定分片，维持顺序、部分写入回执、绝对期限和内存预算；原生接收缓冲区直接转为业务 payload，不再分配第二份 body。双向 credit 仍按 Actor packet 字节和接收 custody 归还。旧连接的 Ref、绑定、额度及消息不能借用新连接，也不自动重放业务。

通用 Message 编解码 API 仍保留 checksum/MAC 选项，供独立调用者使用；它不在当前节点 Actor 数据面中。泛用帧和 Actor 帧 profile 混用会被拒绝。握手 v3 不兼容旧握手，节点两端必须同时更新，不自动退回逐帧认证的 v5。

## 验证与边界

本轮只执行变更相关的库级检查、CLI 静态检查和指定性能基准，不跑全量测试。覆盖缓存与直接执行结果/预算一致、参数/预算/取消/截止、await 恢复、热更新、错误 Cookie/确认、原生帧长度、接收缓冲区复用、部分批次、credit/reconnect/monitor/link 与签名创建。

性能记录区分 CER 动态服务和不运行 CER 的网络 echo，也区分三方协议、进程拓扑与 API 保障。跨机、Linux、长期运行与全部 1.0 验收继续后置。
