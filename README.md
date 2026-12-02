# ucell

ucell 是一门静态类型的 Actor 编程语言（源文件扩展名 `.cer`），兼具 **Erlang 风格简洁语法 / 模块工程 / OTP 并发容错** 与 **静态类型检查 / Tier 1 内嵌 Cranelift JIT / LLVM 原生 AOT**。

对外提供统一主可执行文件 **`ucell`**（集成编译器前端、VM、Tier 1 Cranelift JIT、项目依赖管理、打包发布、签名热更新、API 文档生成与交互式 Shell）；`ucell-noded` 提供分布式节点发现，旧 `ucellc` 保留用于底层 `emit-mir` / `emit-llvm` 调试。当前工作区版本为 **1.0.0-rc.1**。[发布范围与验收](docs/release/1.0范围冻结.md)

## 核心特性

- **纯 Erlang 风格 + 静态类型**：扁平唯一模块名（`module math.` 可省略）、显式导出列表（`export [add/2, User].` / `export_all.`）、免 `import` 跨模块调用（`mod:func()`、`mod::Type`、`?mod:MACRO`）、**多子句函数头模式匹配**（配置表自动 O(1) `ConstTable` 查表 / 动态分支 O(log₂ N) 二分树）、`if` / `case` 模式匹配（支持 `A | B` 或模式与 `x @ Pat` 整值绑定）、**字节对齐二进制段语法**（`<<Magic:16/big, Len:16/big, Body:Len/binary, Rest/binary>>`、`CowBinary` 零拷贝切片与 Appendable Binary 原地追加）、**表达式级块** `( a = o + 1, a + 2 )`、3×3 跨容器推导式、区间循环 `for i in 0..n` / `0..=n`、字符串插值 `"hi ${name}"`、严格比较 `=:=` / `=/=`、系统宏 `?CASE` / `?IF`。
- **VM 默认使用 Cranelift JIT**。从首次调用起，普通函数、Actor 计算段和 Shell 提交都执行机器码。MIR 与字节码解释器供显式对照测试，`ucell build` 可生成 LLVM 原生 AOT 可执行文件；网络层支持 `std::net::tcp_write_vectored` 零拷贝向量写（`writev`/`WSASend`）。[执行器契约](docs/architecture/执行器共同约束与后端契约.md)
- **统一工程、4 种构建产物与内置测试**：支持 `ucell.config`（兼容 `rebar.config`）与 `uMakefile`（兼容 `Emakefile`），内置 `ucell get-deps`（Git / 本地路径依赖与 `ucell.lock`）、`ucell test` 并行单元测试、标准库别名去重与函数级 Tree-Shaking，以及原生 AOT、增量 `ebin/*.ucm`、单文件 `.ucp`、`escriptize` 和 Ed25519 签名热更包 `.arb`。
- **Rust NIF 原生扩展（`ucell-nif`）**：在 `ucell.config` 中声明 `{nifs, [{lib, "native/lib"}]}`，直接编译 Rust `cdylib` 并在 `.cer` 中以 `lib:func(...)` 原生调用。
- **53 个内置标准库模块（633 个导出函数，含 OTP 抽象层与 Erlang 高频模块）**：涵盖 `lists`/`maps`/`proplists`/`sets`/`ordsets`/`queue`/`filename`/`calendar`/`uri_string`/`zlib`/`zip`/`base64`/`crypto`（含 AEAD/PBKDF2）/`re`/`timer`/`rand`/`logger`/`pg`/`std_term` 以及 `std_gen_server`、`std_supervisor`、`std_application`、`std_distributed`，支持短名与 `std_*` 别名免 `import` 直调，配套 `ucell doc` 自动生成 [标准库 API 文档](docs/api/README.md)。

## 快速开始

Windows 下使用 Rust 和 MSVC 构建。直接运行 `.cer`、打包 `.ucp` 和使用 Shell 由 VM + 内嵌 Cranelift JIT 执行；生成原生可执行文件（`ucell build`）时还需要 `clang` 和平台链接器。

