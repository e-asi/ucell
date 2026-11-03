# ucell 递归 Actor 同步原生 Handler（实验性 SRC 实现）

新增 `ucellc-actor::nested_guest_llvm`，在原有 `nested_contract` 类型目录基础上，第一次把 `.cer Actor` 的受限 Handler 本体接入递归 Typed MIR / LLVM 并生成一个 **GuestV1 + 原生机器码** 的 cdylib 工程。

## 使用方式

```text
ucellc actor-nested-llvm-generate examples/actor/recursive-native-readonly.cer Inbox 1 ./out
ucellc actor-nested-llvm-build examples/actor/recursive-native-readonly.cer Inbox 1 ./out-build
```

两个命令都需要全新、尚不存在的输出目录；后者会额外调用本机 cargo/clang **进行构建**，本次提交尚未执行。生成目录包含：

| 文件 | 用途 |
|---|---|
| `Cargo.toml`、`build.rs`、`src/lib.rs` | 同一 GuestV1 原生库的 Rust ABI 桥 |
| `actor.ll` | 递归 Typed MIR 编出的 LLVM Handler + C 缓冲指针桥接 |
| `initial-state.bin` | 已经验证递归字段的规范初始 Actor 状态 |
| `message-catalog.bin` | 原有 UCELWIRE Handler Catalog |
| `actor-type-directory.bin` | 递归 state / 请求参数 / 返回值的精确类型身份 |
| `actor-type-directory.sha256` | 仅供完整性对照的摘要（不是签名） |
| `state-schema.txt` | 编译器声明的类型身份、状态版本及 profile |

## 具体实现和边界

1. 源码 `state.field` 会改写为明确的、不可变的、严格类型化函数参数；不会将动态的 Actor 状态指针交给原生 Handler。
2. 现有 `ucellc_mir::nested::lower` / `nested_llvm::emit_library_ir` 生成同步函数；新增 library 模式**没有**普通命令行程序的 `main()` 包装。
3. 每个 Handler 暴露一个 C ABI `i32 invoke(const u8* field0,...,const u8* argN,u8* output)`。所有输入都来自 GuestV1 已校验的精确类型值；`i64/u64` 按 8 字节 little-endian 逐字节组装，布尔字节仅接受 0/1，`Option/Result` 内部按规范化定长数组传入原生 LLVM。**不直接跨 Rust/C ABI 传递 LLVM 聚合值。**
4. GuestV1 收到消息后，调用状态 Schema 物化+完整递归校验，再逐项按 Handler 声明验证消息类型；Handler 返回值以完整 `ValueShape` 解码并重新包成 schema Value。无效载荷、错误类型或错误状态不提交为成功响应。状态保持只读并原样返回。
5. 与旧 GuestV1 保持相同的 span/buffer overlap 校验、输出容量协商与异常边界，迁移入口追加类型化状态检查；不以裸 `Kind::Bytes` 判断递归类型兼容。
6. 对本地 LLVM 参数数量设置硬限制：64 个状态字段、128 个 Handler、单个 Handler 输入总数 128；递归值最大 256 字节。后续要设计更高效的原生 Actor 调用约定，不应扩展为几千个 C 参数。

### 暂未开放的能力

- 原生 Handler **写入** `state.field`：当前编译器明确报错。未来必须让多个新状态值与返回值共享事务性多输出、异常回滚和消息提交协议；直接忽略写入是不允许的。
- Actor Handler 算术、原生 `while`、潜在递归 helper 调用：在引入可恢复错误返回、调度预算检查/安全点之前，这些行为可能导致进程级 LLVM trap 或让一个 Actor 长时间占用调度线程，**因此现在拒绝**。一般同步函数的递归数值/循环后端不受影响。
- `async/await`、Actor spawn 初始化参数、用户自定义升级块、跨 CodeImage ABI、原生 DLL/SO 卸载/长调用隔离和分布式事件。
- **签名 ARB**：本命令生成的目录只是未签名的原生工程；目前 `actor-arb-sign` 的既有 sync/hybrid/async profile 不能为此新 profile 签名，必须增加打包器对递归类型目录的强制签名及装载端检查才能提供可信热更新。

### 设计取舍

现有 `ucell-schema` 表示和 `ucell-wire` 协议不需要直接扩展为新的通用 ADT tag；递归类型通过精确描述符绑定 Bytes，在每个状态与消息边界校验。编译器内部仍使用递归 LLVM 数组 SSA，不允许将这些数组视为稳定的跨 DLL、跨版本或跨平台 ABI。

**验收状态：SRC only。** 已新增源码和回归测试用例，但没有运行 cargo check / tests / LLVM verifier / clang / 原生 GuestV1 调用，也没有 Linux/Windows 真机测量。编译通过、运行正确、热更新安全仍需后期验收。
