# ucell 递归 Actor 同步原生 Handler（实验性 SRC 实现）

新增 `ucellc-actor::nested_guest_llvm`，在原有 `nested_contract` 类型目录基础上，第一次把 `.cer Actor` 的受限 Handler 本体接入递归 Typed MIR / LLVM 并生成一个 **GuestV1 + 原生机器码** 的 cdylib 工程。

## 使用方式

```text
ucellc actor-nested-llvm-generate examples/actor/recursive-native-readonly.cer Inbox 1 ./out
ucellc actor-nested-llvm-build examples/actor/recursive-native-transaction.cer Inbox 1 ./out-build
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

1. 源码 `state.field` 读取和 `state.field = value` 写入都会改写为明确的、严格类型化的 SSA 参数及局部版本；不会将 Host 持有的 Actor 状态指针交给原生 Handler。复合数值赋值 `+=` 等仍拒绝。
2. `ucellc_mir::nested::lower_with_captures` 在每个返回路径采集全部 Actor 状态字段的最新 SSA 寄存器；`nested_llvm::emit_library_ir_captured` 从**单次 Handler 执行**构造私有的 `{reply?, state1, state2, ...}` LLVM 多值返回。普通 `lower`/`emit_library_ir` 保持原有无捕获库 ABI。整个 library 模式**没有**普通命令行程序的 `main()` 包装。
3. 每个 Handler 暴露一个 C ABI `i32 invoke(const u8* field0,...,const u8* argN,u8* state_out0,...,u8* reply_out)`。所有输入都来自 GuestV1 已校验的精确类型值；`i64/u64` 按 8 字节 little-endian 逐字节组装，布尔字节仅接受 0/1，`Option/Result` 内部按规范化定长数组传入原生 LLVM。**不直接跨 Rust/C ABI 传递 LLVM 聚合值。**
4. GuestV1 收到消息后，先按状态 Schema 与 Handler 类型契约验证所有输入。LLVM 只写入**Guest 私有的暂存字节缓冲区**；Guest 再解码、验证并重新编码全部新状态字段和回复。所有字段成功后才形成新 `Value::Record`，并重新执行完整 Schema/递归类型校验，最后交由 GuestV1 原有的容量/缓冲区检查一起输出。异常中途不会直接改写 Host 旧状态。这属于单 Actor 的局部值提交，不是跨 Actor 分布式事务或外部副作用回滚。
5. 与旧 GuestV1 保持相同的 span/buffer overlap 校验、输出容量协商与异常边界，迁移入口追加类型化状态检查；不以裸 `Kind::Bytes` 判断递归类型兼容。
6. 对本地 LLVM 参数数量设置硬限制：64 个状态字段、128 个 Handler、单个 Handler 输入总数 128；递归值最大 256 字节。后续要设计更高效的原生 Actor 调用约定，不应扩展为几千个 C 参数。

### 暂未开放的能力

- 已支持类型化简单赋值 `state.field = value`，并将新状态和回复作为一个私有多输出结果暂存、验证后交给 GuestV1 输出。**尚未实现 Host 中的持久化提交/完整回滚、复杂副作用恢复或分布式状态事务**；对 `+=` 等复合状态更新仍明确拒绝。
- **已新增受检整数运算及有预算的原生 `while`**：Actor 私有 LLVM 返回结构以 `i1` 成功状态开头，overflow、除零、`i64::MIN/-1`、非法嵌套标签、非穷尽陷阱及预算耗尽统一转为失败返回，避免 `llvm.trap()` 终止 Actor Host。C 指针桥检查状态码后，才把回复和全部新状态值写入暂存缓冲区；Guest 对失败不发布状态。这是一种可恢复失败，不是捕捉任意 CPU 崩溃或外部副作用。
- **执行预算不是完整抢占式调度**：Guest 为每次 Handler 调用创建独立的 `u64` 预算（当前固定 16,384 单位）；LLVM 在*每个 MIR 基本块*的 Phi 后、普通指令前消耗一单位，循环回边再次经过入口也会消耗预算。耗尽后以失败状态结束整个调用，**当前不能暂停/恢复续体，也不能保证每单位墙钟时间相同**。极大基本块受静态 LLVM 指令/字节大小上限约束。后续仍需可恢复 `yield`、公平队列和线程取消机制。
- 任意外部 helper 调用、`async/await`、外部 I/O 副作用和跨 CodeImage 动态符号调用仍拒绝，直到有严格的安全点/取消/版本 pin 规则。
- `async/await`、Actor spawn 初始化参数、用户自定义升级块、跨 CodeImage ABI、原生 DLL/SO 卸载/长调用隔离和分布式事件。
- **签名 ARB**：本命令生成的目录只是未签名的原生工程；目前 `actor-arb-sign` 的既有 sync/hybrid/async profile 不能为此新 profile 签名，必须增加打包器对递归类型目录的强制签名及装载端检查才能提供可信热更新。

### 本轮扩展的 `.cer` 示例

`examples/actor/recursive-native-transaction.cer` 展示 `Save`（条件分支中状态和回复分流）、`Clear`（清空嵌套状态）和 `Toggle`（`void` 返回但状态改变）。一次原生执行只产生一个多值结果，避免多次执行 Handler 造成重复工作或副作用。

### 本轮受检运算和执行预算

```text
ucellc actor-nested-llvm-generate examples/actor/recursive-native-budgeted.cer Counter 1 ./out
```

`examples/actor/recursive-native-budgeted.cer` 展示 `state.step+=1`、条件短路/循环回边、`state.latest=Some(Ok(...))`、`break/continue`，以及 `Divide` 的除零可恢复失败。失败时 LLVM 原生函数返回 `{ i1=false, ... }`，C 桥返回内部非零状态，GuestV1 返回失败且保留传入的旧 Actor 状态；成功时才解码并提交整个下一状态/回复。这段调用预算目前按基本块次数计，不是实际指令计数，也不是可续跑抢占。

### 设计取舍

现有 `ucell-schema` 表示和 `ucell-wire` 协议不需要直接扩展为新的通用 ADT tag；递归类型通过精确描述符绑定 Bytes，在每个状态与消息边界校验。编译器内部仍使用递归 LLVM 数组 SSA，不允许将这些数组视为稳定的跨 DLL、跨版本或跨平台 ABI。

**验收状态：SRC only。** 本轮的 Actor 恢复路径和 fuel loop 路径仍未通过 LLVM verifier 或原生 Guest 调用，不要作为生产隔离/抢占机制使用。 已新增源码和回归测试用例，但没有运行 cargo check / tests / LLVM verifier / clang / 原生 GuestV1 调用，也没有 Linux/Windows 真机测量。编译通过、运行正确、热更新安全仍需后期验收。
