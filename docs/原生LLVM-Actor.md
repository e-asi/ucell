# 原生 LLVM Actor 处理器后端（源码优先里程碑）

分支：`feature/runtime-s0`。本文不提出任何编译、测试执行、Clang 调用、ABI 审计、热升级执行或性能声明。

## 目标与已实现的路径

默认的 `actor-generate` 命令为同步标量 `.cer` Actor 发射一个实验性的 Rust 引导 GuestV1 实现。新增的 `actor-llvm-generate` / `actor-llvm-build` 命令保留**相同的**规范 GuestV1、schema、初始状态、类型身份、消息目录与迁移行为，但把实际的处理器算术/控制流搬进 LLVM 原生机码。

```text
Actor 的 .cer 源码
    |
    +-- Actor schema 与稳定字段/处理器 ID 分析
    |      -> 规范 initial-state.bin
    |      -> message-catalog.bin
    |      -> state-schema.txt
    |      -> 生成的 Rust GuestV1 桥接
    |
    +-- Actor state.field -> 私有标量字段绑定
           -> 校验过的 CFG MIR（i64/u64/bool）
           -> 带检查的原生 LLVM 处理器核心
           -> actor.ll
                  |
                  v
         build.rs -> 目标 Clang 目标文件
                  |
                  v
    一个版本化 cdylib，内含 LLVM 函数体 + Rust GuestV1
                  |
                  v
    发布管理器 / 签名 CodeImage / Actor 处理器驻留
```

## 原生标量核心的调用约定

每个处理器对应的 LLVM 核心恰好导出一个带 `i32` 状态的 `ucell_actor_<Actor>_<Handler>_core` 符号。参数依次为：

1. 全部 Actor 状态字段，按源码/schema 顺序，每个值一个 `i64` 位模式。
2. 全部消息参数，按声明顺序，每个一个 `i64`。
3. 每个 Actor 状态字段一个 `ptr` 输出；当处理器有返回值时，再加一个 `ptr` 回复输出。

Rust ABI 包装层会把 bool 规范化为 0/1；无符号 `u64` 在原生 FFI 边界上与相同的 64 位 `i64` 位模式一一对应。在内部，LLVM 把 bool 类型检查为 `i1`，并对 `u64` 使用正确的无符号带检查算术与比较。

成功完成时，LLVM 把更新后的状态字段与可选回复写入提供的私有栈单元并返回 0。规范的 Rust 桥接把标量转回 `ucell_schema::Value`，并序列化完整的下一状态与回复。Actor 状态或邮箱数据中不存储任何原生指针。

带检查的溢出/除法错误与循环预算耗尽返回状态 3，而不是调用 LLVM `trap`：一条畸形的 Actor 消息绝不能终止整个多 Actor 虚拟机。每条错误路径都在原生输出存储**之前**到达状态返回。Rust 桥接会拒绝非零状态，且不提交任何规范状态。

## 版本身份与热更新边界

生成的库把 GuestV1 入口表、类型 ID、schema 版本、规范迁移函数与所有 LLVM 处理器机器码符号放在**同一个** cdylib 中。它不会把可变的第二个处理器库动态链接进稳定的 Rust 包装层。

既有的发布管理器与 `CodeImage` 钉住规则仍然适用：旧异步回调、待处理消息、原生回执、Actor 处理器与原生 drop glue 都必须保留旧的签名 CodeImage 直到最后一次使用。增加直接的 LLVM 函数体**不会**豁免这条规则。

## 有意的限制

- 仅支持同步标量的 `i64`、`u64` 与 `bool` Actor 字段、消息参数、局部变量与返回值。
- 支持带检查算术、条件分支、带每处理器有限预算的循环；源码中的 `state.field` 引用会被改写成校验过的私有 MIR 绑定。
- 尚不支持直接的带效果调用或外部函数调用、间接调用、自定义 upgrade 体、构造器参数、泛型/聚合值、任意字段解引用，或异步 Actor 处理器续延集成。
- 布尔 `&&` / `||` 现在使用真正的短路 MIR CFG 分支，包括嵌套表达式；未被选中的 RHS 永不求值，包括其可能的算术或调用错误。
- 该模型**不是**完全直接的纯 C/LLVM GuestV1 实现：规范 schema/通信/迁移/ABI 位于受信任的生成 Rust 桥接中。计算型的处理器主体是原生 LLVM。
- 没有编译器生成的 Actor 调度让出/抢占：有限处理器循环预算失败仍会中止该处理器，而不是挂起它以便在调度器中恢复。
- Rust 访客迁移与 C ABI 输出缓冲的别名/重叠安全性，仍需推迟的可执行验证与对抗性测试。生成的 GuestV1 桥接现在也会在拷贝规范状态/回复字节之前校验描述符与可写输出缓冲的重叠。既有的签名发布与安全门禁仍未验证。

## 新增命令与产物

```shell
ucellc actor-llvm-generate input.cer ACTOR VERSION OUT_DIR
ucellc actor-llvm-build    input.cer ACTOR VERSION OUT_DIR
```

生成器会创建 `src/lib.rs`、`actor.ll`、`build.rs`、`Cargo.toml`、`initial-state.bin`、`state-schema.txt` 与 `message-catalog.bin`。

构建命令留给后续验证阶段使用；它**尚未被执行**。源码示例位于 `examples/cer-llvm-actor/`。

仅源码的回归夹具会把原始引导版 Schema、初始字节与目录同新的 LLVM 后端做比较。它们还断言确切的 FFI 符号形状、不触发陷阱的错误路径、相互独立的多个处理器符号，以及对未降级特性的显式拒绝。

## 后续实现目标

1. 类型化 unit 调用、聚合值与更丰富的 Actor 表达式形式。
2. 原生异步 Actor 处理器续延 + 邮箱/效果协议。
3. 编译器生成的 Actor 派发调度预算/让出。
4. 原生 CodeImage 卸载压力测试、ABI 兼容性、签名发布升级、迁移回滚与跨平台 Clang 验证。
5. 只有在功能对等、安全与性能门禁全部达成之后，才移除引导阶段的 Rust 处理器执行。
