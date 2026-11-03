# ucell 原生 LLVM 递归 Actor Stackless 续体（SRC 阶段）

这次新增的 `ucellc-llvm::nested_resume_llvm` 实现**独立于同步 LLVM Handler 的原生续体代码生成**。同步 Actor LLVM 的 `fuel=0` 仍表示调用失败；本模块的 `Yielded` 则保存并保留真实执行位置、类型化寄存器值，下一执行片从该位置继续，不从头运行 Handler。

## 编译器入口

```text
ucellc actor-stackless-llvm-generate examples/actor/recursive-native-budgeted.cer Counter 1 ./out-stackless
```

要求全新输出目录。生成 `handler-<id>.ll`（每 Handler 一个可独立链接的原生 LLVM 模块）、`native-frame-layout.txt`（实际导出的私有 PC/寄存器槽/返回槽偏移和指纹），并同时导出原有初始状态、消息 Catalog、精确递归类型目录和 SHA-256。**此命令是源码/LLVM 文本产物生成，不执行 clang，也不是已签名的 ARB。**

## 原生私有接口

```text
i32 ucell_stackless_<function>(u8* frame, u32* fuel)
```

返回码：`0=Complete`、`1=Yielded`、`2=Failed`、`3=InvalidFrame`。

- 只有 `CodeImage` 原始版本中与 FrameLayout 指纹**严格对应**的函数指针才能执行此接口。
- `NativeFrame::new` 使用已通过 `nested::verify` 的 MIR 和所有参数类型创建一块 **CodeImage 固定的、运行期私有**帧缓冲区。其首部占 96 字节，包含 magic（`UCELLS01`）、PC、Phi 前驱、帧状态、Schema 版本、代码版本、32 字节 release ID、32 字节编译器私有帧指纹。
- 其后是按 SSA Register ID 顺序的规范化 inline LE 值槽，再后面是**单次成功返回**的 reply 槽与按 Actor 稳定字段 ID 排序的状态输出槽。
- 新生成的 LLVM 只允许访问私有 `frame` 和 `fuel`；入口对 magic、PC 和状态做基本校验，Host 在调用前后比较 release ID、版本、布局指纹。**这仍不是防恶意原生代码的安全沙箱。**
- Host 的代码绑定不能靠普通 SHA-256 文本摘要自证：`unsafe NativeTask::new` 与 `unsafe ActorPlan::start_native` 要求调用者从同一份已认证、已 pin 的 CodeImage 装载函数地址。签名目录校验/强制装载器还未打通。

## 真正保存执行位置的 LLVM 转换

与 `ucell-nested-vm` 的内存 MIR 解释器共享同一组类型化基本块与操作，**没有重写语言层算术、聚合构造或解构规则**。新 backend 内部复用 `nested_llvm::Writer` 的受检运算和错误标签检查，并将每个 MIR 基本块拆为：

1. **Entry Step**：根据保存的 `predecessor` 读取所有 Phi 来源，先同时取值、再统一写入对应寄存器槽，不会逐个赋值导致循环变量串值。
2. **Instruction Steps**：一个执行片一次处理有限个 MIR Operation；每条步骤独立读取输入槽，生成受检算术、比较、ADT Test/Make/Extract，并写回目标寄存器槽与下一 PC。
3. **Terminator Step**：确定下一块的 Entry PC，更新 Phi 前驱；或将当前 SSA 返回值与 Actor 状态变量写入帧内输出槽，设置 `Complete` 标记，且只返回一次。

每一步执行之前均检查并递减 `u32 fuel`；耗尽则返回 `Yielded`，**下一条操作还未开始执行**，保留当前 PC。受检溢出、除零、错误分支直接进入失败返回，不发布回复或状态。和原生同步路径的“每基本块一单位”不同，这个续体模式按 Entry/操作/终结步骤扣减预算。

## Host / Actor 状态提交

`ucell-nested-vm::native::{NativeFrame,NativeTask}` 管理帧、CodeImage 生命周期和 M:N Runnable。只允许一次入队，取消由调度片之间检查；任何 `Yielded` 都不交付结果。成功时以声明的 `ValueShape` 对**全部**输出槽进行规范化解码。

`ActorPlan::native_machine(handler_id)` 获取与解释执行器**同一** Handler MIR 编译出的 native artifact；`ActorPlan::start_native`、`ActorStore::start_native` 负责经过类型校验的帧准入。Native Actor 结果与解释器通过共同的状态/回复校验，并可交给原有 ActorStore 的单锁 revision CAS 机制进行提交；陈旧的并发续体不能覆盖新状态。

## 资源和边界

- 原生帧最多 128 KiB、2048 个寄存器，每个函数最多 65536 个步骤和 35 万行新 LLVM IR；大型单个递归 Make/Extract 仍会产生多个机器指令，**这不是任意机器指令级抢占**。
- Canonical LE **标量寄存器值**按字节读写，不依赖目标机器 endian；**但首部 PC / status / state schema 目前使用 LLVM native u32 load/store，因此本版 NativeFrame 明确拒绝 big-endian Host**。这一限制需要后续将首部也改为逐字节编码才能解除。只有同一 CodeImage 的**私有帧**可用于执行。现已提供带完整性校验的 `NativeFrame::checkpoint/restore` 与 Actor 级单次所有权转移检查点，但**不等于具备可信、可防回滚的跨进程持久恢复系统**，也不支持跨不同 CodeImage 搬运 PC 或类型标签。参见 `docs/ACTOR-CHECKPOINT-HOTUPGRADE.md`。
- 当前只接受已验证的**无外部调用** Actor Handler。未支持 `Op::Call`、FFI、异步 I/O、spawn、等待、抢占任何不配合的外部原生调用。
- 没有自动完成 ARB 签名与 loader 认证、真正的动态库原生函数加载/运行、Windows/Linux 链接兼容验收，也没有 benchmark。有关 CodeImage 签名/回收、扩展模块和旧 Handler 提交语义仍需要端到端验证。

## 代码与测试

```text
crates/ucellc-llvm/src/nested_resume_llvm.rs
crates/ucell-nested-vm/src/native.rs
crates/ucell-nested-vm/src/actor.rs
```

编译器单元用例覆盖 native PC switch、Phi 并行转移、递归 frame layout、SSA 唯一命名与失败路径。Host 协议用例通过**本地 ABI 桩函数**检查 yield/resume、错误输出、CodeImage 固定和 ActorStore CAS；这不能替代真实 LLVM IR verifier 或 clang 原生执行。

目前 `NativeTask` 的 Host 协议单元用例仅通过相同 C 入口签名的本地桩函数来验证布局、让出、结果领取和版本锁。真正的 LLVM 汇编/链接、Windows/Linux 原生动态库生命周期、CodeImage 认证加载与对照 MIR 数值结果，均尚未执行。

**开发状态：SRC / 未验收。** 本轮没有运行 Cargo、clang、LLVM verifier、CI、demo 或压力测试。新模块提供可执行形式的原生 stackless *代码生成设计与源码*，不能称为已经验收的生产级原生 Actor 续体。
