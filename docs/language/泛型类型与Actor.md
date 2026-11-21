# 泛型 struct、enum 与 Actor

2026-11-16。本批补齐封闭程序内的泛型类型声明和 Actor 实例，沿用普通 fn/on、request/receive 与隐式挂起。

```cer
struct Versioned<T>{value:T,revision:u64}
enum Lookup<T>{Found(Versioned<T>),Missing}
actor Repository<T>{
    state{value:Option<T>=None;}
    on Put(value:T)->bool{state.value=Some(value);return true;}
    on Get()->Option<T>{return clone(state.value);}
}
```

## 创建与使用

声明和类型标注写 `Versioned<String>`、`ActorRef<Repository<String>>`。struct 字面量、enum 构造器可从类型上下文推断；也可用明确的 `::<类型>` 表达式，避免与比较运算混淆：

```cer
item:Versioned<String>=Versioned{value:"saved",revision:1};
empty:Lookup<String>=Lookup::<String>::Missing;
store:ActorRef<Repository<String>>=spawn(Repository::<String>);
pending:Ref=request(store,Repository::<String>::Put("saved"));
reply=receive(pending,Repository::<String>::Put,1000);
stop(store,Repository::<String>);
```

Actor 类型操作数和 Handler 选择器显式写类型参数；模式 `Lookup::Found(item)` 则按被匹配值的具体类型解析。泛型函数可返回 `Versioned<T>`、操作 `Lookup<T>`、在函数体创建 `Repository<T>`，以及传入/返回其 ActorRef。匿名函数在泛型 Actor 内继承签名所用的类型参数。

载荷可包含 String、Vec/Map/Binary、具体用户类型、Shared 和 Fn；嵌套泛型类型保持名义身份。`Repository<String>` 与 `Repository<u64>` 的消息、状态及能力类型分别生成，不能交叉传递。字段移动、快照读取和跨挂起的 Owned 规则继续由现有检查器及布局实现执行。复杂操作的结果若参与泛型推断，可用局部类型标注补充上下文。

支持至多八个类型参数，以及现有 `Scalar`、`Integer`、`Bool` 约束。错误参数数量、未知字段类型、约束不符、错误枚举模式、跨 Actor 实例误发、移动后复用和保留命名空间覆盖会拒绝；未使用的声明也检查字段/签名。还没有用户 trait、where 条件或 Handler 自身的独立类型参数。

## 编译与生命周期

类型树按实际调用实例化，名称由完整规范类型描述确定，并检查冲突；替换字段、返回值、局部声明、构造器及 Actor 状态/Handler。具体 Actor 内出现的新泛型调用会继续发现实例。最终只有普通具体类型/Actor 进入 HIR、所有权、MIR、LLVM、消息目录和调度器，没有类型擦除或运行时泛型分派。

泛型类型可作为 Shared 载荷，泛型 Actor 状态可持有 Shared；根图按最终具体布局追踪，最后持有者退出后清理。Shell 保留实例的来源类型映射，跨提交恢复到源码类型树，不重放创建过程；闭包捕获保留泛型值，存活布局不兼容的重定义拒绝，删除最后相关绑定后才可替换。Shell 从模块加载的普通 Actor 实例可在同一会话中跨提交使用。[接收本地 Actor 回复](../guide/Shell.md#接收本地-actor-回复)

## 可运行服务

```powershell
target/debug/ucell.exe run-project examples/select-service generic_repository --json
target/debug/ucell.exe run-project examples/select-service generic_values --json
target/debug/ucell.exe serve examples/select-service/generic_resident.cer --actor Root
target/debug/ucell.exe serve examples/select-service/generic_resident.cer --actor "Holder<String>"
node examples/select-service/generic-nominal-check.cjs
```

三文件 [Repository 服务](../../examples/select-service/generic_repository.cer)同时使用 Json 和 u64 实例，状态存储 `Map<String,Versioned<T>>`，经泛型工厂和 request/receive 查询 `Lookup<T>`，返回保存的 JSON 文档。[值与闭包示例](../../examples/select-service/generic_values.cer)验证 Shared<Versioned<Vec<String>>> 快照和带挂起的 Task<T> 回调。[常驻服务](../../examples/select-service/generic_resident.cer)验证状态保留、清理后重新初始化，也可直接选择具体泛型 Actor 为根。`run --actor "Holder<String>" --handler Put --arg '"one"'` 同样可用。

同源受管/LLVM 原生段均实际执行，原生记录 executions>0、fallback=false；脚本还覆盖 Shell 执行/检查模式及存活布局保护。验证没有性能测量。

## 当前边界

每次具体化至多 256 个名义实例、128 个泛型 Actor 实例，并受本地 Actor 类型总数、运行时实例容量、函数单态化和布局预算约束。类型嵌套上限沿用 16 层；后续已补[Heap<T> 递归数据与静态 trait](递归堆类型与静态trait.md)；递归边经 Heap 打断，直接内联循环、无限增长实例及不满足布局限制的类型继续拒绝。未使用的 Actor 模板不占运行时进程。

这是同一封闭程序/目录内的具体化，不提供独立编译泛型 ABI。后续已补静态 trait、泛型 impl、默认方法及[关联类型与多约束](trait关联类型与多约束.md)。任意跨版本/节点泛型代码协商、原生 Actor 热更新、原生 Shell、动态 trait 对象及 Linux/跨机验收仍待补；本批不作完整 1.0、稳定 ABI 或性能结论。

[开发及验证记录](../工程记录/泛型类型与Actor-2026-11-16.md)。