```powershell
cargo build --locked -p ucell -p ucell-noded
.\target\debug\ucell.exe run examples/hello-stdout/main.cer
.\target\debug\ucell.exe shell
```

### 项目工作流与 4 种编译模式

```powershell
# 1. 创建新项目 & 拉取依赖（ucell.config / uMakefile）
.\target\debug\ucell.exe new my_app
.\target\debug\ucell.exe get-deps my_app

# 2. 四种编译 / 打包模式
.\target\debug\ucell.exe build my_app                 # 方式 1：原生 AOT 可执行文件
.\target\debug\ucell.exe compile my_app               # 方式 2：VM 增量模块产物（ebin/*.ucm）
.\target\debug\ucell.exe pack my_app                  # 方式 3：跨平台单文件模块包（dist/*.ucp）
.\target\debug\ucell.exe escriptize my_app            # 方式 4：可直接运行的单文件包

# 3. 测试、运行、热更新与 API 文档生成
.\target\debug\ucell.exe test tests/stdlib            # 并行运行 .cer 单元测试（支持 --filter / --allow-io / --json）
.\target\debug\ucell.exe run-project examples/otp-demo main --json
.\target\debug\ucell.exe run dist/my_app.ucp
.\target\debug\ucell.exe upgrade my_app --key <private-key-file> --batch <batch.conf>
.\target\debug\ucell.exe doc stdlib/std --out docs/api
```

Actor 工程热发布时，在工程根目录提供与节点一致的 [metadata/spawn-entries.txt](examples/signed-hot-update/package/metadata/spawn-entries.txt)，声明源码相对路径、导出 Handler、容量和 I/O 权限。纯源码便携包不携带平台 NIF 库，含 NIF 的项目通过 `run-project` 加载本机库。

### 交互式 Shell

```text
1> n = 21;
2> if n > 0 -> n * 2; _ -> 0 end
42
3> std_math:clamp(n, 0, 10)
10
4> quit()
```

### 资源预算与 Actor 调度

VM 用**执行能量（ATP）**估算并限制单次运行的工作量。运行源码时可用 `--fuel` 设定额度（默认 10,000,000），额度不足时返回 `E_FUEL`。耗时和内存分别由 `--timeout-ms` 和 `--memory-bytes` 限制。

Actor 调度使用可续跑的时间片；时间片用完后，就绪 Actor 排回队尾轮转执行。取消和 deadline 在安全点响应。

## 仓库结构

| 目录 | 用途 |
| --- | --- |
| [src/](src/README.md) | Rust 系统实现：CLI、编译器、VM / Cranelift JIT、Actor 调度、I/O、网络、热更新与 Rust NIF |
| [stdlib/](stdlib/README.md) | 53 个内置 `.cer` 标准库模块源码（含 OTP 4 模块、Erlang 风格高频模块与 `std_term`） |
| [docs/api/](docs/api/README.md) | 由 `ucell doc` 自动生成的标准库 API 参考文档 |
| [tests/](tests/README.md) | 功能、语法、端到端回归和四语言性能对照 |
| [examples/](examples/README.md) | 可运行的 `.cer` 示例（含 `otp-demo`、`rust-nif`、HTTP/TCP、热更新与 Rust 嵌入） |
| [docs/](docs/README.md) | 语言参考、Shell 指南、系统设计、开发路线图及工程记录 |
| [include/](include/) | 对外的 C ABI 头文件 |
| [scripts/](scripts/) | 发布打包工具 |

继续阅读[语言参考](docs/language/语言参考.md)、[标准库 API 文档](docs/api/README.md)、[Shell 指南](docs/guide/Shell.md)、[测试入口](tests/README.md)或[Windows 候选包使用说明](docs/release/Windows候选包.md)。

原生 Actor 单独编译新版本时，删除状态字段可以在原位置写一个 `reserved`，后续字段保持原有 ID。新字段追加到末尾。例如，`state { reserved, touched: bool = false, enabled: bool = false }` 保留第一个槽，两个现存字段的 ID 分别为 2 和 3。
