# 版本化 Actor Wire 消息的增量 TCP 分帧

`ucell-net::wire_frames` 在已定义的 `ucell-wire` v1 规范信封外面，加了一层
无歧义的 4 字节小端负载长度前缀。前缀本身不包含自己的 4 个字节；其负载长度
不得超过 `ucell_wire::MAX_FRAME`（1 MiB）。内层信封已经编码了稳定的 Actor 类型、
消息 handler ID、schema 版本、请求关联 ID 以及一份 SHA256 完整性校验和。

`WireDecoder` 接受任意切分的 TCP 字节块，最多只保留一个不完整帧。它同时处理
TCP 分片（fragmentation）与合并（coalescing），按序产出完整的规范 `WireEnvelope`
对象，并拒绝零长度、超长或校验和非法的帧。任何解析错误都会**毒化**解码器并要求
拆链 —— 它不会静默跳过任意字节、然后在不可信的位置上继续解析。

校验和**不是**身份认证。真正的跨节点传输仍然需要经过认证的 TLS/QUIC、
对端身份、重放防护以及 Actor 归属/epoch fencing。

这些编解码器目前是**仅源码**状态，尚未构建、也尚未测试。
