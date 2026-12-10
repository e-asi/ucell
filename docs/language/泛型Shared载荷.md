> **状态说明（已禁用）**：通用可变 `Shared<T>` 已在 Program / Resident / Shell 三端禁用（见 `src/cel-eval/src/shared_disabled_tests.rs`），本文仅作历史设计归档，不再作为当前语言能力承诺。

# 泛型 Shared 载荷

2026-11-16。泛型普通函数可以创建、读取、写入、替换、关闭 `Shared<T>`，并把 Shared 放进返回值、容器或闭包。源码继续使用普通 fn/on、request/receive 与隐式挂起。

```cer
fn store<T>(value:T)->Result<Shared<T>,String>{return shared_new(value);}
fn snapshot<T>(cell:Shared<T>)->Result<T,String>{return shared_get(cell);}
fn reader<T>(cell:Shared<T>)->Fn<Result<T,String>>{return fn_ref(snapshot,cell);}
fn map_payload<T,U>(cell:Shared<T>,convert:Fn<T,U>)->Result<Shared<U>,String>{
    value:T=snapshot(cell)?;
    return store(convert(value));
}
```

类型从返回值、局部声明、实参和回调签名推断；`cell:Shared<u64>=store(1)?;` 为整数字面量提供 u64 上下文，`shared_new(None)` 可从 `Shared<Option<T>>` 的具体实例获得类型。无类型上下文的整数字面量仍遵循原默认类型，不会把已有 i64 值隐式转为 u64。

## 载荷与生命周期

T 可实例化为标量、String、Vec、Map、Binary、符合现有 Copy/大小限制的数组，以及具体用户 struct/enum、Option/Result、Fn、ActorRef 和嵌套 Shared。泛型参数出现在 Shared 外层或载荷内部都可按具体调用实例化。`shared_add` 继续仅接受 i64/u64，可在 `T:Integer` 函数中使用；溢出返回 Err 并保留旧值。

写入仍遵守所有权移动，错误载荷类型在编译阶段拒绝。读取和 swap 返回独立的 Owned 快照；复制 Shared、ActorRef 或 Fn 中捕获的 Shared 仍指向原能力。`map_payload` 创建另一个 cell，不修改输入 cell。原 new/get/set/swap/add/close 协议及错误返回保持。

普通服务的类型化根图继续覆盖状态、消息、执行帧、闭包、cell 内容及 Ref 回复；创建者退出不影响其他根持有的 cell，最后根消失后自动回收。Shell 保留泛型定义和具体闭包配方，后续命令可再次实例化；兼容模块 reload 保留同一个 cell，最后别名、失败提交和 reset 清理规则保持。`--check` 不创建运行时资源。

## 编译路径

先验证源码保留名称，再生成真实 Actor 操作签名供泛型推断；按闭包与函数的具体使用单态化后，才为各具体 Shared 载荷生成私有 cell Actor。后续阶段校验并复用先前生成的签名，补齐新 cell 协议和隐式挂起。标准库的签名仅用于推断，临时占位函数会移除，不进入可执行程序。

这使泛型库可以处理 ActorRef、Ref、标准库结果和嵌套回调。函数式 select 仍按现有规则接收具体签名分支，泛型工作可放在分支内部；Ref select/receive 语义保持。

## 迁移后的可运行示例

```powershell
target/debug/cel.exe run-project examples/select-service generic_shared --json
target/debug/cel.exe run-project examples/select-service generic_shared_values --json
node examples/select-service/generic-shared-check.cjs
```

现在由 `ValueCell<T>` Actor 保存泛型值。文档服务把捕获 `ActorRef<ValueCell<Document>>` 的读取回调交给另一个 Actor，创建回调的 Actor 停止后，持有者仍读到 `retained`。集合与映射示例返回 `final`。脚本检查受管和 LLVM 原生执行，还覆盖 Shell 加载、重载和失败提交恢复。[泛型值模块](../../examples/select-service/service/shared_values.cer) · [文档服务](../../examples/select-service/generic_shared.cer) · [集合与映射](../../examples/select-service/generic_shared_values.cer)

## 历史实现的边界

前批实现泛型函数内的 Shared 载荷实例化；后续已补[泛型 struct/enum/Actor](泛型类型与Actor.md)，可将其实例作为载荷或状态。运行时仍为具体类型的本地 cell Actor，没有动态擦除类型、共享内存后端或跨节点/独立代码版本的通用 Shared ABI。每程序最多 32 种 cell 载荷，沿用现有单态化、布局、执行及 Actor 容量限制；原生 Shell 和 Shared 热更新兼容仍待补。未跑性能基准或全量测试，Linux/跨机及内存工具验收后置。

[当前泛型值示例与验证脚本](../../examples/select-service/README.md#在-shell-中保留泛型值)
