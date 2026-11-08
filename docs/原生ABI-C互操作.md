# 原生访客的 C/C++ 互操作契约

仓库现在包含 `include/ucell_guest_abi.h`，这是一个暂行 C11/C++ 头文件，与当前的 Rust `ucell-abi` crate 保持一致。

它定义了：

- 同步 `GuestV1`（1.1）表，以 `ucell_guest_v1` 导出；
- 可选的异步 `GuestAsyncV1`（1.0）表，单独以 `ucell_guest_async_v1` 导出；
- 定宽的 `ActorHandle`、字节区间、可变输出缓冲、异步事件与结果；
- 状态码、步骤标签与不展开栈的 C 函数指针；
- 编译期的 C/C++ 布局断言，含 64 位偏移与大小。

该 C 头文件尚未在 MSVC、GCC、Clang 或 C++ ABI 配置下编译过，因此不得宣称已冻结。C/C++ 原生访客**必须**遵守：不保留指针的保证、不可变输入帧、纯输出缓冲重试语义，以及 CodeImage 生命周期契约。

原生装载器仍然信任完整的签名 DLL/SO 依赖闭包，而不仅仅是存在一张合法的 C 表。最终的 ABI 门禁需要跨平台二进制/布局向量以及 ASAN/TSAN/UBSAN 测试。
