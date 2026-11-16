# Owned Actor 值边界

`contract.cer` 展示 String、Vec、Map、Binary、用户 struct/enum，以及递归 Option/Result 在 Actor 消息、状态和回复中的类型契约。`handlers.cer` 是同目录的实际 Handler 行为示例。当前 Owned 执行走 VM Actor profile，原 native guest ABI 不接收堆指针。

Owned 字段使用 `ucellc_mir::value_wire` 的 `UCELVAL1` carrier。其类型目录包含完整逻辑类型、名义名称、字段和变体顺序，不包含 native 指针、偏移、padding、size 或 alignment。scalar 以及无 Owned 的 inline 值继续使用既有 carrier，旧 inline codec 不变。

编码和解码限制为：完整 carrier 8 MiB、类型目录 64 KiB、值节点 65,536、深度 32；类型本身还必须满足现有语言布局与容器限制。解码拒绝错误目录、非法 tag/bool/UTF-8、重复 Map key、错误字段/数组数目、截断和尾随数据。String 保留全部 UTF-8 字节及 NUL，Binary 按字节保存。Map 保留插入顺序；字面量重复 key 先按后写覆盖求成一个值，wire 上重复 key 则拒绝。

Vec 只传元素，保留容量不会跨消息、状态或回复边界传输；解码容量等于长度。因此接收侧不能依赖发送侧的 `vec_capacity`。进程内 checkpoint 如需保存执行状态的容量观察值，应使用单独校验的容量元数据。

状态常量只执行白名单：literal、record/enum 和 Option/Result 构造、空 `vec_new`/`map_new`/`binary_new`、字面量 `vec_with_capacity`、Copy 数组字面量 `vec_from`，以及字面量数组的受检 Slice。不执行任意函数、Handler、推导式或副作用。Actor 默认状态和类型目录另受 schema 总字节上限限制。

本批提供源码，未运行测试、native 程序或服务。跨 CodeImage 的兼容性仍由稳定字段/消息 ID、版本化契约及受信目录决定；字节完整性和精确类型身份不等于网络认证。
