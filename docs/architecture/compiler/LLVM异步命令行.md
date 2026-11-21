# 直接类型化异步 LLVM 发射器——仅源码集成

在最终验证门禁处运行：

    cargo run -p ucellc -- emit-async-llvm examples/continuations/native-scalar-llvm.cer Work target/llvm-work.ll

CLI 会生成一个独立的 LLVM **执行核心**，以及配套的 `target/llvm-work.async-meta.txt` 类型化效果表（序号、参数类型与恢复槽位）。在原生 `GuestAsyncV1` 桥接被链接并验证之前，它有意**不**宣称产出可签名、可热重载的访客 DLL/SO。

LLVM 核心使用定长的标量槽位数组与效果数组。边界校验、规范序列化帧转换、Actor 身份、关联关系、CodeImage 驻留与外部效果派发，均由宿主负责。编译器对不受支持的语义直接报错，而不是退回不安全的整数重解释。

按指示未执行编译或测试。
