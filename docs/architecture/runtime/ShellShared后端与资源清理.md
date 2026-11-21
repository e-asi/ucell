# Shell Shared 后端与资源清理

2026-11-16。Shell 可以直接调用 `shared_new/get/set/swap/add/close`，保留普通 fn、request/receive 和隐式挂起模型。复用 .cer 服务的私有 cell Actor 与精确类型协议，没有改为源代码重放或宿主中的无类型值表。

```powershell
target/debug/ucell.exe shell --module-root examples/select-service --json
```

逐行输入：

```text
load("service.shared_counter")
cell:Result<Shared<u64>,String>=new_counter(10);
add=fn[cell:Result<Shared<u64>,String>=clone(cell)](n:u64)->Result<u64,String>{return increment(cell?,n);};
add(2)
drop("cell")
add(3)
drop("add")
```

两次调用依次返回 Ok(12)、Ok(15)。删除 cell 绑定时，add 捕获的同一能力仍存活；删除最后的 add 后资源会回收。这里 `?` 位于返回 Result 的回调中，Shell 顶层仍使用现有结果处理规则。完整[输入文件](../../../examples/select-service/shared-shell.input.txt)、[可复用 .cer 模块](../../../examples/select-service/service/shared_counter.cer)。

## 生命周期

| 事件 | 行为 |
| --- | --- |
| 成功提交 | 先验证并发布完整绑定，再追踪 Shared 图 |
| 运行错误、取消、超时或预算耗尽 | 保留旧绑定；清理失败提交中未逃逸的新 cell 和待收回复 |
| 已提交的 Shared 写入 | 独立于调用方的局部绑定提交；外层失败不会撤销该写入 |
| drop("name") | 从剩余绑定、实际闭包环境和可达 cell 内容追踪引用，保留其他别名 |
| shared_close | 关闭同一 cell，所有别名随后返回错误；重复存在的旧句柄不会复活资源 |
| reset() / quit() / Session Drop | 关闭所有 cell、等待设施和会话 VM |
| --check | 只建立、验证执行计划和符号绑定，不创建 VM/cell 或执行用户语句 |

追踪使用类型结构和实际选中的 enum/Fn 载荷，普通 u64 不会被识别为引用；cell 之间的引用会传递保留。闭包只存在于 cell 内容中时，其配方与匿名代码仍保留。显示但未绑定的临时 Shared 在该次提交结束后回收。Shell 是串行会话；每次 cell 请求结束后才进行发布和回收，宿主等待不占用调度工作线程。

编译失败不执行任何操作。定义替换和模块 reload 验证所有保留绑定及存活 cell 的载荷协议；载荷不兼容时拒绝候选，原值和代码保持。兼容函数重定义/reload 复用原 cell 与捕获身份，不重放创建函数。存活 cell 内的 Fn enum 结构同样须保持，新增目标导致载荷结构变化时需要先关闭或删除有关资源。

## 配额与边界

每个 Shell 同时最多 64 个 cell，待收回复最多 128 个；每程序仍最多 32 种具体载荷。cell 内容与待收回复计入会话的逻辑内存配额，cell VM 的 fuel 计入当次提交；超时、取消、调用深度和输出规则沿用现有配额。单次私有操作期限为 1000ms，并受更短的提交总期限约束。容量失败后会回收该提交的不可达资源，后续提交可继续使用会话。

Shared 仍是运行域内能力。普通 run/serve 后续已补[跨 Actor 自动回收](../services/服务Shared跨Actor自动回收.md)，按状态、执行帧、消息与 Ref 回复追踪，shared_close 继续主动关闭。Shell 保持自身的串行会话根管理。[泛型 Shared<T> 载荷](../../language/泛型Shared载荷.md)已补，泛型库和闭包可跨提交保留，兼容 reload 保留原 cell。[泛型类型与 Actor](../../language/泛型类型与Actor.md)后续已补，Shell 同时保留实例的源码类型映射与布局保护；共享内存实现、原生 Shell、跨版本/节点/热更新兼容仍待开发。逻辑预算不是宿主 RSS/操作系统沙箱。

```powershell
node examples/select-service/shared-shell-check.cjs
```

脚本覆盖同源受管/LLVM 原生模块、关闭别名、`?` 与 `void` 关闭调用，以及 Shell 运行/检查两种十请求会话。[开发与验证记录](../../工程记录/ShellShared后端与资源清理-2026-11-16.md)。
