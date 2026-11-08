# 原生访客 C ABI v1.1（暂行）

该 ABI 描述符在此前实验性的 v1.0 表基础上增加了两个定宽 64 位的状态类型身份半部；ABI 次版本号现为 1。宿主装载器会拒绝其他次版本，而不会越过其保证的原生表分配范围去读字段。这是一次破坏性的实验性 ABI 变更，不作为稳定的通信标准对外宣称。

GuestV1 包含：

- magic `[u8;8]`、`abi_major u32 = 1`、`abi_minor u32 = 1`
- `state_schema u32`、`reserved u32 = 0`
- `state_type_lo u64`、`state_type_hi u64`
- context 指针、handle 函数、migrate 函数

实际的 `state_type` 是由 lo 与 hi 重建的 u128。它**必须**与传给 `ReleaseManager` 的可信 schema 匹配；仅版本相同并不充分，因为不同的 Actor 类型可能都处于 schema 版本 2。

所有指针与长度字段都是进程内 C ABI；原生库在调用返回后绝不可保留宿主的输出指针。访客必须捕获 panic 展开，且绝不可跨 extern C 抛出。

仍然缺失：稳定的跨编译器 ABI 一致性向量、对恶意原生依赖的加固、显式的回调/drop glue 注册，以及正式版本化的 C 头文件。v1.1 标签是暂行的，不证明生产兼容性或安全性。
