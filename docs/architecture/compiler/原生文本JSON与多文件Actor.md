# 原生文本/JSON 与多文件 Actor（2026-11-15）

## LLVM 同步值函数

`std::text`、`std::binary::hex_*`、`std::json` 的全部 21 个纯函数已接入 LLVM AOT。普通函数、泛型具体实例、Vec/Map/Json、Option/Result 沿用现有类型检查和 LLVM 所有权计划；`build`、`run-native` 和 `build-project` 按需链接原生值库。源码函数仍生成 LLVM 机器码，值原语在静态链接的 Rust 库内执行，不解释 MIR。

私有入口 `ucell_value_codec_v1(operation,argc,input_pointers,output_pointer)` 只接收编译器创建的、同一进程内已知类型的内存；操作号按当前 `value_builtins::NAMES` 顺序定义。它不是对任意外部指针安全的接口，编译器和库必须配套，布局/操作表改变时应更新 ABI 版本。它不作为网络协议或稳定跨 CodeImage ABI。

每个参数按精确 ValueShape 放在函数入口分配的 scratch 中，循环复用；bool 转为规范字节。输入只读，返回值独立分配。原生缓冲与 LLVM 共用 C malloc/free 及 refcount/length/capacity 三个 u64 的 24 字节头；返回值由现有 LLVM 深释放规则接管，编码失败时事务回收未发布分配。Windows 链接显式选择 MSVC DLL CRT。

实现复用已有有界 UTF-8/hex 与 JSON 原语，保持 512 KiB、32 层、65536 JSON 节点、重复键拒绝及精确数字文本语义；桥另限制输入解包总工作字节 16 MiB、65536 个递归值节点，超限视为资源失败。桥的资源/ABI 失败令原生调用失败并 trap；可恢复的错误文本/JSON 通过语言 Result 返回。原生同步程序没有因此获得受管 VM 的 fuel、超时和取消调度。

已验证 Windows x86-64/MSVC 的同步单文件/多文件真实原生执行。原生 Actor/async 帧尚有现有 heap/call 限制，未在本批开放；Linux 等平台未验收。独立 IR 的外部链接、分发库配置见[原生示例](../../../examples/native-codecs/README.md)。

## 受管多文件 Actor

`ucell run-project ROOT ENTRY --allow-io` 现可链接函数、类型与 Actor，由入口 async main 启动完整服务。Actor 和普通名义类型使用包含模块路径的独立符号，Handler ID、字段 ID、state_version 与升级声明保持。改写范围包括 Actor 参数、状态、初值、Handler/升级体、ActorRef 等类型、消息选择器以及 spawn/stop 等操作的类型实参。

Actor 源码默认导出；本模块优先，只允许直接导入访问，短名歧义要求限定。支持 `module::Actor::Handler(...)` 和 `ActorRef<module::Actor>`；不把普通局部值错误当作 Actor 类型重写。路径限制、64 模块/每文件 1 MiB、导入 DAG、重复名、保留名和类型身份检查沿用；标准纯函数不能被模块导出静默覆盖。

项目以一个受管程序和 Actor 目录运行。Actor 迁移到不同模块会改变身份。Shell 可以直接定义 Actor，也可以加载 Actor 模块。同一会话中的提交共用本地受管运行时与回复邮箱。同步原生 `build-project` 的入口是普通值函数。[Shell 接收本地 Actor 回复](../../guide/Shell.md#接收本地-actor-回复)

[五模块 JSON 服务](../../../examples/json-service-project/README.md)复用原来的协议场景，通过实际 socket 验证两 Worker、共享 Counter、跨模块函数/消息、JSON 错误恢复、精确数值回传和 DNS 客户端。后续重点仍是启动参数/配置、socket 控制权转移、操作级超时与优雅停机，不扩展专用发布包装。
