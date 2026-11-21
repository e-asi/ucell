# 感知 Cargo 目标的 LLVM 访客 DLL/SO 链接

生成的 LLVM 访客 `build.rs` 现在读取 Cargo 的 `TARGET`，并把该目标三元组传给 clang，而不再假定使用构建机默认目标。Windows 目标使用 COFF 的 `.obj` 扩展名，非 Windows 目标使用 `.o`，并通过 `rustc-link-arg-cdylib` 把机器码目标文件只链接进目标 Rust cdylib。

设置 `UCELL_CLANG` 可指定显式的 clang 可执行文件，以便工具链可复现。实际的 clang 二进制/版本、目标可用性、C 运行时、链接器以及签名原生依赖闭包，仍须由最终的构建与测试工具链策略负责。

这是源码级的多目标支持。Windows GNU/MSVC 与 Linux 的原生访客加载/一致性检查尚未执行。
