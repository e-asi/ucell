# 泛型 struct、enum 与 Actor

同一程序可以声明泛型结构体、枚举和 Actor。Actor 通过类型化消息通信，编译器沿调用链推导挂起。

```cer
struct Versioned<T>{value:T,revision:u64}
enum Lookup<T>{Found(Versioned<T>),Missing}
actor Repository<T> {
    state { value: Option<T> = None }
    Put(value: T): bool ->
        state.value = Some(value),
        true.
    Get(): Option<T> ->
        clone(state.value).
}
```

## 创建与使用

声明和类型标注写 `Versioned<String>`、`ActorRef<Repository<String>>`。struct 字面量、enum 构造器可从类型上下文推断；也可用明确的 `::<类型>` 表达式，避免与比较运算混淆：

```cer
main(): bool ->
    store = spawn(Repository::<String>),
    pending = request(store, Repository::<String>::Put("saved")),
    reply = receive(pending, Repository::<String>::Put, 1000),
    stop(store, Repository::<String>),
    case reply of Ok(Some(stored)) -> stored; _ -> false end.
```

Actor 类型操作数和 Handler 选择器显式写类型参数；模式 `Lookup::Found(item)` 则按被匹配值的具体类型解析。泛型函数可返回 `Versioned<T>`、操作 `Lookup<T>`、在函数体创建 `Repository<T>`，以及传入/返回其 ActorRef。匿名函数在泛型 Actor 内继承签名所用的类型参数。

载荷可包含 String、Vec/Map/Binary、具体用户类型、类型化 ActorRef 和 Fn。嵌套泛型类型保持名义身份。`Repository<String>` 与 `Repository<u64>` 的消息、状态及能力类型分别生成，不能交叉传递。字段移动、快照读取和跨挂起的 Owned 规则继续由现有检查器及布局实现执行。复杂操作的结果若参与泛型推断，可用局部类型标注补充上下文。

类型声明支持至多八个类型参数，可以使用 `Scalar`、`Integer`、`Bool` 和用户定义的 trait 约束。Handler 使用所属 Actor 的类型参数。编译器也检查未使用声明的字段和签名，会拒绝类型参数数量错误、跨 Actor 实例误发以及移动后复用等情况。[where 与关联类型等式约束](where与关联类型等式约束.md)

## 编译与生命周期

类型树按实际调用实例化，名称由完整规范类型描述确定，并检查冲突；替换字段、返回值、局部声明、构造器及 Actor 状态/Handler。具体 Actor 内出现的新泛型调用会继续发现实例。最终只有普通具体类型/Actor 进入 HIR、所有权、MIR、LLVM、消息目录和调度器，没有类型擦除或运行时泛型分派。

泛型 Actor 可以直接拥有 `T` 或 `Option<Envelope<T>>` 等嵌套值。在读取消息中使用 `clone` 可以返回一份独立快照。闭包可捕获 `ActorRef<ValueCell<T>>`，随后通过消息读取该 Actor 保存的值。Shell 保留实例的来源类型映射和闭包捕获。同一会话可跨提交调用已加载的 Actor，存活布局不兼容的重定义会被拒绝。[接收本地 Actor 回复](../guide/Shell.md#接收本地-actor-回复)

## 可运行服务

```powershell
target/debug/cel.exe run-project examples/select-service generic_repository --json
target/debug/cel.exe run-project examples/select-service generic_values --json
target/debug/cel.exe serve examples/select-service/generic_resident.cer --actor Root
target/debug/cel.exe serve examples/select-service/generic_resident.cer --actor "Holder<String>"
node examples/select-service/generic-nominal-check.cjs
```

Repository 服务同时使用 Json 和 u64 实例，状态存储 `Map<String,Versioned<T>>`，通过 request/receive 查询保存的文档。值与闭包示例修改 `ValueCell<Versioned<Vec<String>>>` 的快照，再次读取原列表仍只有一个元素，随后调用带挂起的 `Task<T>`。常驻示例用 `Holder<T>` 自己的状态保留值，清除后可重新初始化，也可直接选择具体泛型 Actor 为根。[Repository 服务](../../examples/select-service/generic_repository.cer) · [值与闭包](../../examples/select-service/generic_values.cer) · [常驻服务](../../examples/select-service/generic_resident.cer)

同源受管/LLVM 原生段均实际执行，原生记录 executions>0、fallback=false；脚本还覆盖 Shell 执行/检查模式及存活布局保护。验证没有性能测量。

## 当前边界

每次具体化至多 256 个名义实例、128 个泛型 Actor 实例，并受本地 Actor 类型总数、运行时实例容量、函数单态化和布局预算约束。类型嵌套上限沿用 16 层；后续已补[Heap<T> 递归数据与静态 trait](递归堆类型与静态trait.md)；递归边经 Heap 打断，直接内联循环、无限增长实例及不满足布局限制的类型继续拒绝。未使用的 Actor 模板不占运行时进程。

这是同一封闭程序/目录内的具体化，不提供独立编译泛型 ABI。后续已补静态 trait、泛型 impl、默认方法及[关联类型与多约束](trait关联类型与多约束.md)。任意跨版本/节点泛型代码协商、原生 Actor 热更新、原生 Shell、动态 trait 对象及 Linux/跨机验收仍待补；本批不作完整 1.0、稳定 ABI 或性能结论。

[可运行示例与验证脚本](../../examples/select-service/README.md#泛型类型与-actor)
