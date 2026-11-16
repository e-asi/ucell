# 文本与 JSON 的 LLVM 原生执行

在仓库根目录构建工具后运行：

```powershell
cargo build -p ucellc -p ucell --locked --offline
target/debug/ucellc.exe build examples/native-codecs/main.cer target/native-codecs.exe
target/native-codecs.exe
target/debug/ucellc.exe build-project examples/native-codecs/project app target/native-json-project.exe
target/native-json-project.exe
```

`main.cer` 覆盖全部 21 个 UTF-8、hex 和 JSON 接口，含错误输入、精确大数、容器、借用实参、函数返回和循环。`project` 演示导入函数返回 Json，main 返回 `Result<Json,String>`。

有限功能检查（实际生成并执行原生文件，另与受管执行核对输出）：

```powershell
node examples/native-codecs/smoke.cjs target/native-codecs-check
```

编译器按需构建并静态链接 `ucell-value-runtime`，不需要启动 VM。开发仓库需 Cargo 和 clang；分发编译器时可用 `UCELL_VALUE_RUNTIME_LIBRARY` 指向同版本静态库。单独 `emit-llvm` 只产生 IR，外部链接需同时提供该库及 Rust 系统库。Windows 使用匹配的 MSVC DLL CRT。

当前验证平台为 Windows x86-64/MSVC。支持同步函数的原生编译；原生 Actor/async 帧、Linux 和跨机器验收另行推进。ABI 为同一编译器/运行时版本的私有布局，不能当成稳定 FFI 或远程值编码。
