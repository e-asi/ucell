# 递归堆类型与静态 trait

2026-11-16。新增 `Heap<T>` 和封闭编译范围内的 trait/impl。源码保持普通 fn/on、request/receive、隐式挂起。

## Heap<T>

```rust
struct Link<T>{head:T,tail:Heap<List<T>>}
enum List<T>{End,Next(Link<T>)}

fn empty<T>()->Result<Heap<List<T>>,String>{return heap_new(List::End);}
fn push<T>(tail:Heap<List<T>>,head:T)->Result<Heap<List<T>>,String>{
    return heap_new(List::Next(Link{head:head,tail:tail}));
}
```

`heap_new(value)` 返回 `Result<Heap<T>,String>`；`heap_unbox(node)` 消费节点，返回 `Result<T,String>`。泛型参数从声明、函数结果和实参推断。`clone(node)` 保留独立的 Owned 快照；需要继续使用原节点时显式 clone。多字段 Owned 聚合仍沿用现有移动规则，例如先 `clone(children.left)`，再移动 `children.right`。

递归边经过 Heap 即可打断内联布局；内联循环及无限增长的类型实例仍拒绝。具体节点类型保持名义身份，节点数据内有完整类型描述，错误描述、截断或不合法值在解包时拒绝。源码不能读取或构造内部字节字段。

初版 Heap 只接受数据：标量、String、Binary、Vec/Map、符合既有布局的数组、用户 struct/enum、Option/Result 和其他 Heap。Fn、Shared、ActorRef、Ref 等能力不能藏进 Heap；`Shared<Heap<T>>` 和 Actor 状态中的 Heap 可以使用，外层 Shared 继续按根图清理。这保证消息、执行帧和 Shell 的保留记录能看到所有能力。

当前节点采用类型化编码，放在 Owned Binary 堆缓冲中。构造、clone 和解包包含复制；逻辑字节、内存和 fuel 预算照常计量。每个节点的内联 schema 深度上限 16，schema 文本上限 16KiB；编解码沿用 8MiB 数据、65,536 逻辑节点等值边界，实际还受请求预算约束。整体递归数据可以超过内联深度限制；本批的 80 层列表检查显式使用 1 亿 fuel，未调大默认预算。后续再优化表示和复制成本，当前不作性能结论。

## trait 和 impl

```rust
trait Metric{
    fn metric(value:Self)->Result<u64,String>;
    fn checked(value:Self)->Result<u64,String>{return Metric::metric(value);}
}
impl Metric for u64{
    fn metric(value:Self)->Result<u64,String>{std::time::sleep_ms(0);return Ok(value);}
}
fn score<T:Metric>(value:T)->Result<u64,String>{return Metric::checked(value);}
```

方法显式声明 Self 参数或结果，使用 `Metric::metric(value)` 调用。支持具体 impl、`impl<T:Metric> Metric for Heap<List<T>>` 等泛型 impl、默认方法、Self 替换、泛型函数/struct/enum/Actor 约束，以及默认方法中的闭包捕获。后续已补[关联类型与多约束](trait关联类型与多约束.md)，如 `T:A+B`、`Self::Item` 与 `T::Item`。方法按普通函数的所有权规则消费实参，需要保留时 clone。

实现选择和约束证明在编译阶段完成，调用落到具体普通函数；方法可调用 request/receive、标准库等待及 `?`，挂起仍由既有链路推断。泛型函数值可通过带约束的普通包装函数暴露，直接把未选定 Self 的 trait 方法当函数值还未开放。

全编译单元检查重叠 impl，不提供特化。字符串别名也按同一类型检查；即使约束可能互斥，结构重叠仍拒绝。缺失/多余方法、签名不符、未知类型/约束、未满足的实现和循环证明会报错。签名及实现完整性在定义期检查；泛型方法体在具体化后进入既有类型与所有权检查。trait 声明上限 64、impl 上限 256、每 trait 至多 64 方法，证明深度上限 32。

trait 自身的类型参数、独立方法泛型、动态 trait 对象和自动析构 hook 尚未加入。关联类型及 `+` 多约束见[对应范围](trait关联类型与多约束.md)，后续已补 [where 与关联等式](where与关联类型等式约束.md)和 [trait 级 where/supertrait](trait级where与supertrait.md)。用户 trait 不改变编译器内建 clone、资源清理或发送规则。

## 服务与工具链

```powershell
target/debug/ucell.exe run-project examples/select-service heap_service --json
target/debug/ucell.exe run-project examples/select-service heap_service --json -- '[7,8]'
target/debug/ucell.exe serve examples/select-service/heap_resident.cer --actor Root
node examples/select-service/heap-trait-check.cjs
```

四文件服务通过 JSON 输入 → `Heap<List<u64>>` → `Report<T:Metric>` 状态 → trait 默认方法/泛型实现求和，内部使用 request/receive。常驻入口提供 `Load("[2,3,5]")`、`Score()`、`Clear()`；错误输入保留旧状态，溢出返回业务 Err，之后可重新加载继续服务。源码见 [heap_service.cer](../../examples/select-service/heap_service.cer)、[heap_resident.cer](../../examples/select-service/heap_resident.cer)。

同源码受管与 LLVM 原生段均实际执行，原生 usage 记录 executions>0、fallback=false。LLVM 计算段通过私有 C ABI 调用有界类型化值 codec。同步 [heap_tree.cer](../../examples/select-service/heap_tree.cer) 经 `ucellc build` 生成 exe，实际验证递归 trait 调用与快照断言。

Shell 保留 trait/impl、Heap 值及闭包，兼容 impl 更新或模块 reload 后可继续调用；存活 Heap 的可达数据 schema 改变会拒绝替换。删除最后相关绑定后再替换类型。Shell 传入保留的 Owned 值时显式 clone，并用 `drop("name")` 释放不再需要的绑定；`--check` 保持零执行。

未跑性能基准或全量测试。独立代码镜像的泛型/trait ABI、原生热更新、原生 Shell、Linux/跨机及内存工具集中验收继续后续；完整 1.0 未完成。[开发记录](../工程记录/递归堆类型与静态trait-2026-11-16.md)。
